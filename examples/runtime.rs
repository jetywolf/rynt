//! Consume a portable, prebuilt accumulator with the runtime-only SDK.
use rynt::{Code, Event, Fields, Limits, Program, Result, Step, Value, END};

fn sample(at: i64, seq: i64, x: i64) -> Event {
    Event {
        at,
        source: "sample".into(),
        seq,
        value: Value::I64(x),
    }
}

fn main() -> Result<()> {
    let limits = Limits {
        bytes: 1_048_576,
        events: 1024,
        fuel: 100_000,
    };
    let program = Program::load(include_bytes!("meter.rynt"), limits)?;
    assert!(program.describe()?.field("inputs").is_some());
    let mut live = program.start(&Fields::new())?;
    live.feed(6, &[sample(5, 2, 3), sample(5, 1, 2)])?;
    let before = live.snapshot()?;
    let mut replay = program.restore(&before)?;
    drop(program);
    assert_eq!(live.step()?, Step::Advanced(5));
    assert_eq!(replay.step()?, Step::Advanced(5));
    assert_eq!(live.snapshot()?, replay.snapshot()?);
    assert_eq!(live.observe("meter")?.state["total"], Value::I64(5));
    assert_eq!(
        live.feed(7, &[sample(5, 3, 4)]).unwrap_err().code,
        Code::Invalid
    );
    assert_eq!(live.snapshot()?, replay.snapshot()?);
    let mut fork = live.fork()?;
    for (i, x) in [(&mut live, 1), (&mut fork, 2)] {
        i.feed(END, &[sample(6, 3, x)])?;
        assert_eq!(i.step()?, Step::Advanced(6));
        assert_eq!(i.observe("meter")?.state["total"], Value::I64(5 + x));
        assert_eq!(i.step()?, Step::End);
    }
    println!("Runtime OK: restored 5, live 6, fork 7");
    Ok(())
}
