//! A host compiler using only the published development API.
use super::*;
use rynt::dev::{Cell, Definition, Document, Expr as E, Policy, Port, Rule, Timer, Verdict, View};
use rynt::{Input, Shape};

fn input(d: &mut Definition, id: &str) {
    d.inputs.insert(
        id.into(),
        Input {
            r#type: Shape::I64,
            phase: 0,
            priority: 0,
        },
    );
}
fn timer(d: &mut Definition, id: &str, first: Option<i64>, write: Option<&str>) {
    d.timers.insert(
        id.into(),
        Timer {
            first,
            phase: 0,
            priority: 0,
            write: write.map(String::from),
        },
    );
}
fn rule(d: &mut Definition, id: &str, on: &[&str], when: Option<E>, value: E) {
    d.rules.insert(
        id.into(),
        Rule {
            on: on.iter().copied().map(String::from).collect(),
            when,
            value,
            fuel: 10000,
        },
    );
}
fn cell(d: &mut Definition, id: &str, initial: E, write: Option<&str>) {
    d.cells.insert(
        id.into(),
        Cell {
            initial,
            write: write.map(String::from),
        },
    );
}
fn view(d: &mut Definition, id: &str, fields: &[&str], events: &[&str]) {
    d.views.insert(
        id.into(),
        View {
            state: fields
                .iter()
                .map(|&id| (id.to_owned(), id.to_owned()))
                .collect(),
            events: events
                .iter()
                .map(|&id| Port {
                    name: id.into(),
                    from: id.into(),
                })
                .collect(),
        },
    );
}
fn sum(source: &str, name: &str) -> E {
    E::fold(
        E::events([source]),
        E::old(name),
        E::call("add", [E::acc(), E::item().field("value")]),
    )
}
fn ledger(d: &mut Definition, source: &str) {
    input(d, source);
    cell(d, "total", E::int(0), Some("add"));
    rule(d, "add", &[source], None, sum(source, "total"));
}
fn old() -> Definition {
    let mut d = Definition::default();
    ledger(&mut d, "adjust");
    input(&mut d, "mark");
    timer(&mut d, "expiry", Some(5000), None);
    cell(&mut d, "held", E::boolean(true), Some("expire"));
    rule(&mut d, "expire", &["expiry"], None, E::boolean(false));
    // A fresh, dated signal is essential. observe() retains the last nonempty delivery.
    rule(
        &mut d,
        "marked",
        &["mark"],
        None,
        E::record(Fields::from([
            (
                "unit".into(),
                E::literal(Shape::Text, Value::Text("ms".into())),
            ),
            (
                "origin".into(),
                E::literal(Shape::Text, Value::Text("old".into())),
            ),
            ("left".into(), E::call("sub", [E::int(5000), E::now()])),
        ])),
    );
    view(&mut d, "handoff", &["held", "total"], &["marked"]);
    d
}
fn new() -> Definition {
    let mut d = Definition::default();
    ledger(&mut d, "delta");
    input(&mut d, "resume");
    d.params = Fields::from([("flag".into(), Shape::Bool), ("left".into(), Shape::I64)]);
    cell(&mut d, "held", E::param("flag"), Some("expire"));
    cell(&mut d, "added", E::int(3), None);
    timer(&mut d, "expiry", None, Some("arm"));
    rule(
        &mut d,
        "arm",
        &["resume"],
        Some(E::call("lt", [E::int(0), E::param("left")])),
        E::param("left"),
    );
    // Initial expiry is handled on resume itself. No same-instant reservation.
    rule(
        &mut d,
        "expire",
        &["resume", "expiry"],
        Some(E::call("eq", [E::now(), E::param("left")])),
        E::boolean(false),
    );
    view(
        &mut d,
        "current",
        &["held", "added", "total"],
        &["arm", "expire"],
    );
    d
}

fn cases() -> Definition {
    let mut d = Definition::default();
    ledger(&mut d, "sample");
    input(&mut d, "hidden");
    timer(&mut d, "alarm", Some(5), Some("illegal"));
    rule(&mut d, "illegal", &["alarm"], None, E::now());
    let digit = E::call(
        "add",
        [
            E::call("mul", [E::acc(), E::int(10)]),
            E::item().field("value"),
        ],
    );
    rule(
        &mut d,
        "digits",
        &["sample"],
        None,
        E::fold(E::events(["sample"]), E::int(0), digit),
    );
    rule(&mut d, "starved", &["sample"], None, E::int(5));
    d.rules.get_mut("starved").unwrap().fuel = 1;
    view(
        &mut d,
        "meter",
        &["total"],
        &["add", "digits", "illegal", "starved"],
    );
    d
}

pub fn export(dir: &Path) {
    fs::create_dir_all(dir).unwrap();
    for (name, source) in [("old", old()), ("new", new()), ("cases", cases())] {
        let policy = Policy::unrestricted();
        let doc = Document::open(&policy, LIMITS, None).unwrap();
        let base = doc.read().unwrap().revision;
        assert_eq!(doc.check(&base, &source).unwrap().verdict, Verdict::Yes);
        let rev = doc.commit(&base, &source).unwrap().revision.unwrap();
        let packet = doc.build(&rev).unwrap();
        fs::write(dir.join(format!("{name}.rynt")), &packet).unwrap();
        if name == "new" {
            let archive = doc.save(&rev).unwrap();
            let reopened = Document::open(&policy, LIMITS, Some(&archive)).unwrap();
            assert_eq!(
                reopened.build(&reopened.read().unwrap().revision).unwrap(),
                packet
            );
            fs::write(dir.join("new.document"), archive).unwrap();
        }
        if name == "cases" {
            let p = Program::load(&packet, LIMITS).unwrap();
            let mut live = p.start(&Fields::new()).unwrap();
            live.feed(6, &[event("sample", 5, 2, 3), event("sample", 5, 1, 2)])
                .unwrap();
            fs::write(dir.join("batch.snapshot"), live.snapshot().unwrap()).unwrap();
            live.step().unwrap();
            let mut edit = source.clone();
            edit.cells.get_mut("total").unwrap().initial = E::int(100);
            let next = doc.commit(&rev, &edit).unwrap().revision.unwrap();
            assert_eq!(doc.commit(&rev, &source).unwrap_err().code, Code::Conflict);
            let changed = Program::load(&doc.build(&next).unwrap(), LIMITS).unwrap();
            assert_eq!(
                changed.restore(&live.snapshot().unwrap()).unwrap_err().code,
                Code::Conflict
            );
            assert_eq!(live.observe("meter").unwrap().state["total"], Value::I64(5));
            assert_eq!(
                changed
                    .start(&Fields::new())
                    .unwrap()
                    .observe("meter")
                    .unwrap()
                    .state["total"],
                Value::I64(100)
            );
        }
    }
    fs::write(
        dir.join("journal.tsv"),
        b"mark\t2000\t1\t0\nadjust\t3200\t1\t7\n",
    )
    .unwrap();
    let source = load(dir, "old");
    let target = load(dir, "new");
    let journal = journal(dir);
    let before = checkpoint(&source, 4001, &journal);
    let due = checkpoint(&source, 5001, &[event("mark", 5000, 1, 0)]);
    fs::write(dir.join("mark.snapshot"), &before).unwrap();
    fs::write(dir.join("due.snapshot"), &due).unwrap();
    let mut moved = resume(&source, &target, &before, &Transition::normal(&journal)).unwrap();
    fs::write(dir.join("moved.snapshot"), moved.snapshot().unwrap()).unwrap();
    finish(&mut moved);
    fs::write(dir.join("expired.snapshot"), moved.snapshot().unwrap()).unwrap();
}
