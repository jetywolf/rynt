//! Authorized, one-batch diagnostics. Only the trusted host holds the document,
//! inspector and instance. Give a client just its scoped report.
use super::{verify, Document, Report, Revision, Verdict};
use crate::load::{Expr, Op, Rule};
use crate::probe::Probe;
use crate::{
    invalid, Code, Error, Event, Fault, Fields, Instance, Program, Result, Signal, Step, Value, END,
};
use std::collections::BTreeSet;

/// Check the declared event-name -> required writer bindings on one receiver.
/// This proves wiring only, never that an event occurred or an action succeeded.
pub fn check_coverage(
    doc: &Document,
    revision: &Revision,
    receiver: &str,
    required: &Fields<String>,
) -> Result<Report> {
    if required.is_empty() {
        return Err(invalid("empty_coverage"));
    }
    let root = doc.at(revision)?.clone();
    let program = &root
        .current
        .as_ref()
        .ok_or_else(|| Error::new(Code::Denied, "unapproved_document"))?
        .program;
    let view = program.0.plan.views.get(receiver);
    let mut issues = vec![];
    for (name, writer) in required {
        let port = view.and_then(|v| {
            v.events
                .iter()
                .enumerate()
                .find(|(_, (event, _))| event == name)
        });
        let mut path = vec!["views".to_owned(), receiver.into(), "events".into()];
        let code = match port {
            Some((_, (_, actual))) if actual == writer => continue,
            Some((index, _)) => {
                path.extend([index.to_string(), "from".into()]);
                "check_miswired"
            }
            None => "check_missing",
        };
        issues.push(crate::Diagnostic {
            code: code.into(),
            path,
            message: format!("Expected {receiver}.{name} from {writer}"),
        });
    }
    drop(doc.at(revision)?);
    Ok(Report {
        verdict: if issues.is_empty() {
            Verdict::Yes
        } else {
            Verdict::No
        },
        issues,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TraceLimits {
    /// Maximum number of facts in one report.
    pub facts: usize,
    /// Maximum total UTF-8 identifier/path bytes plus 8 per iteration index.
    pub bytes: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    NotTriggered,
    GuardFalse,
    UpstreamSilent,
    Bool(bool),
    /// A successful non-boolean value. Reports omit payloads.
    Value,
    Missing,
    Fault(Fault),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventKey {
    pub source: String,
    pub seq: i64,
    pub timer: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimerChange {
    Held,
    Expired,
    Cancelled,
    Armed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FactKind {
    /// A subscribed event in this batch, irrespective of guard or payload access.
    Wake(EventKey),
    /// The events expression evaluated, even if the selected list was empty.
    EventList,
    Event(EventKey),
    Parameter(String),
    Old(String),
    Output(String),
    Now,
    Accumulator,
    Item,
    Guard(bool),
    Branch(bool),
    ListIndex(i64),
    ZeroDivisor,
    /// via is present only when a stop propagated along an evaluated out edge.
    End {
        outcome: Outcome,
        via: Option<String>,
    },
    Cell {
        writer: String,
        written: bool,
    },
    Timer {
        writer: Option<String>,
        change: TimerChange,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fact {
    /// Stable definition path, with tuple operands numbered from one.
    pub path: Vec<String>,
    /// Zero-based iteration indices from outermost to innermost fold.
    pub iterations: Vec<usize>,
    pub kind: FactKind,
}

/// An owned report bound to an approved revision and an exact program match.
/// Truncation is a gap in evidence. It never changes rule fuel or a live run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trace {
    pub revision: Revision,
    pub at: i64,
    pub truncated: bool,
    facts: Vec<Fact>,
    ends: Fields<usize>,
}

impl Trace {
    pub fn facts(&self) -> &[Fact] {
        &self.facts
    }

    /// Absence means outside scope or incomplete evidence, never "not triggered".
    pub fn outcome(&self, rule: &str) -> Option<&Outcome> {
        let FactKind::End { outcome, .. } = &self.facts[*self.ends.get(rule)?].kind else {
            return None;
        };
        Some(outcome)
    }

    /// Terminal sites from the requested rule back to the originating stop.
    /// The evaluator resolves producers before consumers, so these edges form a DAG.
    pub fn chain<'a>(&'a self, rule: &str) -> Vec<&'a Fact> {
        let mut result = Vec::new();
        let mut cursor = self.ends.get(rule);
        while let Some(&index) = cursor {
            let fact = &self.facts[index];
            result.push(fact);
            cursor = match &fact.kind {
                FactKind::End { via: Some(id), .. } => self.ends.get(id),
                _ => None,
            };
        }
        result
    }

    pub fn faults(&self) -> impl Iterator<Item = &Fact> {
        self.facts.iter().filter(|f| {
            matches!(
                f.kind,
                FactKind::End {
                    outcome: Outcome::Fault(_),
                    ..
                }
            )
        })
    }
}

/// A scoped, revision-bound authorization. IDs form a closed read set.
/// Creation and use are restricted to the trusted document owner.
pub struct Inspector<'a> {
    doc: &'a Document,
    revision: Revision,
    program: Program,
    ids: BTreeSet<String>,
    limits: TraceLimits,
}
impl<'a> Inspector<'a> {
    pub fn authorize(
        doc: &'a Document,
        revision: &Revision,
        ids: impl IntoIterator<Item = impl Into<String>>,
        limits: TraceLimits,
    ) -> Result<Self> {
        if limits.facts == 0 || limits.bytes == 0 {
            return Err(invalid("trace_limits"));
        }
        let root = doc.at(revision)?.clone();
        let approved = root
            .current
            .as_ref()
            .ok_or_else(|| Error::new(Code::Denied, "unapproved_document"))?;
        let ids = ids.into_iter().map(Into::into).collect();
        if !verify::closed_scope(&approved.program.0.plan, &ids) {
            return Err(Error::new(Code::Denied, "inspection_scope"));
        }
        Ok(Self {
            doc,
            revision: revision.clone(),
            program: approved.program.clone(),
            ids,
            limits,
        })
    }

    /// Replay one step on a private fork. None covers waiting, end and batches
    /// with no authorized source. Neither an instance nor a global step is returned.
    pub fn replay(&self, before: &Instance) -> Result<Option<Trace>> {
        drop(self.doc.at(&self.revision)?);
        if self.program.0.packet != before.program.0.packet {
            return Err(Error::new(Code::Conflict, "program_binding"));
        }
        let mut recorder = Recorder::new(self);
        let result = before.fork()?.step_with(&mut recorder);
        drop(self.doc.at(&self.revision)?);
        // Never expose the existence or failure of a hidden-only batch.
        if recorder.trace.is_none() {
            return Ok(None);
        }
        match result? {
            Step::Advanced(_) => Ok(recorder.trace),
            Step::Waiting { .. } | Step::End => Ok(None),
        }
    }
}

struct Recorder<'a> {
    inspector: &'a Inspector<'a>,
    remaining: TraceLimits,
    trace: Option<Trace>,
    path: Vec<String>,
    iterations: Vec<usize>,
    active: bool,
    triggered: bool,
    via: Option<String>,
}

impl<'a> Recorder<'a> {
    fn new(inspector: &'a Inspector<'a>) -> Self {
        Self {
            inspector,
            remaining: inspector.limits,
            trace: None,
            path: vec![],
            iterations: vec![],
            active: false,
            triggered: false,
            via: None,
        }
    }

    fn visible(&self, id: &str) -> bool {
        self.trace.as_ref().is_some_and(|t| !t.truncated) && self.inspector.ids.contains(id)
    }
    fn event_key(&self, e: &Event) -> EventKey {
        EventKey {
            source: e.source.clone(),
            seq: e.seq,
            timer: self.inspector.program.0.plan.timers.contains_key(&e.source),
        }
    }
    fn record(&mut self, kind: FactKind) {
        if !self.active {
            return;
        }
        let Some(t) = &mut self.trace else { return };
        let detail = match &kind {
            FactKind::Wake(k) | FactKind::Event(k) => k.source.len(),
            FactKind::Parameter(k)
            | FactKind::Old(k)
            | FactKind::Output(k)
            | FactKind::Cell { writer: k, .. } => k.len(),
            FactKind::End { via: Some(k), .. }
            | FactKind::Timer {
                writer: Some(k), ..
            } => k.len(),
            _ => 0,
        };
        let size =
            self.path.iter().map(String::len).sum::<usize>() + detail + 8 * self.iterations.len();
        if self.remaining.facts == 0 || size > self.remaining.bytes {
            t.truncated = true;
            self.active = false;
            return;
        }
        self.remaining.facts -= 1;
        self.remaining.bytes -= size;
        if matches!(kind, FactKind::End { .. }) {
            t.ends.insert(self.path[1].clone(), t.facts.len());
        }
        t.facts.push(Fact {
            path: self.path.clone(),
            iterations: self.iterations.clone(),
            kind,
        });
    }
    fn effect(&mut self, table: &str, id: &str, kind: FactKind) {
        self.active = true;
        self.path = vec![table.into(), id.into(), "write".into()];
        self.iterations.clear();
        self.record(kind);
        self.active = false;
    }
}

impl Probe for Recorder<'_> {
    fn batch(&mut self, at: i64, events: &[Event]) {
        if events
            .iter()
            .any(|e| self.inspector.ids.contains(&e.source))
        {
            self.trace = Some(Trace {
                revision: self.inspector.revision.clone(),
                at,
                truncated: false,
                facts: vec![],
                ends: Fields::new(),
            });
        }
    }
    fn begin(&mut self, id: &str, rule: &Rule, events: &[Event]) {
        self.active = self.visible(id);
        if !self.active {
            return;
        }
        self.triggered = false;
        self.via = None;
        self.iterations.clear();
        self.path = vec!["rules".into(), id.into(), "on".into()];
        for e in events.iter().filter(|e| rule.on.contains(&e.source)) {
            self.triggered = true;
            self.record(FactKind::Wake(self.event_key(e)));
            if !self.active {
                return;
            }
        }
        if self.triggered {
            self.pop();
        }
    }
    fn key(&mut self, key: &str) {
        if self.active {
            self.path.push(key.into());
        }
    }
    fn index(&mut self, i: usize) {
        if self.active {
            self.path.push(i.to_string());
        }
    }
    fn pop(&mut self) {
        if self.active {
            self.path.pop();
        }
    }
    fn iteration(&mut self, i: usize) {
        if self.active {
            self.iterations.push(i);
        }
    }
    fn end_iteration(&mut self) {
        if self.active {
            self.iterations.pop();
        }
    }
    fn read(&mut self, e: &Expr) {
        if !self.active {
            return;
        }
        self.record(match e {
            Expr::Param(k) => FactKind::Parameter(k.clone()),
            Expr::Old(k) => FactKind::Old(k.clone()),
            Expr::Out(k) => FactKind::Output(k.clone()),
            Expr::Now => FactKind::Now,
            Expr::Events(_) => FactKind::EventList,
            Expr::Acc => FactKind::Accumulator,
            Expr::Item => FactKind::Item,
            _ => return,
        });
    }
    fn event(&mut self, e: &Event) {
        if self.active {
            self.record(FactKind::Event(self.event_key(e)));
        }
    }
    fn selected(&mut self, condition: bool) {
        self.record(FactKind::Branch(condition));
    }
    fn guard(&mut self, passed: bool) {
        self.record(FactKind::Guard(passed));
    }
    fn operand(&mut self, op: Op, right: &Value) {
        if !self.active {
            return;
        }
        match (op, right) {
            (Op::At, Value::I64(i)) => self.record(FactKind::ListIndex(*i)),
            (Op::Div | Op::Rem, Value::I64(0)) | (Op::Div, Value::F64(0.0)) => {
                self.record(FactKind::ZeroDivisor)
            }
            _ => {}
        }
    }
    fn propagated(&mut self, source: &str) {
        if self.active {
            self.via = Some(source.into());
        }
    }
    fn end(&mut self, signal: Option<&Signal>) {
        if !self.active {
            return;
        }
        let via = self.via.take();
        let outcome = match signal {
            None if !self.triggered => Outcome::NotTriggered,
            None if via.is_some() => Outcome::UpstreamSilent,
            None => Outcome::GuardFalse,
            Some(Signal::Value(Value::Bool(b))) => Outcome::Bool(*b),
            Some(Signal::Value(_)) => Outcome::Value,
            Some(Signal::Missing) => Outcome::Missing,
            Some(Signal::Fault(f)) => Outcome::Fault(*f),
        };
        self.record(FactKind::End { outcome, via });
        self.active = false;
    }
    fn cell(&mut self, id: &str, writer: &str, written: bool) {
        if self.visible(id) {
            self.effect(
                "cells",
                id,
                FactKind::Cell {
                    writer: writer.into(),
                    written,
                },
            );
        }
    }
    fn timer(&mut self, id: &str, writer: Option<&str>, due: bool, update: Option<&Value>) {
        if !self.visible(id) {
            return;
        }
        let change = match update {
            Some(Value::I64(END)) => TimerChange::Cancelled,
            Some(_) => TimerChange::Armed,
            None if due => TimerChange::Expired,
            None => TimerChange::Held,
        };
        self.effect(
            "timers",
            id,
            FactKind::Timer {
                writer: writer.map(str::to_owned),
                change,
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dev::{Cell, Definition, Expr as E, Policy, Port, Rule, Timer, View};
    use crate::{Input, Limits, Shape};

    // Compare the actual instrumented fork (not merely its unmodified parent)
    // against a second run taking only the public step() path.
    #[test]
    fn instrumented_commit_matches_ordinary_commit() {
        let limits = Limits {
            bytes: 100000,
            events: 8,
            fuel: 10000,
        };
        let mut d = Definition::default();
        d.inputs.insert(
            "in".into(),
            Input {
                r#type: Shape::I64,
                phase: 0,
                priority: 0,
            },
        );
        d.cells.insert(
            "stored".into(),
            Cell {
                initial: E::int(0),
                write: Some("calc".into()),
            },
        );
        d.timers.insert(
            "wake".into(),
            Timer {
                first: Some(1),
                phase: 1,
                priority: 0,
                write: None,
            },
        );
        d.rules.insert(
            "calc".into(),
            Rule {
                on: vec!["in".into(), "wake".into()],
                when: None,
                value: E::fold(
                    E::events(["in", "wake"]),
                    E::int(12),
                    E::call("div", [E::acc(), E::item().field("value")]),
                ),
                fuel: 4096,
            },
        );
        d.views.insert(
            "out".into(),
            View {
                state: Fields::from([("stored".into(), "stored".into())]),
                events: vec![Port {
                    name: "calculated".into(),
                    from: "calc".into(),
                }],
            },
        );
        let doc = Document::open(&Policy::unrestricted(), limits, None).unwrap();
        let rev = doc
            .commit(&doc.read().unwrap().revision, &d)
            .unwrap()
            .revision
            .unwrap();
        let p = Program::load(&doc.build(&rev).unwrap(), limits).unwrap();
        for facts in [1, 128] {
            let inspector = Inspector::authorize(
                &doc,
                &rev,
                ["in", "wake", "calc", "stored"],
                TraceLimits { facts, bytes: 4096 },
            )
            .unwrap();
            let mut run = p.start(&Fields::new()).unwrap();
            let mut observed = run.fork().unwrap();
            for x in [&mut run, &mut observed] {
                x.feed(
                    END,
                    &[
                        Event {
                            at: 0,
                            seq: 1,
                            source: "in".into(),
                            value: Value::I64(2),
                        },
                        Event {
                            at: 1,
                            seq: 2,
                            source: "in".into(),
                            value: Value::I64(0),
                        },
                    ],
                )
                .unwrap();
            }
            for _ in 0..3 {
                let mut recorder = Recorder::new(&inspector);
                let expected = run.step().unwrap();
                assert_eq!(observed.step_with(&mut recorder).unwrap(), expected);
                assert_eq!(observed.snapshot().unwrap(), run.snapshot().unwrap());
                assert_eq!(
                    observed.observe("out").unwrap(),
                    run.observe("out").unwrap()
                );
                if let Step::Advanced(_) = expected {
                    assert_eq!(recorder.trace.unwrap().truncated, facts == 1);
                }
            }
        }
    }
}
