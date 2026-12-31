#[path = "../../../tests/support/action.rs"]
mod action;
#[path = "../../../tests/support/model.rs"]
mod model;
use model::{build, event, model};
use rynt::dev::diagnostics::{check_coverage, FactKind, Inspector, TraceLimits};
use rynt::dev::Verdict;
use rynt::{Fields, Result, Step, Value};

fn main() -> Result<()> {
    let (doc, rev, program) = build(&model(3))?;
    let checks = Fields::from([
        ("id".into(), "identify".into()),
        ("cost".into(), "debit".into()),
        ("ok".into(), "gate".into()),
        ("left".into(), "new_left".into()),
        ("right".into(), "new_right".into()),
        ("result".into(), "receipt".into()),
    ]);
    assert_eq!(
        check_coverage(&doc, &rev, "audit", &checks)?.verdict,
        Verdict::Yes
    );
    let effects = Fields::from([("send".into(), "forward".into())]);
    assert_eq!(
        check_coverage(&doc, &rev, "effects", &effects)?.verdict,
        Verdict::Yes
    );
    let probe = Inspector::authorize(
        &doc,
        &rev,
        [
            "attempt",
            "extra",
            "credit",
            "allowed",
            "debit",
            "ratio",
            "gate",
            "release",
            "forward",
            "finish",
            "receipt",
            "chain",
            "left",
            "right",
            "new_left",
            "new_right",
        ],
        TraceLimits {
            facts: 128,
            bytes: 8192,
        },
    )?;

    let mut live = program.start(&Fields::new())?;
    let mut observations = vec![];
    for divisor in [1, 0] {
        let mut candidate = live.fork()?;
        candidate.feed(
            1,
            &[event("attempt", 0, 7, divisor), event("extra", 0, 11, 99)],
        )?;
        let saved = candidate.snapshot()?;
        let trace = probe.replay(&candidate)?.unwrap();
        assert!(!trace.truncated);
        assert_eq!(candidate.snapshot()?, saved);
        println!("divisor={divisor}, t={}", trace.at);
        for id in ["debit", "ratio", "gate", "release", "forward", "receipt"] {
            println!("  {id}: {:?}", trace.outcome(id).unwrap());
        }
        for fact in trace.facts() {
            if fact.path[1] == "ratio"
                && matches!(
                    fact.kind,
                    FactKind::Wake(_) | FactKind::Event(_) | FactKind::ZeroDivisor
                )
            {
                println!("  {} {:?}", fact.path.join("."), fact.kind);
            }
        }
        for fact in trace.chain("forward") {
            println!("  <- {} {:?}", fact.path.join("."), fact.kind);
        }
        assert_eq!(candidate.step()?, Step::Advanced(0));
        observations.push(candidate.observe("screen")?);
    }
    assert_eq!(observations[0], observations[1]);
    assert_eq!(observations[0].state["credit"], Value::I64(1));

    let mut sent = vec![];
    let before = live.snapshot()?;
    for (id, divisor) in [(1, 1), (2, 0), (3, 2)] {
        let input = [
            event("ticket", 0, id, id),
            event("attempt", 0, id, divisor),
            event("finish", 2, id, id),
        ];
        let ok = action::attempt(&mut live, 0, id, &input, &mut sent)?;
        if !ok {
            assert_eq!(live.snapshot()?, before);
            assert!(sent.is_empty());
        }
        println!("operation {id}: committed={ok}, sent={sent:?}");
    }
    assert_eq!(sent, [3]);
    let state = live.observe("screen")?.state;
    assert_eq!(
        (&state["left"], &state["right"], &state["credit"]),
        (&Value::I64(8), &Value::I64(5), &Value::I64(1))
    );
    println!("committed state: {state:?}");
    Ok(())
}
