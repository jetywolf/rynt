#![cfg(feature = "dev")]
#[path = "../examples/diagnostics/src/action.rs"]
mod action;
#[path = "../examples/diagnostics/src/model.rs"]
mod model;

use model::{build, event, model};
use rynt::dev::diagnostics::{
    check_coverage, FactKind as F, Inspector, Outcome as O, TimerChange, TraceLimits,
};
use rynt::dev::{Definition, Expr as E, Rule, Verdict};
use rynt::{Code, Fault, Fields, Shape, Signal, Step, Value, END};

const GRANT: [&str; 10] = [
    "attempt", "extra", "credit", "allowed", "debit", "ratio", "gate", "release", "forward",
    "finish",
];
const BUDGET: TraceLimits = TraceLimits {
    facts: 256,
    bytes: 16384,
};

fn command(at: i64, id: i64, n: i64) -> [rynt::Event; 3] {
    [
        event("attempt", at, id, n),
        event("ticket", at, id, id),
        event("finish", at + 2, id, id),
    ]
}

#[test]
fn distinguishes_silence_false_missing_and_failure() {
    let (doc, rev, p) = build(&model(3)).unwrap();
    let inspector = Inspector::authorize(
        &doc,
        &rev,
        GRANT
            .into_iter()
            .chain(["receipt", "chain", "left", "right", "new_left", "new_right"]),
        BUDGET,
    )
    .unwrap();
    let mut observed = vec![];
    for (name, x) in [("attempt", 1), ("attempt", 0), ("extra", 3)] {
        let mut run = p.start(&Fields::new()).unwrap();
        run.feed(1, &[event(name, 0, 1, x)]).unwrap();
        let t = inspector.replay(&run).unwrap().unwrap();
        assert_eq!(t.revision, rev);
        assert!(!t.truncated);
        assert_eq!(t.outcome("receipt"), Some(&O::NotTriggered));
        assert_eq!(t.outcome("identify"), None);
        assert_eq!(t.outcome("debit"), Some(&O::Value));
        if name == "extra" {
            assert_eq!(t.outcome("gate"), Some(&O::Missing));
            assert_eq!(
                t.chain("gate").last().unwrap().path,
                ["rules", "ratio", "value", "2", "2", "1"]
            );
        } else if x == 1 {
            assert_eq!(t.outcome("gate"), Some(&O::Bool(false)));
            assert_eq!(t.outcome("release"), Some(&O::GuardFalse));
            assert_eq!(t.outcome("forward"), Some(&O::UpstreamSilent));
            assert_eq!(t.chain("forward").len(), 2);
            assert_eq!(t.chain("forward")[1].path, ["rules", "release", "when"]);
            assert_eq!(t.faults().count(), 0);
        } else {
            assert_eq!(t.faults().count(), 4);
            assert_eq!(
                t.chain("forward")
                    .iter()
                    .map(|f| f.path.join("."))
                    .collect::<Vec<_>>(),
                [
                    "rules.forward.value",
                    "rules.release.when",
                    "rules.gate.value.1",
                    "rules.ratio.value.2"
                ]
            );
            assert!(t
                .facts()
                .iter()
                .any(|f| f.kind == F::ZeroDivisor && f.path == ["rules", "ratio", "value", "2"]));
        }
        assert!(t
            .facts()
            .iter()
            .any(|f| matches!(&f.kind,F::Cell{writer,written:true} if writer=="debit")));
        assert!(t.facts().iter().any(|f|matches!(&f.kind,F::Cell{writer,written} if writer=="gate" && *written==(name=="attempt"&&x==1))));
        run.step().unwrap();
        observed.push(run.observe("screen").unwrap());
    }
    assert!(observed.windows(2).all(|p| p[0] == p[1]));
}

#[test]
fn actual_inputs_follow_evaluation_order_and_skip_dead_arms() {
    let mut d = model(3);
    d.params.insert("amount".into(), Shape::I64);
    d.rules.get_mut("debit").unwrap().value =
        E::call("sub", [E::old("credit"), E::param("amount")]);
    let (doc, rev, p) = build(&d).unwrap();
    let inspector =
        Inspector::authorize(&doc, &rev, GRANT.into_iter().chain(["amount"]), BUDGET).unwrap();
    let mut run = p
        .start(&Fields::from([("amount".into(), Value::I64(1))]))
        .unwrap();
    run.feed(
        1,
        &[
            event("extra", 0, 10, 17),
            event("attempt", 0, 8, 2),
            event("attempt", 0, 2, 7),
        ],
    )
    .unwrap();
    let t = inspector.replay(&run).unwrap().unwrap();
    let mut wakes = vec![];
    let mut reads = vec![];
    for f in t.facts().iter().filter(|f| f.path[1] == "ratio") {
        assert_ne!(f.path.get(3).map(String::as_str), Some("3"));
        match &f.kind {
            F::Wake(k) => wakes.push((k.source.as_str(), k.seq)),
            F::Event(k) => reads.push((k.source.as_str(), k.seq)),
            _ => {}
        }
    }
    assert_eq!(wakes, [("attempt", 2), ("attempt", 8), ("extra", 10)]);
    assert_eq!(reads, [("attempt", 2), ("attempt", 8)]);
    for k in [
        F::Old("credit".into()),
        F::Parameter("amount".into()),
        F::Output("ratio".into()),
        F::ListIndex(0),
        F::Branch(true),
        F::Guard(true),
    ] {
        assert!(t.facts().iter().any(|f| f.kind == k));
    }
}

#[test]
fn grant_is_closed_and_bound_to_revision_and_program() {
    let d = model(3);
    let (doc, rev, p) = build(&d).unwrap();
    for ids in [
        vec![],
        vec!["audit"],
        vec!["gate"],
        vec!["gate", "ratio", "attempt"],
        vec!["credit", "attempt", "extra"],
        vec!["unknown", "attempt", "extra", "ratio"],
    ] {
        assert_eq!(
            Inspector::authorize(&doc, &rev, ids, BUDGET)
                .err()
                .unwrap()
                .code,
            Code::Denied
        );
    }
    let probe = Inspector::authorize(&doc, &rev, ["ratio", "extra", "attempt"], BUDGET).unwrap();
    let mut plain = p.start(&Fields::new()).unwrap();
    let mut hidden = plain.fork().unwrap();
    plain.feed(1, &[event("attempt", 0, 1, 1)]).unwrap();
    hidden
        .feed(
            1,
            &[event("ticket", 0, 1, 12345), event("attempt", 0, 1, 1)],
        )
        .unwrap();
    let trace = probe.replay(&plain).unwrap().unwrap();
    assert_eq!(probe.replay(&hidden).unwrap().unwrap(), trace);
    assert!(trace.facts().iter().all(|f| f.path[1] == "ratio"));
    assert!(trace.outcome("debit").is_none());
    let mut only_hidden = p.start(&Fields::new()).unwrap();
    assert!(probe.replay(&only_hidden).unwrap().is_none());
    only_hidden.feed(END, &[event("ticket", 0, 1, 1)]).unwrap();
    for _ in 0..3 {
        assert!(probe.replay(&only_hidden).unwrap().is_none());
        only_hidden.step().unwrap();
    }
    let (_, _, other) = build(&model(2)).unwrap();
    assert_eq!(
        probe
            .replay(&other.start(&Fields::new()).unwrap())
            .unwrap_err()
            .code,
        Code::Conflict
    );
    let new = doc.commit(&rev, &d).unwrap().revision.unwrap();
    assert_eq!(probe.replay(&plain).unwrap_err().code, Code::Conflict);
    assert_eq!(
        Inspector::authorize(&doc, &rev, GRANT, BUDGET)
            .err()
            .unwrap()
            .code,
        Code::Conflict
    );
    assert!(Inspector::authorize(&doc, &new, GRANT, BUDGET).is_ok());
}

#[test]
fn truncated_reports_do_not_spend_rule_fuel_or_change_snapshots() {
    let (doc, rev, p) = build(&model(3)).unwrap();
    let mut x = p.start(&Fields::new()).unwrap();
    x.feed(END, &command(0, 1, 2)).unwrap();
    let mut control = x.fork().unwrap();
    let grant = GRANT.into_iter().chain([
        "receipt",
        "chain",
        "left",
        "right",
        "new_left",
        "new_right",
        "background",
    ]);
    let probes = [
        BUDGET,
        TraceLimits { facts: 1, ..BUDGET },
        TraceLimits { bytes: 1, ..BUDGET },
    ]
    .map(|b| Inspector::authorize(&doc, &rev, grant.clone(), b).unwrap());
    for time in 0..3 {
        let before = x.snapshot().unwrap();
        for (i, inspector) in probes.iter().enumerate() {
            let trace = inspector.replay(&x).unwrap().unwrap();
            assert_eq!(trace.at, time);
            assert_eq!(trace.truncated, i != 0);
            if i == 1 {
                assert_eq!(trace.facts().len(), 1);
            }
            if i == 2 {
                assert!(trace.facts().is_empty());
                assert_eq!(trace.outcome("gate"), None);
            }
            assert_eq!(x.snapshot().unwrap(), before);
        }
        assert_eq!(x.step().unwrap(), control.step().unwrap());
        assert_eq!(x.snapshot().unwrap(), control.snapshot().unwrap());
        for id in ["audit", "effects", "screen"] {
            assert_eq!(x.observe(id).unwrap(), control.observe(id).unwrap());
        }
    }
    assert_eq!(x.step().unwrap(), Step::End);
}

#[test]
fn first_failure_has_fold_iteration_and_exact_record_list_path() {
    let mut d = model(3);
    let mut value = E::call("div", [E::int(12), E::item()]);
    value = E::fold(
        E::list(Shape::I64, [E::int(2), E::int(0), E::int(9)]),
        E::int(0),
        value,
    );
    value = E::fold(E::list(Shape::I64, [E::int(1)]), E::int(0), value);
    value = E::list(Shape::I64, [value]);
    d.rules.insert(
        "nested".into(),
        Rule {
            on: vec!["attempt".into()],
            when: None,
            value: E::record(Fields::from([("part".into(), value)])),
            fuel: 10000,
        },
    );
    let (doc, rev, p) = build(&d).unwrap();
    let inspector = Inspector::authorize(&doc, &rev, ["attempt", "nested"], BUDGET).unwrap();
    let mut run = p.start(&Fields::new()).unwrap();
    run.feed(1, &[event("attempt", 0, 1, 2)]).unwrap();
    let trace = inspector.replay(&run).unwrap().unwrap();
    let root = trace.faults().next().unwrap();
    assert_eq!(
        root.path,
        ["rules", "nested", "value", "1", "part", "2", "0", "3", "3"]
    );
    assert_eq!(root.iterations, [0, 1]);
    assert_eq!(trace.outcome("nested"), Some(&O::Fault(Fault::Arithmetic)));
    assert!(!trace.facts().iter().any(|f| f.iterations == [0, 2]));
}

#[test]
fn local_copy_fuel_is_not_a_propagated_producer_failure() {
    let mut d = model(3);
    d.rules.get_mut("gate").unwrap().fuel = 2; // enter eq, enter out, cannot copy the i64
    let (doc, rev, p) = build(&d).unwrap();
    let probe = Inspector::authorize(&doc, &rev, GRANT, BUDGET).unwrap();
    let mut run = p.start(&Fields::new()).unwrap();
    run.feed(1, &[event("attempt", 0, 1, 2)]).unwrap();
    let t = probe.replay(&run).unwrap().unwrap();
    assert_eq!(t.outcome("ratio"), Some(&O::Value));
    assert_eq!(t.outcome("gate"), Some(&O::Fault(Fault::Fuel)));
    assert_eq!(t.chain("gate").len(), 1);
    assert_eq!(
        t.chain("forward").last().unwrap().path,
        ["rules", "gate", "value", "1"]
    );
    run.step().unwrap();
    assert!(run
        .observe("audit")
        .unwrap()
        .events
        .iter()
        .any(|e| e.name == "ok" && e.signal == Signal::Fault(Fault::Fuel)));
}

#[test]
fn timers_require_their_writers_and_explain_rearm_expiry_and_cancellation() {
    for (time, expected) in [
        (1, TimerChange::Expired),
        (4, TimerChange::Armed),
        (END, TimerChange::Cancelled),
    ] {
        let mut d = model(3);
        d.timers.get_mut("background").unwrap().write = Some("arm".into());
        d.rules.insert(
            "arm".into(),
            Rule {
                on: vec!["background".into()],
                when: None,
                value: E::int(time),
                fuel: 100,
            },
        );
        let (doc, rev, p) = build(&d).unwrap();
        assert_eq!(
            Inspector::authorize(&doc, &rev, ["arm"], BUDGET)
                .err()
                .unwrap()
                .code,
            Code::Denied
        );
        let probe = Inspector::authorize(&doc, &rev, ["background", "arm"], BUDGET).unwrap();
        let mut x = p.start(&Fields::new()).unwrap();
        x.feed(2, &[]).unwrap();
        let t = probe.replay(&x).unwrap().unwrap();
        assert!(t
            .facts()
            .iter()
            .any(|f| matches!(&f.kind,F::Wake(k) if k.timer&&k.seq==1)));
        assert!(t
            .facts()
            .iter()
            .any(|f| matches!(&f.kind,F::Timer{change,..} if *change==expected)));
        if time == 1 {
            assert_eq!(t.outcome("arm"), Some(&O::Fault(Fault::Schedule)));
        }
    }
}

#[test]
fn coverage_requires_the_exact_declared_producer_and_receiver() {
    let d = model(3);
    let (doc, rev, _) = build(&d).unwrap();
    let checks = Fields::from([
        ("cost".into(), "debit".into()),
        ("ok".into(), "gate".into()),
    ]);
    assert_eq!(
        check_coverage(&doc, &rev, "audit", &checks)
            .unwrap()
            .verdict,
        Verdict::Yes
    );
    let missing = check_coverage(&doc, &rev, "screen", &checks).unwrap();
    assert_eq!(missing.verdict, Verdict::No);
    assert_eq!(missing.issues.len(), 2);
    assert!(missing.issues.iter().all(|i| i.code == "check_missing"));
    let bad = Fields::from([("ok".into(), "ratio".into())]);
    let wrong = check_coverage(&doc, &rev, "audit", &bad).unwrap();
    assert_eq!(wrong.issues[0].code, "check_miswired");
    assert_eq!(
        wrong.issues[0].path,
        ["views", "audit", "events", "2", "from"]
    );
    assert_eq!(
        check_coverage(&doc, &rev, "audit", &Fields::new())
            .unwrap_err()
            .code,
        Code::Invalid
    );
    doc.commit(&rev, &d).unwrap();
    assert_eq!(
        check_coverage(&doc, &rev, "audit", &checks)
            .unwrap_err()
            .code,
        Code::Conflict
    );
}

fn reject(d: Definition, events: &[rynt::Event]) {
    let (_, _, p) = build(&d).unwrap();
    let mut run = p.start(&Fields::new()).unwrap();
    let before = run.snapshot().unwrap();
    let mut sent = vec![];
    assert!(!action::attempt(&mut run, 0, 1, events, &mut sent).unwrap());
    assert!(sent.is_empty());
    assert_eq!(run.snapshot().unwrap(), before);
}

#[test]
fn partial_actions_never_publish_or_dispatch() {
    reject(model(3), &command(0, 1, 1)); // false
    reject(model(3), &command(0, 1, 0)); // arithmetic
    reject(model(2), &command(0, 1, 2)); // bounded fold succeeded but work remains
    let mut missing = command(0, 1, 2);
    missing[0].source = "extra".into();
    reject(model(3), &missing);
    let mut mismatch = command(0, 1, 2);
    mismatch[2].value = Value::I64(42);
    reject(model(3), &mismatch);
    let mut d = model(3);
    d.rules.get_mut("receipt").unwrap().fuel = 1;
    reject(d, &command(0, 1, 2));
    // A true completion receipt alone cannot vouch for an independent writer.
    let mut d = model(3);
    d.rules.get_mut("new_left").unwrap().fuel = 1;
    let (_, _, p) = build(&d).unwrap();
    let mut partial = p.start(&Fields::new()).unwrap();
    partial.feed(3, &command(0, 1, 2)).unwrap();
    while let Step::Advanced(_) = partial.step().unwrap() {}
    let audit = partial.observe("audit").unwrap();
    assert!(audit.events.iter().any(|e| e.name == "result"
        && matches!(
        &e.signal, Signal::Value(Value::Record(v)) if v["done"] == Value::Bool(true))));
    assert!(audit
        .events
        .iter()
        .any(|e| e.name == "left" && e.signal == Signal::Fault(Fault::Fuel)));
    reject(d, &command(0, 1, 2));
    let mut extra = command(0, 1, 2).to_vec();
    extra.push(event("attempt", 1, 2, 2));
    reject(model(3), &extra);
    let mut d = model(3);
    d.views
        .get_mut("audit")
        .unwrap()
        .events
        .retain(|e| e.name != "cost");
    reject(d, &command(0, 1, 2));
}

#[test]
fn previous_success_is_not_fresh_evidence_for_another_action() {
    let mut d = model(3);
    d.rules.get_mut("forward").unwrap().when = Some(E::call("eq", [E::old("credit"), E::int(2)]));
    let (_, _, p) = build(&d).unwrap();
    let mut live = p.start(&Fields::new()).unwrap();
    let mut sent = vec![];
    assert!(action::attempt(&mut live, 0, 1, &command(0, 1, 2), &mut sent).unwrap());
    assert_eq!(live.observe("effects").unwrap().events[0].at, 0);
    let saved = live.snapshot().unwrap();
    assert!(!action::attempt(&mut live, 3, 2, &command(3, 2, 2), &mut sent).unwrap());
    assert_eq!(live.snapshot().unwrap(), saved);
    assert_eq!(sent, [1]);
}
