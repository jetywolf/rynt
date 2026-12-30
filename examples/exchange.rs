//! Read files written by the C or TypeScript editor in another process.
use rynt::dev::{
    diagnostics::{replay, TraceLimits},
    Document,
};
use rynt::{list, record, Fault, Limits, Program, Signal, Step, Value};

fn main() -> std::result::Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::args_os()
        .nth(1)
        .ok_or("supply an exchange directory")?;
    let read = |name: &str| std::fs::read(std::path::Path::new(&dir).join(name));
    let limits = Limits {
        bytes: 1_048_576,
        events: 1024,
        fuel: 100_000,
    };
    let policy = record!["writable"=>"*","protect"=>list!["meter"]];
    let archive = read("archive")?;
    let doc = Document::open(&policy, limits, Some(&archive))?;
    let head = doc.read()?;
    assert_eq!(doc.save(&head.revision)?, archive);
    let packet = doc.build(&head.revision)?;
    assert_eq!(packet, read("packet")?);
    let mut run = Program::load(&packet, limits)?.restore(&read("pending")?)?;
    let scope = ["forward", "sample", "ratio"];
    let trace = |n| {
        replay(
            &doc,
            &head.revision,
            &run,
            &scope,
            TraceLimits {
                bytes: 4096,
                facts: n,
            },
        )
    };
    assert!(trace(1)?.unwrap().truncated);
    let facts = trace(128)?.unwrap().facts;
    assert!(facts
        .iter()
        .any(|f| f.detail.field("kind").and_then(Value::as_text) == Some("zero_divisor")));
    assert_eq!(run.snapshot()?, read("pending")?);
    assert_eq!(run.step()?, Step::Advanced(9_007_199_254_740_993));
    assert_eq!(
        run.observe("meter")?.events[0].signal,
        Signal::Fault(Fault::Arithmetic)
    );
    assert_eq!(run.snapshot()?, read("after")?);

    println!("Exchange OK: archive, packet, pending, after");
    Ok(())
}
