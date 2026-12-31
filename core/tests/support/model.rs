//! A small two-batch operation. The first batch may debit credit even if the
//! gate fails. The host requires the gate AND a later completion receipt.
use rynt::dev::{Cell, Definition, Document, Expr as E, Policy, Port, Revision, Rule, Timer, View};
use rynt::{Event, Fields, Input, Limits, Program, Result, Shape, Value};

pub const LIMITS: Limits = Limits {
    bytes: 1 << 20,
    events: 128,
    fuel: 100_000,
};
pub fn event(name: &str, at: i64, id: i64, n: i64) -> Event {
    Event {
        at,
        source: name.into(),
        seq: id,
        value: Value::I64(n),
    }
}
fn first(id: &str) -> E {
    E::call("at", [E::events([id]), E::int(0)]).field("value")
}
fn rule(on: &[&str], value: E) -> Rule {
    Rule {
        on: on.iter().map(|s| s.to_string()).collect(),
        when: None,
        value,
        fuel: 4096,
    }
}
fn port(name: &str, from: &str) -> Port {
    Port {
        name: name.into(),
        from: from.into(),
    }
}

pub fn model(rounds: i64) -> Definition {
    let mut d = Definition::default();
    for id in ["attempt", "extra", "ticket", "finish"] {
        d.inputs.insert(
            id.into(),
            Input {
                r#type: Shape::I64,
                phase: 0,
                priority: 0,
            },
        );
    }
    d.timers.insert(
        "background".into(),
        Timer {
            first: Some(1),
            phase: 0,
            priority: 0,
            write: None,
        },
    );
    d.cells.insert(
        "credit".into(),
        Cell {
            initial: E::int(2),
            write: Some("debit".into()),
        },
    );
    d.cells.insert(
        "allowed".into(),
        Cell {
            initial: E::boolean(false),
            write: Some("gate".into()),
        },
    );
    let on = &["attempt", "extra"];
    d.rules.insert(
        "debit".into(),
        rule(on, E::call("sub", [E::old("credit"), E::int(1)])),
    );
    d.rules
        .insert("identify".into(), rule(&["ticket"], first("ticket")));
    let ratio = E::call("div", [E::int(1), first("attempt")]);
    d.rules.insert(
        "ratio".into(),
        rule(on, E::select(E::boolean(true), ratio, first("extra"))),
    );
    d.rules.insert(
        "gate".into(),
        rule(on, E::call("eq", [E::out("ratio"), E::int(0)])),
    );
    let mut release = rule(on, E::out("debit"));
    release.when = Some(E::out("gate"));
    d.rules.insert("release".into(), release);
    d.rules
        .insert("forward".into(), rule(on, E::out("release")));
    // Alternate sides while 4 -> 2 -> 1 -> 0. Exhausting the host's
    // iteration bound with work left is a successful but incomplete fold.
    let acc = |name: &str| E::acc().field(name);
    for k in ["left", "right"] {
        d.cells.insert(
            k.into(),
            Cell {
                initial: E::int(10),
                write: Some(format!("new_{k}")),
            },
        );
        d.rules.insert(
            format!("new_{k}"),
            rule(&["finish"], E::out("chain").field(k)),
        );
    }
    let seed = E::record(Fields::from([
        ("left".into(), E::old("left")),
        ("right".into(), E::old("right")),
        ("amount".into(), E::int(4)),
        ("toRight".into(), E::boolean(true)),
    ]));
    let subtract = |side: &str| E::call("sub", [acc(side), acc("amount")]);
    let body = E::record(Fields::from([
        (
            "left".into(),
            E::select(acc("toRight"), acc("left"), subtract("left")),
        ),
        (
            "right".into(),
            E::select(acc("toRight"), subtract("right"), acc("right")),
        ),
        ("amount".into(), E::call("div", [acc("amount"), E::int(2)])),
        (
            "toRight".into(),
            E::call("eq", [acc("toRight"), E::boolean(false)]),
        ),
    ]));
    let chain = E::fold(E::list(Shape::I64, (0..rounds).map(E::int)), seed, body);
    let mut chain_rule = rule(&["finish"], chain);
    chain_rule.fuel = 20000;
    d.rules.insert("chain".into(), chain_rule);
    let pending = E::out("chain").field("amount");
    let receipt = E::record(Fields::from([
        ("id".into(), first("finish")),
        ("done".into(), E::call("eq", [pending, E::int(0)])),
    ]));
    d.rules.insert("receipt".into(), rule(&["finish"], receipt));
    d.views.insert(
        "screen".into(),
        View {
            state: Fields::from([
                ("credit".into(), "credit".into()),
                ("allowed".into(), "allowed".into()),
                ("left".into(), "left".into()),
                ("right".into(), "right".into()),
            ]),
            events: vec![],
        },
    );
    d.views.insert(
        "audit".into(),
        View {
            state: Fields::new(),
            events: vec![
                port("id", "identify"),
                port("cost", "debit"),
                port("ok", "gate"),
                port("left", "new_left"),
                port("right", "new_right"),
                port("result", "receipt"),
            ],
        },
    );
    d.views.insert(
        "effects".into(),
        View {
            state: Fields::new(),
            events: vec![port("send", "forward")],
        },
    );
    d
}

pub fn build(definition: &Definition) -> Result<(Document, Revision, Program)> {
    let doc = Document::open(&Policy::unrestricted(), LIMITS, None)?;
    let c = doc.commit(&doc.read()?.revision, definition)?;
    let rev = c.revision.expect("valid demonstration model");
    let program = Program::load(&doc.build(&rev)?, LIMITS)?;
    Ok((doc, rev, program))
}
