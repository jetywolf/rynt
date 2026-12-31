//! Per-rule evaluation. No clocks, callbacks, shared fuel or writes to live state.
use crate::codec::{EventItem, Wire};
use crate::load::{Expr, Op, Rule};
use crate::probe::Probe;
use crate::*;

pub(crate) type Pulses = Fields<Signal>; // absence from this map means no pulse

enum Stop {
    Silent,
    Missing,
    Fault(Fault),
}
type Local<T> = std::result::Result<T, Stop>;
impl From<Fault> for Stop {
    fn from(f: Fault) -> Self {
        Self::Fault(f)
    }
}

pub(crate) struct Batch<'a> {
    pub at: i64,
    pub events: &'a [Event],
    pub params: &'a Fields<Value>,
    pub old: &'a Fields<Value>,
    pub outputs: &'a Pulses,
}

impl Rule {
    pub fn run(&self, batch: &Batch<'_>, probe: &mut impl Probe) -> Option<Signal> {
        if !batch.events.iter().any(|e| self.on.contains(&e.source)) {
            return None;
        }
        let mut fuel = Fuel(self.fuel as u64);
        let mut compute = || -> Local<Value> {
            if let Some(when) = &self.when {
                probe.key("when");
                let passed = batch.eval(when, None, &mut fuel, probe)? == Value::Bool(true);
                probe.guard(passed);
                if !passed {
                    return Err(Stop::Silent);
                }
                probe.pop();
            }
            probe.key("value");
            let v = batch.eval(&self.value, None, &mut fuel, probe)?;
            if self.schedules && matches!(v, Value::I64(t) if t <= batch.at) {
                return Err(Fault::Schedule.into());
            }
            Ok(v)
        };
        match compute() {
            Ok(v) => Some(Signal::Value(v)),
            Err(Stop::Silent) => None,
            Err(Stop::Missing) => Some(Signal::Missing),
            Err(Stop::Fault(f)) => Some(Signal::Fault(f)),
        }
    }
}

struct Fuel(u64);
impl Fuel {
    fn spend(&mut self, n: u64) -> Local<()> {
        self.0 = self.0.checked_sub(n).ok_or(Fault::Fuel)?;
        Ok(())
    }
    fn copy(&mut self, v: &Value) -> Local<Value> {
        self.spend(v.size())?;
        Ok(v.clone())
    }
}

impl Batch<'_> {
    fn eval<P: Probe>(
        &self,
        expr: &Expr,
        scope: Option<(&Value, &Value)>,
        fuel: &mut Fuel,
        probe: &mut P,
    ) -> Local<Value> {
        fuel.spend(1)?;
        // Evaluation is fail-fast. On a stop, leave the path pointing at the
        // innermost failed node until end() consumes it.
        let mut sub = |i: usize, e: &Expr, probe: &mut P| {
            probe.index(i);
            let v = self.eval(e, scope, fuel, probe)?;
            probe.pop();
            Ok::<_, Stop>(v)
        };
        probe.read(expr);
        let v = match expr {
            Expr::Const(v) => return fuel.copy(v),
            Expr::Param(k) => return fuel.copy(&self.params[k]),
            Expr::Old(k) => return fuel.copy(&self.old[k]),
            Expr::Out(k) => {
                let signal = self.outputs.get(k);
                if let Some(Signal::Value(v)) = signal {
                    return fuel.copy(v);
                }
                probe.propagated(k);
                return Err(match signal {
                    Some(Signal::Missing) => Stop::Missing,
                    Some(Signal::Fault(f)) => (*f).into(),
                    _ => Stop::Silent,
                });
            }
            Expr::Now => Value::I64(self.at),
            Expr::If(c, a, b) => {
                let selected = sub(1, c, probe)? == Value::Bool(true);
                probe.selected(selected);
                if selected {
                    sub(2, a, probe)?
                } else {
                    sub(3, b, probe)?
                }
            }
            Expr::Bin(op, a, b) => {
                let a = sub(1, a, probe)?;
                let b = sub(2, b, probe)?;
                probe.operand(*op, &b);
                binary(*op, a, b)?
            }
            Expr::Record(fields) => {
                let mut values = Fields::new();
                probe.index(1);
                for (k, e) in fields {
                    probe.key(k);
                    let value = self.eval(e, scope, fuel, probe)?;
                    probe.pop();
                    values.insert(k.clone(), value);
                }
                probe.pop();
                Value::Record(values)
            }
            Expr::Field(obj, k) => {
                let Value::Record(mut values) = sub(1, obj, probe)? else {
                    unreachable!("typed record")
                };
                values.remove(k).expect("checked field")
            }
            Expr::List(items) => {
                let mut values = Vec::new();
                probe.index(2);
                for (i, e) in items.iter().enumerate() {
                    values.push(sub(i, e, probe)?);
                }
                probe.pop();
                Value::List(values)
            }
            Expr::Len(xs) => {
                let Value::List(xs) = sub(1, xs, probe)? else {
                    unreachable!("typed list")
                };
                Value::I64(xs.len() as i64)
            }
            Expr::Events(ids) => {
                // Preflight the entire visible list before cloning any payload.
                let selected = || self.events.iter().filter(|e| ids.contains(&e.source));
                let mut bytes = 5;
                let mut count = 0u32;
                for e in selected() {
                    probe.event(e);
                    count = count.checked_add(1).ok_or(Fault::Bounds)?;
                    bytes += EventItem(e).size();
                }
                fuel.spend(bytes)?;
                return Ok(Value::List(
                    selected()
                        .map(|e| {
                            Value::Record(Fields::from([
                                ("source".into(), Value::Text(e.source.clone())),
                                ("value".into(), e.value.clone()),
                            ]))
                        })
                        .collect(),
                ));
            }
            Expr::Fold(xs, init, body) => {
                let Value::List(xs) = sub(1, xs, probe)? else {
                    unreachable!("typed list")
                };
                let mut acc = sub(2, init, probe)?;
                probe.index(3);
                for (i, item) in xs.iter().enumerate() {
                    probe.iteration(i);
                    acc = self.eval(body, Some((&acc, item)), fuel, probe)?;
                    probe.end_iteration();
                }
                probe.pop();
                acc
            }
            Expr::Acc => return fuel.copy(scope.expect("checked fold").0),
            Expr::Item => return fuel.copy(scope.expect("checked fold").1),
        };
        fuel.spend(v.size())?;
        Ok(v)
    }
}

fn binary(op: Op, a: Value, b: Value) -> Local<Value> {
    use Op::*;
    use Value::*;
    match (op, a, b) {
        (Eq, a, b) => Ok(Bool(a == b)),
        (Lt, I64(x), I64(y)) => Ok(Bool(x < y)),
        (Lt, F64(x), F64(y)) => Ok(Bool(x < y)),
        (At, List(mut xs), I64(i)) => {
            let i = usize::try_from(i).map_err(|_| Stop::Missing)?;
            if i >= xs.len() {
                return Err(Stop::Missing);
            }
            Ok(xs.swap_remove(i))
        }
        (Append, List(mut xs), x) => {
            if xs.len() >= u32::MAX as usize {
                return Err(Fault::Bounds.into());
            }
            xs.push(x);
            Ok(List(xs))
        }
        (op, I64(x), I64(y)) => {
            let n = match op {
                Add => x.checked_add(y),
                Sub => x.checked_sub(y),
                Mul => x.checked_mul(y),
                Div => x.checked_div(y),
                Rem if y == -1 => Some(0),
                Rem => x.checked_rem(y),
                _ => unreachable!("typed integer operator"),
            };
            Ok(I64(n.ok_or(Fault::Arithmetic)?))
        }
        (op, F64(x), F64(y)) => {
            let n = match op {
                Add => x + y,
                Sub => x - y,
                Mul => x * y,
                Div => x / y,
                _ => unreachable!("typed float operator"),
            };
            if !n.is_finite() {
                return Err(Fault::Arithmetic.into());
            }
            Ok(F64(if n == 0.0 { 0.0 } else { n }))
        }
        _ => unreachable!("checked operands"),
    }
}
