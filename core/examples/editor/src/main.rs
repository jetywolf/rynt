//! Independent host: one tiny source expression, no packet encoder or interpreter.
use rynt::dev::{
    Cell, Definition, Document, Expr, Policy, Port, Revision, Rule, Verdict, View, Writable,
};
use rynt::{
    Code, Diagnostic, Event, Fields, Input, Instance, Limits, Program, Result, Shape, Step, Value,
};

const LIMITS: Limits = Limits {
    bytes: 1 << 20,
    events: 128,
    fuel: 100_000,
};

// This mapping belongs to the language host. Positions are one-based.
struct Location {
    seed: usize,
    input: usize,
}
impl Location {
    fn show(&self, issue: &Diagnostic) {
        let column = if issue.path.starts_with(&["cells".into(), "sum".into()]) {
            self.seed
        } else {
            self.input
        };
        println!(
            "source 1:{column}  {}  {}",
            issue.path.join("."),
            issue.code
        );
    }
}

fn compile(d: &mut Definition, source: &str) -> Location {
    // Grammar of this demonstration: sum = accumulate(<integer>, <source>)
    let prefix = "sum = accumulate(";
    let (init, input) = source
        .strip_prefix(prefix)
        .and_then(|s| s.strip_suffix(')'))
        .and_then(|s| s.split_once(", "))
        .expect("expected an accumulator");
    let seed = init.parse::<i64>().expect("expected an integer");
    d.cells.insert(
        "sum".into(),
        Cell {
            initial: Expr::int(seed),
            write: Some("accumulate".into()),
        },
    );
    d.rules.insert(
        "accumulate".into(),
        Rule {
            on: vec![input.into()],
            fuel: 10_000,
            when: None,
            value: Expr::fold(
                Expr::events([input]),
                Expr::old("sum"),
                Expr::call("add", [Expr::acc(), Expr::item().field("value")]),
            ),
        },
    );
    Location {
        seed: prefix.len() + 1,
        input: prefix.len() + init.len() + 3,
    }
}

fn baseline() -> Definition {
    let mut d = Definition::default();
    for name in ["sample", "restricted"] {
        d.inputs.insert(
            name.into(),
            Input {
                r#type: Shape::I64,
                phase: 0,
                priority: 0,
            },
        );
    }
    compile(&mut d, "sum = accumulate(0, sample)");
    d.views.insert(
        "meter".into(),
        View {
            state: Fields::from([("total".into(), "sum".into())]),
            events: vec![],
        },
    );
    // The protected receiver has a persistent field and a time-stamped event.
    d.cells.insert(
        "marker".into(),
        Cell {
            initial: Expr::int(42),
            write: None,
        },
    );
    d.rules.insert(
        "pulse".into(),
        Rule {
            on: vec!["sample".into()],
            when: None,
            value: Expr::old("marker"),
            fuel: 500,
        },
    );
    d.views.insert(
        "audit".into(),
        View {
            state: Fields::from([("code".into(), "marker".into())]),
            events: vec![Port {
                name: "seen".into(),
                from: "pulse".into(),
            }],
        },
    );
    d
}

fn approve(doc: &Document, base: &Revision, d: &Definition) -> Result<Revision> {
    let c = doc.commit(base, d)?;
    assert_eq!(c.verdict, Verdict::Yes, "{:?}", c.issues);
    Ok(c.revision.expect("approved head"))
}

fn drive(mut run: Instance) -> Result<i64> {
    run.feed(
        1,
        &[Event {
            at: 0,
            seq: 1,
            source: "sample".into(),
            value: Value::I64(5),
        }],
    )?;
    assert_eq!(run.step()?, Step::Advanced(0));
    assert_eq!(run.observe("audit")?.state["code"], Value::I64(42));
    let Value::I64(total) = run.observe("meter")?.state["total"] else {
        panic!("expected integer")
    };
    Ok(total)
}

fn main() -> std::result::Result<(), Box<dyn std::error::Error>> {
    let policy = Policy {
        writable: Writable::Only(
            ["sum", "accumulate", "marker", "pulse"]
                .map(String::from)
                .into(),
        ),
        protect: ["audit".to_owned()].into(),
    };
    // Supplying a directory opts in to persistence. A second process reads
    // the same directory without modifying it.
    let output = std::env::args_os().nth(1).map(std::path::PathBuf::from);
    if let Some(dir) = output.as_ref().filter(|p| p.exists()) {
        let archive = std::fs::read(dir.join("editor.rynt"))?;
        let doc = Document::open(&policy, LIMITS, Some(&archive))?;
        let packet = doc.build(&doc.read()?.revision)?;
        assert_eq!(packet, std::fs::read(dir.join("program.rynt"))?);
        let result = drive(Program::load(&packet, LIMITS)?.start(&Fields::new())?)?;
        assert_eq!(result, 105);
        println!("disk reopen: identical program, total={result}");
        return Ok(());
    }
    let doc = Document::open(&policy, LIMITS, None)?;
    let first = approve(&doc, &doc.read()?.revision, &baseline())?;
    let old = Program::load(&doc.build(&first)?, LIMITS)?.start(&Fields::new())?;

    let mut draft = doc.read()?.definition;
    compile(&mut draft, "sum = accumulate(100, sample)");
    let report = doc.check(&first, &draft)?;
    assert_eq!(report.verdict, Verdict::Yes);
    let preview = Document::open(&policy, LIMITS, Some(&doc.save(&first)?))?;
    let r = approve(&preview, &preview.read()?.revision, &draft)?;
    let packet = preview.build(&r)?;
    assert_eq!(
        drive(Program::load(&packet, LIMITS)?.start(&Fields::new())?)?,
        105
    );
    assert_eq!(doc.read()?.revision, first);

    let second = approve(&doc, &first, &draft)?;
    assert_eq!(doc.build(&second)?, packet);
    let new = Program::load(&packet, LIMITS)?.start(&Fields::new())?;
    let totals = (drive(old)?, drive(new)?);
    assert_eq!(totals, (5, 105));
    println!(
        "independent edit: {:?}, old={}, new={}",
        report.verdict, totals.0, totals.1
    );

    let mut forbidden = draft.clone();
    let site = compile(&mut forbidden, "sum = accumulate(100, restricted)");
    let rejection = doc.commit(&second, &forbidden)?;
    assert_eq!(rejection.verdict, Verdict::No);
    assert_eq!(rejection.issues[0].code, "edge_denied");
    site.show(&rejection.issues[0]);

    // Both objects below are writable. The behavior obligations still apply.
    let mut broken = draft.clone();
    broken.cells.get_mut("marker").unwrap().initial = Expr::int(43);
    let violation = doc.commit(&second, &broken)?;
    assert_eq!(violation.verdict, Verdict::No);
    let mut uncertain = draft.clone();
    uncertain.rules.get_mut("pulse").unwrap().value =
        Expr::call("add", [Expr::old("marker"), Expr::int(0)]);
    let unproved = doc.commit(&second, &uncertain)?;
    assert_eq!(unproved.verdict, Verdict::Unknown);
    assert_eq!(doc.commit(&first, &draft).unwrap_err().code, Code::Conflict);
    assert_eq!(doc.read()?.revision, second);
    println!(
        "protection: {:?} / {:?}, stale=Conflict",
        violation.verdict, unproved.verdict
    );

    let archive = doc.save(&second)?;
    if let Some(dir) = output {
        std::fs::create_dir(&dir)?;
        std::fs::write(dir.join("editor.rynt"), &archive)?;
        std::fs::write(dir.join("program.rynt"), &packet)?;
    }
    drop(doc);
    let reopened = Document::open(&policy, LIMITS, Some(&archive))?;
    let head = reopened.read()?;
    assert_ne!(head.revision, second);
    assert_eq!(head.definition, draft);
    assert_eq!(reopened.build(&head.revision)?, packet);
    assert_eq!(
        reopened.commit(&head.revision, &broken)?.verdict,
        Verdict::No
    );
    println!("reopened: same program, fresh revision, policy retained");
    Ok(())
}
