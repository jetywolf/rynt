#![cfg(feature = "dev")]

use rynt::dev::{
    Cell, Definition, Document, Expr as E, Policy, Port, Revision, Rule, Timer, Verdict, View,
    Writable,
};
use rynt::{Code, Event, Fields, Input, Limits, Program, Shape, Value};

const LIMITS: Limits = Limits {
    bytes: 1 << 20,
    events: 1024,
    fuel: 100_000,
};
fn policy() -> Policy {
    Policy {
        writable: Writable::All,
        protect: ["audit".into()].into(),
    }
}
fn input() -> Input {
    Input {
        r#type: Shape::I64,
        phase: 0,
        priority: 0,
    }
}
fn cell(n: i64) -> Cell {
    Cell {
        initial: E::int(n),
        write: None,
    }
}
fn rule(value: E) -> Rule {
    Rule {
        on: vec!["tick".into()],
        when: None,
        value,
        fuel: 1000,
    }
}
fn model() -> Definition {
    let mut d = Definition::default();
    d.inputs.insert("tick".into(), input());
    d.cells.insert("free".into(), cell(1));
    d.cells.insert("protected".into(), cell(9));
    d.rules.insert("project".into(), rule(E::old("protected")));
    d.views.insert(
        "audit".into(),
        View {
            state: Fields::from([("value".into(), "protected".into())]),
            events: vec![Port {
                name: "seen".into(),
                from: "project".into(),
            }],
        },
    );
    d
}
fn init(p: &Policy, d: &Definition) -> (Document, Revision) {
    let doc = Document::open(p, LIMITS, None).unwrap();
    let first = doc.commit(&doc.read().unwrap().revision, d).unwrap();
    assert_eq!(first.verdict, Verdict::Yes, "{:?}", first.issues);
    (doc, first.revision.unwrap())
}
fn blocked(doc: &Document, r: &Revision, d: &Definition, verdict: Verdict, code: &str) {
    let before = doc.read().unwrap();
    let archive = doc.save(r).unwrap();
    let report = doc.check(r, d).unwrap();
    assert_eq!(report.verdict, verdict, "{:?}", report.issues);
    assert_eq!(report.issues[0].code, code);
    let result = doc.commit(r, d).unwrap();
    assert_eq!(result.verdict, verdict);
    assert_eq!(result.issues, report.issues);
    assert!(result.revision.is_none());
    assert_eq!(doc.read().unwrap(), before);
    assert_eq!(doc.save(r).unwrap(), archive);
}

#[test]
fn bootstrap_dry_run_and_three_outcomes() {
    let doc = Document::open(&policy(), LIMITS, None).unwrap();
    let empty = doc.read().unwrap();
    assert_eq!(empty.definition, Definition::default());
    assert_eq!(doc.build(&empty.revision).unwrap_err().code, Code::Denied);
    blocked(
        &doc,
        &empty.revision,
        &empty.definition,
        Verdict::No,
        "protected_view_missing",
    );
    let r = doc
        .commit(&empty.revision, &model())
        .unwrap()
        .revision
        .unwrap();
    let mut draft = doc.read().unwrap().definition;
    draft.cells.insert("free".into(), cell(3));
    assert_eq!(doc.check(&r, &draft).unwrap().verdict, Verdict::Yes);
    assert_eq!(doc.read().unwrap().definition, model());
    // Re-evaluate modified data even after a successful check.
    draft.cells.insert("protected".into(), cell(8));
    blocked(&doc, &r, &draft, Verdict::No, "protected_initial");
    draft.cells.insert("protected".into(), cell(9));
    draft.rules.get_mut("project").unwrap().value =
        E::call("add", [E::old("protected"), E::int(0)]);
    blocked(&doc, &r, &draft, Verdict::Unknown, "protected_path");
    draft.rules = model().rules;
    let v2 = doc.commit(&r, &draft).unwrap().revision.unwrap();
    assert_ne!(r, v2);
    assert_eq!(doc.read().unwrap().definition, draft);
}

#[test]
fn grants_cover_add_delete_rebind_and_new_payload_read() {
    let mut d = model();
    let p = Policy {
        writable: Writable::Only(["project".into(), "free".into()].into()),
        protect: Default::default(),
    };
    let (doc, r) = init(&p, &d);
    d.cells.insert("protected".into(), cell(1));
    blocked(&doc, &r, &d, Verdict::No, "not_writable");
    let mut d = model();
    d.inputs.insert("extra".into(), input());
    blocked(&doc, &r, &d, Verdict::No, "not_writable");
    let mut d = model();
    d.views.remove("audit");
    blocked(&doc, &r, &d, Verdict::No, "not_writable");
    let mut d = model();
    d.rules.get_mut("project").unwrap().value = E::select(
        E::boolean(true),
        E::old("protected"),
        E::call("at", [E::events(["tick"]), E::int(0)]).field("value"),
    );
    blocked(&doc, &r, &d, Verdict::No, "edge_denied");
    assert_eq!(
        doc.check(&r, &d).unwrap().issues[0].path,
        ["rules", "project", "value", "3", "1", "1"]
    );
    d.rules.get_mut("project").unwrap().value = E::old("free");
    assert_eq!(doc.commit(&r, &d).unwrap().verdict, Verdict::Yes);
}

#[test]
fn covers_guards_hidden_arms_delayed_writes_and_subscription() {
    let mut d = model();
    d.rules.insert("feedNext".into(), rule(E::old("free")));
    d.cells.get_mut("protected").unwrap().write = Some("feedNext".into());
    let (doc, r) = init(&policy(), &d);
    d.cells.insert("free".into(), cell(2));
    blocked(&doc, &r, &d, Verdict::Unknown, "protected_path");
    for guard in [true, false] {
        let mut d = model();
        let rule = d.rules.get_mut("project").unwrap();
        if guard {
            rule.when = Some(E::call("eq", [E::old("free"), E::int(1)]));
        } else {
            rule.value = E::select(E::boolean(false), E::old("free"), E::int(3));
        }
        let (doc, r) = init(&policy(), &d);
        d.cells.insert("free".into(), cell(2));
        blocked(&doc, &r, &d, Verdict::Unknown, "protected_path");
    }
    let mut d = model();
    let (doc, r) = init(&policy(), &d);
    d.inputs.get_mut("tick").unwrap().priority = 1;
    blocked(&doc, &r, &d, Verdict::Unknown, "protected_path");
    d.inputs.get_mut("tick").unwrap().r#type = Shape::Bool;
    blocked(&doc, &r, &d, Verdict::No, "input_rejected");
}

#[test]
fn timer_writer_constraint_and_failure_dependencies() {
    let mut d = model();
    d.timers.insert(
        "wake".into(),
        Timer {
            first: Some(5),
            phase: 1,
            priority: 0,
            write: Some("project".into()),
        },
    );
    let (doc, r) = init(&policy(), &d);
    // Removing the last deadline constraint can turn a visible fault into a value.
    d.timers.get_mut("wake").unwrap().write = None;
    blocked(&doc, &r, &d, Verdict::Unknown, "protected_path");
    let mut d = model();
    d.rules.get_mut("project").unwrap().fuel = 1;
    blocked(&doc, &r, &d, Verdict::Unknown, "protected_path");
}

#[test]
fn global_admission_is_part_of_the_proof() {
    let mut d = model();
    d.inputs.insert("unused".into(), input());
    d.cells.get_mut("free").unwrap().initial = E::literal(Shape::Text, Value::Text(String::new()));
    let (doc, r) = init(&policy(), &d);
    let old = doc.build(&r).unwrap();
    let mut changed = d.clone();
    changed.cells.get_mut("free").unwrap().initial =
        E::literal(Shape::Text, Value::Text("x".into()));
    blocked(&doc, &r, &changed, Verdict::Unknown, "cell_size");
    // Exhibit an actual history that fits only the old program under a tighter limit.
    let (unprotected, v) = init(&Policy::unrestricted(), &changed);
    let new = unprotected.build(&v).unwrap();
    let event = [Event {
        at: 0,
        source: "tick".into(),
        seq: 1,
        value: Value::I64(1),
    }];
    let run = |packet: &[u8], limits| {
        Program::load(packet, limits)
            .unwrap()
            .start(&Fields::new())
            .unwrap()
    };
    let mut first = run(&old, LIMITS);
    first.feed(1, &event).unwrap();
    let tight = Limits {
        bytes: first.snapshot().unwrap().len() as i64,
        ..LIMITS
    };
    run(&old, tight).feed(1, &event).unwrap();
    assert_eq!(
        run(&new, tight).feed(1, &event).unwrap_err().code,
        Code::Limit
    );
    d.inputs.remove("unused");
    blocked(&doc, &r, &d, Verdict::No, "input_rejected");
}

#[test]
fn disconnected_changes_can_still_affect_global_resources() {
    let d = model();
    let (doc, r) = init(&policy(), &d);
    let mut changed = d.clone();
    changed.rules.insert("extra".into(), rule(E::int(2)));
    blocked(&doc, &r, &changed, Verdict::Unknown, "packet_growth");
    let mut changed = d.clone();
    changed.timers.insert(
        "tickLater".into(),
        Timer {
            first: Some(3),
            phase: 0,
            priority: 1,
            write: None,
        },
    );
    blocked(&doc, &r, &changed, Verdict::Unknown, "shared_schedule");
    let mut d = d;
    d.rules.insert(
        "private".into(),
        rule(E::call("div", [E::int(1), E::old("free")])),
    );
    d.views.insert(
        "other".into(),
        View {
            state: Fields::new(),
            events: vec![Port {
                name: "private".into(),
                from: "private".into(),
            }],
        },
    );
    let (doc, r) = init(&policy(), &d);
    d.cells.insert("free".into(), cell(0));
    blocked(&doc, &r, &d, Verdict::Unknown, "delivery_size");
}

#[test]
fn shape_diagnostics_keep_expression_positions_and_never_approve_cycles() {
    let mut d = model();
    let (doc, r) = init(&policy(), &d);
    let value = &mut d.rules.get_mut("project").unwrap().value;
    *value = E::select(
        E::boolean(true),
        E::int(1),
        E::call("add", [E::old("bad"), E::int(1)]),
    );
    blocked(&doc, &r, &d, Verdict::No, "unknown_cell");
    assert_eq!(
        doc.check(&r, &d).unwrap().issues[0].path,
        ["rules", "project", "value", "3", "1"]
    );
    d.rules.get_mut("project").unwrap().when = Some(E::out("project"));
    blocked(&doc, &r, &d, Verdict::No, "instant_cycle");
    let mut d = model();
    d.rules.get_mut("project").unwrap().fuel = LIMITS.fuel + 1;
    assert_eq!(doc.commit(&r, &d).unwrap_err().code, Code::Limit);
    assert_eq!(doc.read().unwrap().revision, r);
}

#[test]
fn opaque_revision_scope_prevents_aba_even_after_reopen() {
    let (doc, r) = init(&policy(), &model());
    let mut d = model();
    d.cells.insert("free".into(), cell(2));
    let r2 = doc.commit(&r, &d).unwrap().revision.unwrap();
    let r3 = doc.commit(&r2, &model()).unwrap().revision.unwrap();
    let r4 = doc.commit(&r3, &model()).unwrap().revision.unwrap();
    let restored = Document::open(&policy(), LIMITS, Some(&doc.save(&r4).unwrap())).unwrap();
    assert_eq!(restored.read().unwrap().definition, model());
    for token in [&r, &r2, &r3, &restored.read().unwrap().revision] {
        assert_eq!(doc.check(token, &d).unwrap_err().code, Code::Conflict);
        assert_eq!(doc.commit(token, &d).unwrap_err().code, Code::Conflict);
        assert_eq!(doc.build(token).unwrap_err().code, Code::Conflict);
        assert_eq!(doc.save(token).unwrap_err().code, Code::Conflict);
    }
    assert_eq!(restored.build(&r4).unwrap_err().code, Code::Conflict);
    assert_eq!(doc.read().unwrap().revision, r4);
}

#[test]
fn exactly_one_concurrent_publisher() {
    use std::sync::Barrier;
    let (doc, r) = init(&policy(), &model());
    let barrier = Barrier::new(8);
    let outcomes = std::thread::scope(|s| {
        let threads: Vec<_> = (2..=9)
            .map(|n| {
                let (barrier, doc, r) = (&barrier, &doc, &r);
                s.spawn(move || {
                    let mut d = model();
                    d.cells.insert("free".into(), cell(n));
                    barrier.wait();
                    (d.clone(), doc.commit(r, &d))
                })
            })
            .collect();
        threads
            .into_iter()
            .map(|t| t.join().unwrap())
            .collect::<Vec<_>>()
    });
    let head = doc.read().unwrap();
    let mut successes = 0;
    for (d, result) in outcomes {
        match result {
            Ok(c) => {
                successes += 1;
                assert_eq!(c.revision.as_ref(), Some(&head.revision));
                assert_eq!(d, head.definition);
            }
            Err(e) => assert_eq!(e.code, Code::Conflict),
        }
    }
    assert_eq!(successes, 1);
}

#[test]
fn archive_validates_policy_versions_integrity_and_empty_state() {
    let mut p = policy();
    p.writable = Writable::Only(["free".to_owned()].into());
    let doc = Document::open(&p, LIMITS, None).unwrap();
    let empty = doc.read().unwrap().revision;
    let saved = doc.save(&empty).unwrap();
    let fresh = Document::open(&p, LIMITS, Some(&saved)).unwrap();
    assert_eq!(
        fresh
            .build(&fresh.read().unwrap().revision)
            .unwrap_err()
            .code,
        Code::Denied
    );
    let first = doc.commit(&empty, &model()).unwrap().revision.unwrap();
    let mut changed = model();
    changed.cells.insert("free".into(), cell(7));
    let second = doc.commit(&first, &changed).unwrap().revision.unwrap();
    let archive = doc.save(&second).unwrap();
    let copy = Document::open(&p, LIMITS, Some(&archive)).unwrap();
    let head = copy.read().unwrap();
    assert_eq!(head.definition, changed);
    assert_eq!(copy.save(&head.revision).unwrap(), archive);
    assert_eq!(
        doc.build(&second).unwrap(),
        copy.build(&head.revision).unwrap()
    );
    changed.cells.insert("protected".into(), cell(88));
    blocked(&copy, &head.revision, &changed, Verdict::No, "not_writable");
    for policy in [policy(), Policy::unrestricted()] {
        assert_eq!(
            Document::open(&policy, LIMITS, Some(&archive))
                .unwrap_err()
                .code,
            Code::Denied
        );
    }
    assert!(Program::load(&archive, LIMITS).is_err());
    assert!(Document::open(&p, LIMITS, Some(&doc.build(&second).unwrap())).is_err());
    for n in 0..archive.len() {
        assert!(Document::open(&p, LIMITS, Some(&archive[..n])).is_err());
    }
    let mut damaged = archive;
    damaged[32] ^= 1;
    assert_eq!(
        Document::open(&p, LIMITS, Some(&damaged)).unwrap_err().code,
        Code::Invalid
    );
    damaged[5] = 2;
    assert_eq!(
        Document::open(&p, LIMITS, Some(&damaged)).unwrap_err().code,
        Code::Unsupported
    );
}

#[test]
fn typed_shapes_timers_and_source_order_roundtrip() {
    let mut d = model();
    let config = Shape::Record(Fields::from([
        ("gain".into(), Shape::F64),
        ("raw".into(), Shape::Bytes),
    ]));
    d.params.insert("settings".into(), config);
    d.cells.insert(
        "meta".into(),
        Cell {
            initial: E::param("settings"),
            write: None,
        },
    );
    d.timers.insert(
        "wake".into(),
        Timer {
            first: None,
            phase: 1,
            priority: -1,
            write: Some("arm".into()),
        },
    );
    let mut arm = rule(E::call("add", [E::now(), E::int(3)]));
    arm.when = Some(E::boolean(true));
    d.rules.insert("arm".into(), arm);
    let mut composite = rule(E::record(Fields::from([
        ("list".into(), E::list(Shape::Text, [])),
        ("saved".into(), E::old("meta")),
        ("timestamp".into(), E::now()),
        (
            "literal".into(),
            E::literal(
                Shape::List(Box::new(Shape::Text)),
                Value::List(vec![
                    Value::Text("out".into()),
                    Value::Text("notARule".into()),
                ]),
            ),
        ),
    ])));
    composite.on = vec!["wake".into(), "tick".into()];
    d.rules.insert("composite".into(), composite);
    d.views.get_mut("audit").unwrap().events.push(Port {
        name: "check".into(),
        from: "composite".into(),
    });
    let (doc, r) = init(&policy(), &d);
    let copy = Document::open(&policy(), LIMITS, Some(&doc.save(&r).unwrap())).unwrap();
    let head = copy.read().unwrap();
    assert_eq!(head.definition, d);
    let bytes = copy.build(&head.revision).unwrap();
    assert_eq!(bytes, doc.build(&r).unwrap());
    let config = Value::Record(Fields::from([
        ("gain".into(), Value::F64(0.75)),
        ("raw".into(), Value::Bytes(vec![0, 1, 2])),
    ]));
    let mut run = Program::load(&bytes, LIMITS)
        .unwrap()
        .start(&Fields::from([("settings".into(), config)]))
        .unwrap();
    run.feed(
        4,
        &[Event {
            source: "tick".into(),
            seq: 1,
            at: 0,
            value: Value::I64(2),
        }],
    )
    .unwrap();
    assert_eq!(run.step().unwrap(), rynt::Step::Advanced(0));
    assert_eq!(run.step().unwrap(), rynt::Step::Advanced(3));
    assert_eq!(run.observe("audit").unwrap().events[0].name, "check");
}
