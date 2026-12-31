//! Validate the complete projection once. Execution only sees typed instructions.
use crate::codec::{Wire, MAX_DEPTH};
use crate::*;
use std::collections::BTreeSet;

type Names = BTreeSet<String>;

pub(crate) struct Plan {
    pub interface: Interface,
    pub cells: Fields<Cell>,
    pub timers: Fields<Timer>,
    pub rules: Vec<(String, Rule)>,
    pub views: Fields<Projection>,
}

pub(crate) struct Cell {
    pub initial: Initial,
    pub write: Option<String>,
    pub shape: Shape,
}
pub(crate) enum Initial {
    Const(Value),
    Param(String),
}

pub(crate) struct Timer {
    pub first: i64,
    pub phase: i64,
    pub priority: i64,
    pub write: Option<String>,
}
pub(crate) struct Rule {
    pub on: Names,
    pub when: Option<Expr>,
    pub value: Expr,
    pub fuel: i64,
    pub schedules: bool,
}
pub(crate) struct Projection {
    pub state: Fields<String>,
    pub events: Vec<(String, String)>,
}

pub(crate) enum Expr {
    Const(Value),
    Param(String),
    Old(String),
    Out(String),
    Now,
    If(Box<Expr>, Box<Expr>, Box<Expr>),
    Bin(Op, Box<Expr>, Box<Expr>),
    Record(Fields<Expr>),
    Field(Box<Expr>, String),
    List(Vec<Expr>),
    Len(Box<Expr>),
    Events(Names),
    Fold(Box<Expr>, Box<Expr>, Box<Expr>),
    Acc,
    Item,
}
#[derive(Clone, Copy)]
pub(crate) enum Op {
    Eq,
    Lt,
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    At,
    Append,
}

impl Shape {
    pub(crate) fn parse(v: &Value) -> Result<Self> {
        use Shape::*;
        let shape = match v {
            Value::Text(s) => Ok(match s.as_str() {
                "bool" => Bool,
                "i64" => I64,
                "f64" => F64,
                "text" => Text,
                "bytes" => Bytes,
                _ => return Err(invalid("shape")),
            }),
            Value::Record(r) if r.len() == 1 && r.contains_key("list") => {
                Ok(List(Box::new(Self::parse(&r["list"])?)))
            }
            Value::Record(r) if r.len() == 1 && r.contains_key("fields") => {
                Ok(Record(table(&r["fields"], Self::parse)?))
            }
            _ => Err(invalid("shape")),
        }?;
        if shape.depth() > MAX_DEPTH {
            return Err(limit("nesting"));
        }
        Ok(shape)
    }
    pub(crate) fn accepts(&self, v: &Value) -> bool {
        match (self, v) {
            (Self::Bool, Value::Bool(_)) | (Self::I64, Value::I64(_)) => true,
            (Self::F64, Value::F64(x)) => x.is_finite(),
            (Self::Text, Value::Text(x)) => u32::try_from(x.len()).is_ok(),
            (Self::Bytes, Value::Bytes(x)) => u32::try_from(x.len()).is_ok(),
            (Self::List(t), Value::List(vs)) => {
                u32::try_from(vs.len()).is_ok() && vs.iter().all(|v| t.accepts(v))
            }
            (Self::Record(types), Value::Record(fs)) => matches_fields(types, fs),
            _ => false,
        }
    }
    fn depth(&self) -> usize {
        match self {
            Self::List(t) => 1 + t.depth(),
            Self::Record(fs) => 1 + fs.values().map(Self::depth).max().unwrap_or(0),
            _ => 0,
        }
    }
}

pub(crate) fn matches_fields(types: &Fields<Shape>, values: &Fields<Value>) -> bool {
    types.len() == values.len()
        && types
            .iter()
            .all(|(k, t)| values.get(k).is_some_and(|v| t.accepts(v)))
}

pub(crate) fn table<T>(v: &Value, f: impl Fn(&Value) -> Result<T>) -> Result<Fields<T>> {
    v.fields()?
        .iter()
        .map(|(k, v)| Ok((k.clone(), f(v).map_err(|e| e.at(k))?)))
        .collect()
}
fn names(v: &Value) -> Result<Names> {
    let list = v.list()?;
    let ids: Names = list
        .iter()
        .map(|x| x.text().map(str::to_owned))
        .collect::<Result<_>>()?;
    if ids.is_empty() || ids.len() != list.len() {
        return Err(invalid("source_set"));
    }
    Ok(ids)
}
pub(crate) fn writer(r: &Fields<Value>) -> Result<Option<String>> {
    r.get("write")
        .map(|v| v.text().map(str::to_owned))
        .transpose()
}

fn initial(v: &Value, params: &Fields<Shape>) -> Result<(Initial, Shape)> {
    match v.list()? {
        [Value::Text(op), t, val] if op == "const" => {
            let t = Shape::parse(t)?;
            if !t.accepts(val) {
                return Err(invalid("constant_type"));
            }
            Ok((Initial::Const(val.clone()), t))
        }
        [Value::Text(op), Value::Text(k)] if op == "param" => {
            let t = params.get(k).ok_or_else(|| invalid("unknown_param"))?;
            Ok((Initial::Param(k.clone()), t.clone()))
        }
        _ => Err(invalid("initial")),
    }
}

impl Input {
    pub(crate) fn parse(v: &Value) -> Result<Self> {
        let r = v.object(&["type", "phase", "priority"], &[])?;
        Ok(Input {
            r#type: Shape::parse(&r["type"])?,
            phase: r["phase"].int()?,
            priority: r["priority"].int()?,
        })
    }
}

impl Plan {
    pub fn compile(body: &Value, limits: Limits) -> Result<Self> {
        let d = body.object(
            &["params", "inputs", "timers", "cells", "rules", "views"],
            &[],
        )?;
        let mut ids = BTreeSet::new();
        for (group, section) in d {
            for key in section.fields()?.keys() {
                if !ids.insert(key) {
                    return Err(invalid("duplicate_id").at(key).at(group));
                }
            }
        }
        let params = table(&d["params"], Shape::parse).map_err(|e| e.at("params"))?;
        let inputs = table(&d["inputs"], Input::parse).map_err(|e| e.at("inputs"))?;
        let cells = table(&d["cells"], |v| {
            let r = v.object(&["initial"], &["write"])?;
            let (initial, shape) = initial(&r["initial"], &params).map_err(|e| e.at("initial"))?;
            Ok(Cell {
                initial,
                shape,
                write: writer(r)?,
            })
        })
        .map_err(|e| e.at("cells"))?;
        let timers = table(&d["timers"], |v| {
            let r = v.object(&["first", "phase", "priority"], &["write"])?;
            let first = r["first"].int()?;
            if first < 0 {
                return Err(invalid("timer_first"));
            }
            Ok(Timer {
                first,
                phase: r["phase"].int()?,
                priority: r["priority"].int()?,
                write: writer(r)?,
            })
        })
        .map_err(|e| e.at("timers"))?;
        let schedules: BTreeSet<_> = timers.values().filter_map(|t| t.write.as_ref()).collect();
        let mut sources: Fields<_> = inputs
            .iter()
            .map(|(k, v)| (k.clone(), v.r#type.clone()))
            .collect();
        sources.extend(timers.keys().map(|k| (k.clone(), Shape::I64)));
        let mut outputs = Fields::new();
        let mut rules = Vec::new();
        let mut fuel = limits.fuel;
        let raw = d["rules"].fields()?;
        for name in order(raw)? {
            let r = raw[&name].fields()?;
            let budget = r["fuel"].int()?;
            if budget <= 0 {
                return Err(invalid("rule_fuel").at("fuel").at(name).at("rules"));
            }
            fuel = fuel
                .checked_sub(budget)
                .filter(|x| *x >= 0)
                .ok_or_else(|| limit("total_fuel").at("fuel").at(&name).at("rules"))?;
            let on = names(&r["on"]).map_err(|e| e.at("on").at(&name).at("rules"))?;
            if !on.iter().all(|k| sources.contains_key(k)) {
                return Err(invalid("unknown_source").at("on").at(name).at("rules"));
            }
            let ctx = Context {
                params: &params,
                cells: &cells,
                outputs: &outputs,
                sources: &sources,
                on: &on,
                limits,
            };
            let when = if let Some(test) = r.get("when") {
                let (expr, t) = ctx
                    .expr(test, None)
                    .map_err(|e| e.at("when").at(&name).at("rules"))?;
                if t != Shape::Bool {
                    return Err(invalid("guard_type").at("when").at(name).at("rules"));
                }
                Some(expr)
            } else {
                None
            };
            let (value, t) = ctx
                .expr(&r["value"], None)
                .map_err(|e| e.at("value").at(&name).at("rules"))?;
            let schedules = schedules.contains(&name);
            rules.push((
                name.clone(),
                Rule {
                    on,
                    when,
                    value,
                    fuel: budget,
                    schedules,
                },
            ));
            outputs.insert(name, t);
        }
        for (k, c) in &cells {
            if c.write
                .as_ref()
                .is_some_and(|w| outputs.get(w) != Some(&c.shape))
            {
                return Err(invalid("cell_writer").at("write").at(k).at("cells"));
            }
        }
        for (k, timer) in &timers {
            if timer
                .write
                .as_ref()
                .is_some_and(|w| outputs.get(w) != Some(&Shape::I64))
            {
                return Err(invalid("timer_writer").at("write").at(k).at("timers"));
            }
        }
        let mut public = Fields::new();
        let mut views = Fields::new();
        let mut projected = 0;
        for (k, v) in d["views"].fields()? {
            let v = v.object(&["events", "state"], &[])?;
            let state = table(&v["state"], |id| id.text().map(str::to_owned))?;
            let mut view = View {
                state: Fields::new(),
                events: vec![],
            };
            for (alias, from) in &state {
                let c = cells.get(from).ok_or_else(|| {
                    invalid("unknown_cell")
                        .at(alias)
                        .at("state")
                        .at(k)
                        .at("views")
                })?;
                projected += c.shape.size();
                limits.check_bytes(projected)?;
                view.state.insert(alias.clone(), c.shape.clone());
            }
            let mut events = Vec::new();
            let mut seen = BTreeSet::new();
            for (i, event) in v["events"].list()?.iter().enumerate() {
                let e = event.object(&["name", "from"], &[])?;
                let name = e["name"].text()?;
                if !crate::codec::id(name) || !seen.insert(name) {
                    return Err(invalid("event_name")
                        .at("name")
                        .at(i)
                        .at("events")
                        .at(k)
                        .at("views"));
                }
                let from = e["from"].text()?;
                let t = outputs.get(from).ok_or_else(|| {
                    invalid("unknown_rule")
                        .at("from")
                        .at(i)
                        .at("events")
                        .at(k)
                        .at("views")
                })?;
                projected += t.size();
                limits.check_bytes(projected)?;
                view.events.push(Output {
                    name: name.into(),
                    r#type: t.clone(),
                });
                events.push((name.into(), from.into()));
            }
            public.insert(k.clone(), view);
            views.insert(k.clone(), Projection { state, events });
        }
        let interface = Interface {
            params,
            inputs,
            views: public,
        };
        limits.check_bytes(interface.size())?;
        Ok(Self {
            interface,
            cells,
            timers,
            rules,
            views,
        })
    }

    pub fn order_key<'a>(&self, event: &'a Event) -> (i64, i64, i64, &'a str, i64) {
        let (phase, priority) = if let Some(input) = self.interface.inputs.get(&event.source) {
            (input.phase, input.priority)
        } else {
            let timer = &self.timers[&event.source];
            (timer.phase, timer.priority)
        };
        (event.at, phase, priority, &event.source, event.seq)
    }
}

// Kahn's algorithm avoids recursing down a long chain of cross-rule references.
// Literal data may itself look like an instruction and must not create edges.
fn order(rules: &Fields<Value>) -> Result<Vec<String>> {
    fn collect<'a>(v: &'a Value, deps: &mut BTreeSet<&'a str>) {
        match v {
            Value::List(vs) => match vs.as_slice() {
                [Value::Text(op), ..] if op == "const" => {}
                [Value::Text(op), Value::Text(k)] if op == "out" => {
                    deps.insert(k);
                }
                _ => {
                    for v in vs {
                        collect(v, deps)
                    }
                }
            },
            Value::Record(r) => {
                for v in r.values() {
                    collect(v, deps)
                }
            }
            _ => {}
        }
    }
    let mut pending = BTreeMap::new();
    let mut users: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    let mut ready = BTreeSet::new();
    for (name, v) in rules {
        let r = v.object(&["on", "value", "fuel"], &["when"])?;
        let mut deps = BTreeSet::new();
        collect(&r["value"], &mut deps);
        if let Some(test) = r.get("when") {
            collect(test, &mut deps);
        }
        // Let expression checking report dangling references at their exact source path.
        deps.retain(|dep| rules.contains_key(*dep));
        if deps.is_empty() {
            ready.insert(name.as_str());
        }
        pending.insert(name.as_str(), deps.len());
        for dep in deps {
            users.entry(dep).or_default().push(name);
        }
    }
    let mut result = Vec::new();
    while let Some(id) = ready.pop_first() {
        result.push(id.to_owned());
        for k in users.get(id).into_iter().flatten() {
            let count = pending.get_mut(k).unwrap();
            *count -= 1;
            if *count == 0 {
                ready.insert(*k);
            }
        }
    }
    if result.len() != rules.len() {
        let id = pending
            .iter()
            .find(|(_, n)| **n > 0)
            .expect("unresolved dependency")
            .0;
        return Err(invalid("instant_cycle").at(id).at("rules"));
    }
    Ok(result)
}

struct Context<'a> {
    params: &'a Fields<Shape>,
    cells: &'a Fields<Cell>,
    outputs: &'a Fields<Shape>,
    sources: &'a Fields<Shape>,
    on: &'a Names,
    limits: Limits,
}

impl Context<'_> {
    fn expr(&self, v: &Value, scope: Option<(&Shape, &Shape)>) -> Result<(Expr, Shape)> {
        let Some((op, args)) = v.list()?.split_first() else {
            return Err(invalid("empty_expression"));
        };
        let op = op.text()?;
        let sub = |i: usize, x: &Value| self.expr(x, scope).map_err(|e| e.at(i));
        let pair = match (op, args) {
            ("const" | "param", _) => {
                let (init, t) = initial(v, self.params)?;
                let expr = match init {
                    Initial::Const(x) => Expr::Const(x),
                    Initial::Param(k) => Expr::Param(k),
                };
                (expr, t)
            }
            ("now", []) => (Expr::Now, Shape::I64),
            ("old", [Value::Text(k)]) => {
                let cell = self.cells.get(k).ok_or_else(|| invalid("unknown_cell"))?;
                (Expr::Old(k.clone()), cell.shape.clone())
            }
            ("out", [Value::Text(k)]) => {
                let t = self.outputs.get(k).ok_or_else(|| invalid("unknown_rule"))?;
                (Expr::Out(k.clone()), t.clone())
            }
            ("if", [test, a, b]) => {
                let (cond, t) = sub(1, test)?;
                let (a, ta) = sub(2, a)?;
                let (b, tb) = sub(3, b)?;
                if t != Shape::Bool || ta != tb {
                    return Err(invalid("if_type"));
                }
                (Expr::If(Box::new(cond), Box::new(a), Box::new(b)), ta)
            }
            ("record", [map]) => {
                let mut types = Fields::new();
                let mut fields = Fields::new();
                let mut size = 0;
                for (k, raw) in map.fields()? {
                    let (item, t) = self.expr(raw, scope).map_err(|e| e.at(k).at(1))?;
                    size += t.size();
                    self.limits.check_bytes(size)?;
                    types.insert(k.clone(), t);
                    fields.insert(k.clone(), item);
                }
                (Expr::Record(fields), Shape::Record(types))
            }
            ("field", [value, Value::Text(key)]) => {
                let (expr, t) = sub(1, value)?;
                let Shape::Record(mut fields) = t else {
                    return Err(invalid("field_type"));
                };
                let ty = fields.remove(key).ok_or_else(|| invalid("unknown_field"))?;
                (Expr::Field(Box::new(expr), key.clone()), ty)
            }
            ("list", [t, items]) => {
                let t = Shape::parse(t)?;
                let mut list = Vec::new();
                for (i, raw) in items.list()?.iter().enumerate() {
                    let (item, ty) = self.expr(raw, scope).map_err(|e| e.at(i).at(2))?;
                    if ty != t {
                        return Err(invalid("element_type").at(i).at(2));
                    }
                    list.push(item);
                }
                (Expr::List(list), Shape::List(Box::new(t)))
            }
            ("len", [xs]) => {
                let (expr, t) = sub(1, xs)?;
                if !matches!(t, Shape::List(_)) {
                    return Err(invalid("list_type"));
                }
                (Expr::Len(Box::new(expr)), Shape::I64)
            }
            ("events", [ids]) => {
                let set = names(ids)?;
                if !set.is_subset(self.on) {
                    return Err(invalid("unsubscribed_source"));
                }
                let t = &self.sources[set.first().unwrap()];
                if set.iter().any(|k| &self.sources[k] != t) {
                    return Err(invalid("different_payloads"));
                }
                let event = Shape::Record(Fields::from([
                    ("source".into(), Shape::Text),
                    ("value".into(), t.clone()),
                ]));
                (Expr::Events(set), Shape::List(Box::new(event)))
            }
            ("fold", [xs, init, body]) => {
                let (xs, t) = sub(1, xs)?;
                let Shape::List(item) = t else {
                    return Err(invalid("fold_type"));
                };
                let (init, acc) = sub(2, init)?;
                let (body, t) = self.expr(body, Some((&acc, &item))).map_err(|e| e.at(3))?;
                if t != acc {
                    return Err(invalid("fold_result"));
                }
                (
                    Expr::Fold(Box::new(xs), Box::new(init), Box::new(body)),
                    acc,
                )
            }
            ("acc" | "item", []) => {
                let (acc, item) = scope.ok_or_else(|| invalid("outside_fold"))?;
                if op == "acc" {
                    (Expr::Acc, acc.clone())
                } else {
                    (Expr::Item, item.clone())
                }
            }
            (_, [left, right]) => {
                let (a, ta) = sub(1, left)?;
                let (b, tb) = sub(2, right)?;
                let numeric = ta == tb && matches!(ta, Shape::I64 | Shape::F64);
                let (operator, result) = match (op, &ta) {
                    ("eq", _) if ta == tb => (Op::Eq, Shape::Bool),
                    ("lt", _) if numeric => (Op::Lt, Shape::Bool),
                    ("add", _) if numeric => (Op::Add, ta),
                    ("sub", _) if numeric => (Op::Sub, ta),
                    ("mul", _) if numeric => (Op::Mul, ta),
                    ("div", _) if numeric => (Op::Div, ta),
                    ("rem", Shape::I64) if numeric => (Op::Rem, Shape::I64),
                    ("at", Shape::List(t)) if tb == Shape::I64 => (Op::At, t.as_ref().clone()),
                    ("append", Shape::List(t)) if **t == tb => (Op::Append, ta),
                    _ => return Err(invalid("operator_or_operands")),
                };
                (Expr::Bin(operator, Box::new(a), Box::new(b)), result)
            }
            _ => return Err(invalid("expression")),
        };
        if pair.1.depth() > MAX_DEPTH {
            return Err(limit("nesting"));
        }
        self.limits.check_bytes(pair.1.size())?;
        Ok(pair)
    }
}
