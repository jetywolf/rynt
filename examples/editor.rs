//! Build a small rule, verify its output and inspect the next batch.
use rynt::dev::{
    diagnostics::{check_coverage, replay, TraceLimits},
    Document, Verdict,
};
use rynt::{
    list, record, Code, Event, Fault, Fields, Limits, Program, Result, Signal, Step, Value,
};

fn main() -> Result<()> {
    let limits = Limits {
        bytes: 1_048_576,
        events: 1024,
        fuel: 100_000,
    };
    let policy = record!["writable"=>"*","protect"=>list![]];
    let doc = Document::open(&policy, limits, None)?;
    let base = doc.read()?.revision;
    // Divide by the first sample in the batch. The downstream rule forwards the result.
    let sample = list![
        "field",
        list![
            "at",
            list!["events", list!["sample"]],
            list!["const", "i64", 0]
        ],
        "value"
    ];
    let mut draft = record![
        "params"=>record![], "timers"=>record![], "cells"=>record![],
        "inputs"=>record!["sample"=>record!["type"=>"i64","phase"=>0,"priority"=>0]],
        "rules"=>record![
            "ratio"=>record!["on"=>list!["sample"],"fuel"=>10000,
                "value"=>list!["div",list!["const","i64",100],sample]],
            "forward"=>record!["on"=>list!["sample"],"fuel"=>500,"value"=>list!["out","ratio"]]
        ],
        "views"=>record!["meter"=>record!["state"=>record![],
            "events"=>list![record!["name"=>"done","from"=>"forward"]]]]
    ];
    assert_eq!(doc.check(&base, &draft)?.verdict, Verdict::Yes);
    let rev = doc
        .commit(&base, &draft)?
        .revision
        .expect("approved baseline");
    assert_eq!(doc.build(&base).unwrap_err().code, Code::Conflict);
    assert_eq!(
        check_coverage(&doc, &rev, "meter", &record!["done"=>"forward"])?.verdict,
        Verdict::Yes
    );
    let packet = doc.build(&rev)?;
    let reopened = Document::open(&policy, limits, Some(&doc.save(&rev)?))?;
    assert_eq!(reopened.build(&reopened.read()?.revision)?, packet);
    let mut run = Program::load(&packet, limits)?.start(&Fields::new())?;
    let budget = TraceLimits {
        bytes: 4096,
        facts: 128,
    };
    let scope = ["sample", "ratio", "forward"];
    assert!(replay(&doc, &rev, &run, &scope, budget)?.is_none());
    run.feed(
        6,
        &[Event {
            at: 5,
            source: "sample".into(),
            seq: 1,
            value: Value::I64(0),
        }],
    )?;
    let before = run.snapshot()?;
    assert_eq!(
        replay(&doc, &rev, &run, &["forward"], budget)
            .unwrap_err()
            .code,
        Code::Denied
    );
    let trace = replay(&doc, &rev, &run, &scope, budget)?.expect("authorized batch");
    assert!(!trace.truncated);
    let cause = trace
        .facts
        .iter()
        .find(|f| f.detail.field("kind").and_then(Value::as_text) == Some("zero_divisor"))
        .expect("cause");
    assert!(trace
        .facts
        .iter()
        .any(|f| f.detail.field("via").and_then(Value::as_text) == Some("ratio")));
    assert_eq!(run.snapshot()?, before);
    assert_eq!(run.step()?, Step::Advanced(5));
    assert_eq!(
        run.observe("meter")?.events[0].signal,
        Signal::Fault(Fault::Arithmetic)
    );
    println!(
        "Editor OK: forward -> {}, original snapshot unchanged by replay",
        cause.path.join(".")
    );

    // A cycle is a rejected proposal. The approved head stays available.
    *draft
        .field_mut("rules")
        .unwrap()
        .field_mut("ratio")
        .unwrap()
        .field_mut("value")
        .unwrap() = list!["out", "forward"];
    assert_eq!(doc.commit(&rev, &draft)?.verdict, Verdict::No);
    assert_eq!(doc.build(&rev)?, packet);
    Ok(())
}
