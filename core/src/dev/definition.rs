//! Authoring data. Expressions use the v1 tuple grammar in memory so hosts can
//! keep exact source paths, including list positions and unselected branches.
use crate::codec::{record, Wire, Writer};
use crate::load::{table, writer};
use crate::{codec, invalid, limit, Fields, Input, Program, Result, Shape, Value, END};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Definition {
    pub params: Fields<Shape>,
    pub inputs: Fields<Input>,
    pub timers: Fields<Timer>,
    pub cells: Fields<Cell>,
    pub rules: Fields<Rule>,
    pub views: Fields<View>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Timer {
    pub first: Option<i64>,
    pub phase: i64,
    pub priority: i64,
    pub write: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Cell {
    /// Only literal and parameter expressions are valid here.
    pub initial: Expr,
    pub write: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Rule {
    pub on: Vec<String>,
    pub when: Option<Expr>,
    pub value: Expr,
    pub fuel: i64,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct View {
    pub state: Fields<String>,
    pub events: Vec<Port>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Port {
    pub name: String,
    pub from: String,
}

/// An editable expression. The public tuple is the
/// same data as sdk/v1/dev.d.ts. Document::check validates all branches.
#[derive(Debug, Clone, PartialEq)]
pub struct Expr(pub Value);

fn text(id: impl Into<String>) -> Value {
    Value::Text(id.into())
}

fn shape_value(shape: Shape) -> Value {
    match shape {
        Shape::Bool => text("bool"),
        Shape::I64 => text("i64"),
        Shape::F64 => text("f64"),
        Shape::Text => text("text"),
        Shape::Bytes => text("bytes"),
        Shape::List(t) => Value::Record(Fields::from([("list".into(), shape_value(*t))])),
        Shape::Record(fs) => Value::Record(Fields::from([(
            "fields".into(),
            Value::Record(fs.into_iter().map(|(k, t)| (k, shape_value(t))).collect()),
        )])),
    }
}

impl Expr {
    pub fn literal(shape: Shape, value: Value) -> Self {
        Self(Value::List(vec![text("const"), shape_value(shape), value]))
    }
    pub fn int(n: i64) -> Self {
        Self::literal(Shape::I64, Value::I64(n))
    }
    pub fn boolean(b: bool) -> Self {
        Self::literal(Shape::Bool, Value::Bool(b))
    }
    pub fn param(id: impl Into<String>) -> Self {
        Self::named("param", id)
    }
    pub fn old(id: impl Into<String>) -> Self {
        Self::named("old", id)
    }
    pub fn out(id: impl Into<String>) -> Self {
        Self::named("out", id)
    }
    fn named(op: &str, id: impl Into<String>) -> Self {
        Self(Value::List(vec![text(op), text(id)]))
    }
    pub fn now() -> Self {
        Self::call("now", [])
    }
    pub fn acc() -> Self {
        Self::call("acc", [])
    }
    pub fn item() -> Self {
        Self::call("item", [])
    }
    pub fn events(ids: impl IntoIterator<Item = impl Into<String>>) -> Self {
        Self(Value::List(vec![
            text("events"),
            Value::List(ids.into_iter().map(text).collect()),
        ]))
    }
    pub fn fold(xs: Self, init: Self, body: Self) -> Self {
        Self::call("fold", [xs, init, body])
    }
    pub fn select(test: Self, yes: Self, no: Self) -> Self {
        Self::call("if", [test, yes, no])
    }
    pub fn field(self, key: impl Into<String>) -> Self {
        Self(Value::List(vec![text("field"), self.0, text(key)]))
    }
    pub fn record(fields: Fields<Self>) -> Self {
        Self(Value::List(vec![
            text("record"),
            Value::Record(fields.into_iter().map(|(k, e)| (k, e.0)).collect()),
        ]))
    }
    pub fn list(shape: Shape, items: impl IntoIterator<Item = Self>) -> Self {
        Self(Value::List(vec![
            text("list"),
            shape_value(shape),
            Value::List(items.into_iter().map(|e| e.0).collect()),
        ]))
    }
    /// Tuple operators with expression operands, e.g. add, eq, at, append, len.
    /// Operator names are data. The closed v1 operator set is checked at admission.
    pub fn call(op: &str, args: impl IntoIterator<Item = Self>) -> Self {
        Self(Value::List(
            std::iter::once(text(op))
                .chain(args.into_iter().map(|e| e.0))
                .collect(),
        ))
    }
}

impl Wire for Expr {
    fn put(&self, w: &mut Writer) {
        self.0.put(w);
    }
}
impl Wire for Definition {
    fn put(&self, w: &mut Writer) {
        record!(w, "cells" => &self.cells, "inputs" => &self.inputs, "params" => &self.params,
            "rules" => &self.rules, "timers" => &self.timers, "views" => &self.views);
    }
}
impl Wire for Cell {
    fn put(&self, w: &mut Writer) {
        w.prefix(8, 1 + usize::from(self.write.is_some()));
        w.entry("initial", &self.initial);
        if let Some(k) = &self.write {
            w.entry("write", k);
        }
    }
}
impl Wire for Timer {
    fn put(&self, w: &mut Writer) {
        w.prefix(8, 3 + usize::from(self.write.is_some()));
        w.timer_first(self.first);
        w.entry("phase", &self.phase);
        w.entry("priority", &self.priority);
        if let Some(k) = &self.write {
            w.entry("write", k);
        }
    }
}
impl Wire for Rule {
    fn put(&self, w: &mut Writer) {
        w.prefix(8, 3 + usize::from(self.when.is_some()));
        w.entry("fuel", &self.fuel);
        w.entry("on", &self.on);
        w.entry("value", &self.value);
        if let Some(e) = &self.when {
            w.entry("when", e);
        }
    }
}
impl Wire for View {
    fn put(&self, w: &mut Writer) {
        record!(w, "events" => &self.events, "state" => &self.state);
    }
}
impl Wire for Port {
    fn put(&self, w: &mut Writer) {
        record!(w, "from" => &self.from, "name" => &self.name);
    }
}

impl Definition {
    pub(super) fn recover(p: &Program) -> Result<Self> {
        Self::from_value(&codec::decode(&p.0.packet, 2, p.0.limits)?)
    }

    // Decode the editable shape only. Admission (including expression
    // semantics, permissions and whole-graph checks) stays in Document.
    pub(crate) fn from_value(data: &Value) -> Result<Self> {
        let d = data.object(
            &["params", "inputs", "timers", "cells", "rules", "views"],
            &[],
        )?;
        Ok(Self {
            params: table(&d["params"], Shape::parse)?,
            inputs: table(&d["inputs"], Input::parse)?,
            cells: table(&d["cells"], |v| {
                let r = v.object(&["initial"], &["write"])?;
                Ok(Cell {
                    initial: Expr(r["initial"].clone()),
                    write: writer(r)?,
                })
            })?,
            timers: table(&d["timers"], |v| {
                let r = v.object(&["first", "phase", "priority"], &["write"])?;
                let first = r["first"].int()?;
                Ok(Timer {
                    first: (first != END).then_some(first),
                    phase: r["phase"].int()?,
                    priority: r["priority"].int()?,
                    write: writer(r)?,
                })
            })?,
            rules: table(&d["rules"], |v| {
                let r = v.object(&["on", "value", "fuel"], &["when"])?;
                Ok(Rule {
                    on: r["on"]
                        .list()?
                        .iter()
                        .map(|id| id.text().map(str::to_owned))
                        .collect::<Result<_>>()?,
                    when: r.get("when").cloned().map(Expr),
                    value: Expr(r["value"].clone()),
                    fuel: r["fuel"].int()?,
                })
            })?,
            views: table(&d["views"], |v| {
                let r = v.object(&["state", "events"], &[])?;
                Ok(View {
                    state: table(&r["state"], |v| v.text().map(str::to_owned))?,
                    events: r["events"]
                        .list()?
                        .iter()
                        .map(|v| {
                            let port = v.object(&["name", "from"], &[])?;
                            Ok(Port {
                                name: port["name"].text()?.to_owned(),
                                from: port["from"].text()?.to_owned(),
                            })
                        })
                        .collect::<Result<_>>()?,
                })
            })?,
        })
    }

    pub(super) fn validate_source(&self) -> Result<()> {
        // Bound recursion before size counting, conversion or cloning host trees.
        fn value(v: &Value, depth: usize) -> Result<()> {
            if depth > codec::MAX_DEPTH + 12 {
                return Err(limit("nesting"));
            }
            match v {
                Value::Record(r) => {
                    for (k, v) in r {
                        value(v, depth + 1).map_err(|e| e.at(k))?;
                    }
                }
                Value::List(xs) => {
                    for (i, v) in xs.iter().enumerate() {
                        value(v, depth + 1).map_err(|e| e.at(i))?;
                    }
                }
                Value::F64(x) if !x.is_finite() || x.to_bits() == (-0.0f64).to_bits() => {
                    return Err(invalid("noncanonical_float"))
                }
                _ => {}
            }
            Ok(())
        }
        fn shape(t: &Shape, depth: usize) -> Result<()> {
            if depth > codec::MAX_DEPTH {
                return Err(limit("nesting"));
            }
            match t {
                Shape::List(t) => shape(t, depth + 1)?,
                Shape::Record(fs) => {
                    for t in fs.values() {
                        shape(t, depth + 1)?;
                    }
                }
                _ => {}
            }
            Ok(())
        }
        fn keys<T>(group: &str, fields: &Fields<T>) -> Result<()> {
            if let Some(k) = fields.keys().find(|k| !codec::id(k)) {
                return Err(invalid("record_key").at(k).at(group));
            }
            Ok(())
        }
        keys("params", &self.params)?;
        keys("inputs", &self.inputs)?;
        keys("cells", &self.cells)?;
        keys("timers", &self.timers)?;
        keys("rules", &self.rules)?;
        keys("views", &self.views)?;
        for (k, t) in &self.params {
            shape(t, 0).map_err(|e| e.at(k).at("params"))?;
        }
        for (k, i) in &self.inputs {
            shape(&i.r#type, 0).map_err(|e| e.at(k).at("inputs"))?;
        }
        for (k, c) in &self.cells {
            value(&c.initial.0, 3).map_err(|e| e.at("initial").at(k).at("cells"))?;
        }
        for (k, r) in &self.rules {
            value(&r.value.0, 3).map_err(|e| e.at("value").at(k).at("rules"))?;
            if let Some(w) = &r.when {
                value(&w.0, 3).map_err(|e| e.at("when").at(k).at("rules"))?;
            }
        }
        for (k, t) in &self.timers {
            if t.first == Some(END) {
                return Err(invalid("timer_first").at("first").at(k).at("timers"));
            }
        }
        Ok(())
    }
}
