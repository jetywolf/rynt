#![cfg(feature = "dev")]
//! A native host checkpoint reopened by both native Rust and the wasm32 host.
use rynt::dev::{Cell, Definition, Document, Expr, Policy, Port, Rule, Verdict, View, Writable};
use rynt::{Code, Event, Fields, Input, Limits, Program, Shape, Step, Value};
const LIMITS: Limits = Limits {
    bytes: 1 << 20,
    events: 1024,
    fuel: 100_000,
};

fn edit() -> i64 {
    let policy = Policy {
        writable: Writable::Only(
            ["sum", "accumulate", "marker", "pulse"]
                .map(String::from)
                .into(),
        ),
        protect: ["audit".to_owned()].into(),
    };
    let saved = include_bytes!("fixtures/editor.document");
    let doc = Document::open(&policy, LIMITS, Some(saved)).unwrap();
    let mut head = doc.read().unwrap();
    assert_eq!(doc.save(&head.revision).unwrap(), saved);
    let mut old = head.definition.clone();
    old.cells.get_mut("marker").unwrap().initial = Expr::int(99);
    assert_eq!(
        doc.check(&head.revision, &old).unwrap().verdict,
        Verdict::No
    );
    head.definition.cells.get_mut("sum").unwrap().initial = Expr::int(200);
    let c = doc.commit(&head.revision, &head.definition).unwrap();
    assert_eq!(c.verdict, Verdict::Yes);
    assert_eq!(doc.build(&head.revision).unwrap_err().code, Code::Conflict);
    let rev = c.revision.unwrap();
    let packet = doc.build(&rev).unwrap();
    let saved = doc.save(&rev).unwrap();
    let fresh = Document::open(&policy, LIMITS, Some(&saved)).unwrap();
    assert_eq!(
        fresh.build(&fresh.read().unwrap().revision).unwrap(),
        packet
    );
    let mut run = Program::load(&packet, LIMITS)
        .unwrap()
        .start(&Fields::new())
        .unwrap();
    run.feed(
        1,
        &[Event {
            source: "sample".into(),
            at: 0,
            seq: 1,
            value: Value::I64(5),
        }],
    )
    .unwrap();
    assert_eq!(run.step().unwrap(), Step::Advanced(0));
    let Value::I64(n) = run.observe("meter").unwrap().state["total"] else {
        panic!("total")
    };
    n
}

// The prior standalone host used a Python encoder. This host has no such dependency.
fn meter() {
    let doc = Document::open(&Policy::unrestricted(), LIMITS, None).unwrap();
    let mut d = Definition::default();
    d.inputs.insert(
        "sample".into(),
        Input {
            r#type: Shape::I64,
            phase: 0,
            priority: 0,
        },
    );
    d.cells.insert(
        "sum".into(),
        Cell {
            initial: Expr::int(0),
            write: Some("accumulate".into()),
        },
    );
    d.rules.insert(
        "accumulate".into(),
        Rule {
            on: vec!["sample".into()],
            when: None,
            fuel: 10000,
            value: Expr::fold(
                Expr::events(["sample"]),
                Expr::old("sum"),
                Expr::call("add", [Expr::acc(), Expr::item().field("value")]),
            ),
        },
    );
    d.views.insert(
        "meter".into(),
        View {
            state: Fields::from([("total".into(), "sum".into())]),
            events: vec![Port {
                name: "updated".into(),
                from: "accumulate".into(),
            }],
        },
    );
    let c = doc.commit(&doc.read().unwrap().revision, &d).unwrap();
    assert_eq!(
        doc.build(&c.revision.unwrap()).unwrap(),
        include_bytes!("../examples/standalone/meter.rynt")
    );
}

#[test]
fn native_editor_and_original_packet() {
    meter();
    assert_eq!(edit(), 205);
}

#[cfg(target_arch = "wasm32")]
#[no_mangle]
pub extern "C" fn check_editor() -> i32 {
    meter();
    i32::try_from(edit()).unwrap()
}
