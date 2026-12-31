//! Conservative two-version isolation proof over the actual loaded instructions.
//! A path is a proof obligation, not a counterexample.
use super::{Checked, Definition, Policy, Report, Verdict};
use crate::load::{Expr, Initial, Plan};
use crate::{Diagnostic, Event, Fields, Program, Shape, Value};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

type Decision = Result<(), Report>;
type Path = Vec<String>;

fn issue(verdict: Verdict, code: &str, path: Path, message: impl Into<String>) -> Report {
    Report {
        verdict,
        issues: vec![Diagnostic {
            code: code.into(),
            path,
            message: message.into(),
        }],
    }
}
fn path(group: &str, id: &str) -> Path {
    vec![group.into(), id.into()]
}

// Roles matter: subscribing to a source doesn't grant a new read of its payload.
type Edge<'a> = (&'a str, &'a str, &'static str);
#[derive(Default)]
struct Graph<'a> {
    edges: BTreeMap<Edge<'a>, Path>,
}
impl<'a> Graph<'a> {
    fn collect(plan: &'a Plan) -> Self {
        let mut g = Self::default();
        for (k, c) in &plan.cells {
            if let Initial::Param(p) = &c.initial {
                g.edges.insert(
                    (p, k, "initial"),
                    vec!["cells".into(), k.clone(), "initial".into()],
                );
            }
            if let Some(rule) = &c.write {
                g.edges.insert(
                    (rule, k, "write"),
                    vec!["cells".into(), k.clone(), "write".into()],
                );
            }
        }
        for (k, t) in &plan.timers {
            if let Some(rule) = &t.write {
                let site = vec!["timers".into(), k.clone(), "write".into()];
                g.edges.insert((rule, k, "schedule"), site.clone());
                // Making a rule a timer writer can fault its other outputs.
                g.edges.insert((k, rule, "deadline_check"), site);
            }
        }
        for (id, r) in &plan.rules {
            for src in &r.on {
                g.edges.insert(
                    (src, id, "activate"),
                    vec!["rules".into(), id.clone(), "on".into()],
                );
            }
            for (field, expr) in [("when", r.when.as_ref()), ("value", Some(&r.value))] {
                if let Some(expr) = expr {
                    g.expr(
                        id,
                        expr,
                        &mut vec!["rules".into(), id.clone(), field.into()],
                    );
                }
            }
        }
        for (k, v) in &plan.views {
            for (alias, cell) in &v.state {
                g.edges.insert(
                    (cell, k, "state"),
                    vec!["views".into(), k.clone(), "state".into(), alias.clone()],
                );
            }
            for (i, (_, rule)) in v.events.iter().enumerate() {
                g.edges.insert(
                    (rule, k, "delivery"),
                    vec![
                        "views".into(),
                        k.clone(),
                        "events".into(),
                        i.to_string(),
                        "from".into(),
                    ],
                );
            }
        }
        g
    }

    fn expr(&mut self, id: &'a str, e: &'a Expr, p: &mut Path) {
        use Expr::*;
        let mut child = |i: usize, x: &'a Expr| {
            p.push(i.to_string());
            self.expr(id, x, p);
            p.pop();
        };
        match e {
            Param(k) | Old(k) | Out(k) => {
                let role = match e {
                    Param(_) => "param",
                    Old(_) => "old",
                    _ => "out",
                };
                self.edges.entry((k, id, role)).or_insert_with(|| p.clone());
            }
            Events(names) => {
                for k in names {
                    self.edges
                        .entry((k, id, "payload"))
                        .or_insert_with(|| p.clone());
                }
            }
            Bin(_, a, b) => {
                child(1, a);
                child(2, b);
            }
            If(a, b, c) | Fold(a, b, c) => {
                child(1, a);
                child(2, b);
                child(3, c);
            }
            Field(value, _) | Len(value) => child(1, value),
            Record(fields) => {
                p.push("1".into());
                for (k, v) in fields {
                    p.push(k.clone());
                    self.expr(id, v, p);
                    p.pop();
                }
                p.pop();
            }
            List(items) => {
                p.push("2".into());
                for (i, v) in items.iter().enumerate() {
                    p.push(i.to_string());
                    self.expr(id, v, p);
                    p.pop();
                }
                p.pop();
            }
            Const(_) | Now | Acc | Item => {}
        }
    }
}

fn changes(a: &Definition, b: &Definition) -> Fields<&'static str> {
    fn diff<T: PartialEq>(
        out: &mut Fields<&'static str>,
        group: &'static str,
        a: &Fields<T>,
        b: &Fields<T>,
    ) {
        for (k, v) in a {
            if Some(v) != b.get(k) {
                out.insert(k.clone(), group);
            }
        }
        for k in b.keys() {
            if !a.contains_key(k) {
                out.insert(k.clone(), group);
            }
        }
    }
    let mut delta = Fields::new();
    diff(&mut delta, "params", &a.params, &b.params);
    diff(&mut delta, "inputs", &a.inputs, &b.inputs);
    diff(&mut delta, "cells", &a.cells, &b.cells);
    diff(&mut delta, "timers", &a.timers, &b.timers);
    diff(&mut delta, "rules", &a.rules, &b.rules);
    diff(&mut delta, "views", &a.views, &b.views);
    delta
}

pub(super) fn review(
    policy: &Policy,
    old: Option<&Checked>,
    next: &Definition,
    program: &Program,
) -> Decision {
    for id in &policy.protect {
        if !next.views.contains_key(id) {
            return Err(issue(
                Verdict::No,
                "protected_view_missing",
                path("views", id),
                "Protected receiver must exist",
            ));
        }
    }
    // The trusted host establishes the initial baseline, even for read-only IDs.
    let Some(old) = old else { return Ok(()) };
    if old.program.0.packet == program.0.packet {
        return Ok(());
    }
    let delta = changes(&old.definition, next);
    for (k, group) in &delta {
        if !policy.permits(k) {
            return Err(issue(
                Verdict::No,
                "not_writable",
                path(group, k),
                "Modification is outside the write grant",
            ));
        }
    }
    let before = Graph::collect(&old.program.0.plan);
    let after = Graph::collect(&program.0.plan);
    for (edge, site) in &after.edges {
        let (src, dst, role) = *edge;
        if !before.edges.contains_key(edge) && (!policy.permits(src) || !policy.permits(dst)) {
            return Err(issue(
                Verdict::No,
                "edge_denied",
                site.clone(),
                format!("New {role} edge {src} -> {dst} requires both endpoints"),
            ));
        }
    }
    if policy.protect.is_empty() {
        return Ok(());
    }

    // Only an actual legal difference refutes behavior. A successful sample
    // never proves the universal claim.
    witness(policy, old, next, program)?;

    let mut successors: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for &(src, dst, _) in before.edges.keys().chain(after.edges.keys()) {
        successors.entry(src).or_default().push(dst);
    }
    let mut reached: BTreeSet<&str> = delta.keys().map(String::as_str).collect();
    let mut queue: VecDeque<_> = reached.iter().copied().collect();
    let mut parent = BTreeMap::new();
    while let Some(id) = queue.pop_front() {
        if policy.protect.contains(id) {
            let mut route = vec![id];
            let mut source = id;
            while let Some(&prev) = parent.get(source) {
                route.push(prev);
                source = prev;
            }
            route.reverse();
            return Err(issue(
                Verdict::Unknown,
                "protected_path",
                path(delta[source], source),
                format!("Unproved dependency: {}", route.join(" -> ")),
            ));
        }
        for &dst in successors.get(id).into_iter().flatten() {
            if reached.insert(dst) {
                queue.push_back(dst);
                parent.insert(dst, id);
            }
        }
    }
    resources(old, next, program, &reached)
}

fn sample(t: &Shape) -> Value {
    match t {
        Shape::Bool => Value::Bool(false),
        Shape::I64 => Value::I64(0),
        Shape::F64 => Value::F64(0.0),
        Shape::Text => Value::Text(String::new()),
        Shape::Bytes => Value::Bytes(vec![]),
        Shape::List(_) => Value::List(vec![]),
        Shape::Record(fields) => {
            Value::Record(fields.iter().map(|(k, t)| (k.clone(), sample(t))).collect())
        }
    }
}

fn witness(policy: &Policy, old: &Checked, next: &Definition, program: &Program) -> Decision {
    let params = old
        .definition
        .params
        .iter()
        .map(|(k, t)| (k.clone(), sample(t)))
        .collect();
    let Ok(a) = old.program.start(&params) else {
        return Ok(());
    };
    let Ok(b) = program.start(&params) else {
        return Err(issue(
            Verdict::No,
            "initial_rejected",
            vec!["params".into()],
            "A previously accepted initialization is rejected",
        ));
    };
    for id in &policy.protect {
        if let Ok(oa) = a.observe(id) {
            if b.observe(id).as_ref().ok() != Some(&oa) {
                let mut site = path("views", id);
                let view = &next.views[id];
                if view == &old.definition.views[id] {
                    for cell in view.state.values() {
                        if a.mem.cells[cell] != b.mem.cells[cell] {
                            site = vec!["cells".into(), cell.clone(), "initial".into()];
                            break;
                        }
                    }
                }
                return Err(issue(
                    Verdict::No,
                    "protected_initial",
                    site,
                    format!("Initial observation differs for {id}"),
                ));
            }
        }
    }
    for (id, input) in &old.definition.inputs {
        if next.inputs.get(id).map(|x| &x.r#type) == Some(&input.r#type) {
            continue;
        }
        let event = [Event {
            source: id.clone(),
            at: 0,
            seq: 0,
            value: sample(&input.r#type),
        }];
        if a.fork().is_ok_and(|mut x| x.feed(1, &event).is_ok())
            && b.fork().is_ok_and(|mut x| x.feed(1, &event).is_err())
        {
            return Err(issue(
                Verdict::No,
                "input_rejected",
                path("inputs", id),
                "Previously legal input rejected at time zero",
            ));
        }
    }
    Ok(())
}

fn fixed(t: &Shape) -> bool {
    match t {
        Shape::Bool | Shape::I64 | Shape::F64 => true,
        Shape::Record(fields) => fields.values().all(fixed),
        _ => false,
    }
}

// Even disconnected subgraphs share input admission and the snapshot ceiling.
// For every old history, preserve the schedule and show retained bytes cannot
// increase. A local fault can change the size of a retained delivery.
fn resources(
    old: &Checked,
    next: &Definition,
    program: &Program,
    reached: &BTreeSet<&str>,
) -> Decision {
    let unknown = |code, site| {
        Err(issue(
            Verdict::Unknown,
            code,
            site,
            "Cannot prove unchanged admission for every old history",
        ))
    };
    let prev = &old.definition;
    if prev.params != next.params {
        return unknown("parameter_domain", vec!["params".into()]);
    }
    if prev.inputs != next.inputs {
        return unknown("input_domain", vec!["inputs".into()]);
    }
    for id in prev.timers.keys().chain(next.timers.keys()) {
        if reached.contains(id.as_str()) {
            return unknown("shared_schedule", path("timers", id));
        }
    }
    for (id, cell) in &program.0.plan.cells {
        if reached.contains(id.as_str())
            && !(fixed(&cell.shape)
                && old
                    .program
                    .0
                    .plan
                    .cells
                    .get(id)
                    .is_some_and(|c| c.shape == cell.shape))
        {
            return unknown("cell_size", path("cells", id));
        }
    }
    for (id, view) in &next.views {
        if view.events.is_empty() {
            continue;
        }
        if prev.views.get(id).map(|v| &v.events) != Some(&view.events)
            || view
                .events
                .iter()
                .any(|e| reached.contains(e.from.as_str()))
        {
            return unknown("delivery_size", path("views", id));
        }
    }
    if program.0.packet.len() > old.program.0.packet.len() {
        return unknown("packet_growth", vec![]);
    }
    Ok(())
}

/// No implicit widening: even untaken arms and delayed producers require grants.
pub(super) fn closed_scope(plan: &Plan, ids: &BTreeSet<String>) -> bool {
    let rules: BTreeSet<_> = plan.rules.iter().map(|(id, _)| id).collect();
    ids.iter().any(|k| rules.contains(k))
        && ids.iter().all(|k| {
            rules.contains(k)
                || plan.interface.inputs.contains_key(k)
                || plan.interface.params.contains_key(k)
                || plan.cells.contains_key(k)
                || plan.timers.contains_key(k)
        })
        && Graph::collect(plan)
            .edges
            .keys()
            .all(|(from, to, _)| !ids.contains(*to) || ids.contains(*from))
}
