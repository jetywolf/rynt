use rynt::{Event, Fields, Instance, Limits, Program, Result, Step, Value, END};

fn sample(at: i64, seq: i64, value: i64) -> Event {
    Event {
        at,
        source: "sample".into(),
        seq,
        value: Value::I64(value),
    }
}

fn total(run: &Instance) -> Result<i64> {
    let view = run.observe("meter")?;
    let Value::I64(value) = view.state["total"] else {
        panic!("expected an i64 meter")
    };
    Ok(value)
}

fn main() -> Result<()> {
    let limits = Limits {
        bytes: 1_048_576,
        events: 1024,
        fuel: 100_000,
    };
    let program = Program::load(include_bytes!("../meter.rynt"), limits)?;
    assert!(program.describe()?.inputs.contains_key("sample"));
    let mut live = program.start(&Fields::new())?;

    // All input before 6 is complete. The two samples share one time.
    live.feed(6, &[sample(5, 2, 3), sample(5, 1, 2)])?;
    let saved = live.snapshot()?;
    assert_eq!(live.step()?, Step::Advanced(5));
    let first = total(&live)?;
    let mut restored = program.restore(&saved)?;
    assert_eq!(restored.step()?, Step::Advanced(5));
    assert_eq!(live.observe("meter")?, restored.observe("meter")?);

    let mut branch = live.fork()?;
    live.feed(END, &[sample(6, 3, 1)])?;
    branch.feed(END, &[sample(6, 3, 2)])?;
    for run in [&mut live, &mut branch] {
        assert_eq!(run.step()?, Step::Advanced(6));
        assert_eq!(run.step()?, Step::End);
    }
    let totals = (first, total(&restored)?, total(&live)?, total(&branch)?);
    println!(
        "first={} restored={} live={} branch={}",
        totals.0, totals.1, totals.2, totals.3
    );
    assert_eq!(totals, (5, 5, 6, 7));
    Ok(())
}
