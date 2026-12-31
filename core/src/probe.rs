//! Private, statically dispatched hooks. Only the dev tool can supply a
//! recorder. The ordinary runtime specializes the same evaluator for ().
use crate::load::{Expr, Op, Rule};
use crate::{Event, Signal, Value};

#[allow(unused_variables)]
pub(crate) trait Probe {
    fn batch(&mut self, at: i64, events: &[Event]) {}
    fn begin(&mut self, id: &str, rule: &Rule, events: &[Event]) {}
    fn key(&mut self, key: &str) {}
    fn index(&mut self, index: usize) {}
    fn pop(&mut self) {}
    fn iteration(&mut self, index: usize) {}
    fn end_iteration(&mut self) {}
    fn read(&mut self, expr: &Expr) {}
    fn event(&mut self, event: &Event) {}
    fn guard(&mut self, passed: bool) {}
    fn selected(&mut self, condition: bool) {}
    fn operand(&mut self, op: Op, right: &Value) {}
    fn propagated(&mut self, source: &str) {}
    fn end(&mut self, signal: Option<&Signal>) {}
    fn cell(&mut self, id: &str, writer: &str, written: bool) {}
    fn timer(&mut self, id: &str, writer: Option<&str>, due: bool, update: Option<&Value>) {}
}

impl Probe for () {}
