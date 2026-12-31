#![cfg(feature = "dev")]
//! Run the same expression paths and candidate policy on native and wasm32.
#[path = "../examples/diagnostics/src/action.rs"]
mod action;
#[path = "../examples/diagnostics/src/model.rs"]
mod model;

use model::{build, event, model};
use rynt::dev::diagnostics::{check_coverage, FactKind, Inspector, Outcome, TraceLimits};
use rynt::dev::Verdict;
use rynt::{Fault, Fields, Value};

fn verify() -> u32 {
    let (doc, rev, p) = build(&model(3)).unwrap();
    let required = Fields::from([
        ("ok".into(), "gate".into()),
        ("result".into(), "receipt".into()),
    ]);
    assert_eq!(
        check_coverage(&doc, &rev, "audit", &required)
            .unwrap()
            .verdict,
        Verdict::Yes
    );
    let inspector = Inspector::authorize(
        &doc,
        &rev,
        [
            "credit", "debit", "ratio", "attempt", "extra", "gate", "release", "forward",
        ],
        TraceLimits {
            facts: 64,
            bytes: 4096,
        },
    )
    .unwrap();
    let mut live = p.start(&Fields::new()).unwrap();
    let mut probe = live.fork().unwrap();
    probe
        .feed(1, &[event("attempt", 0, 7, 0), event("extra", 0, 11, 99)])
        .unwrap();
    let before = probe.snapshot().unwrap();
    let trace = inspector.replay(&probe).unwrap().unwrap();
    assert!(!trace.truncated);
    assert_eq!(probe.snapshot().unwrap(), before);
    assert_eq!(
        trace.outcome("forward"),
        Some(&Outcome::Fault(Fault::Arithmetic))
    );
    let sites = trace
        .chain("forward")
        .into_iter()
        .map(|f| f.path.join("."))
        .collect::<Vec<_>>();
    assert_eq!(
        sites,
        [
            "rules.forward.value",
            "rules.release.when",
            "rules.gate.value.1",
            "rules.ratio.value.2"
        ]
    );
    assert!(trace
        .facts()
        .iter()
        .any(|f| matches!(&f.kind,FactKind::Event(k) if k.source=="attempt" && k.seq==7)));
    let mut sent = vec![];
    for (id, n) in [(1, 1), (2, 0), (3, 2)] {
        let cmd = [
            event("ticket", 0, id, id),
            event("attempt", 0, id, n),
            event("finish", 2, id, id),
        ];
        assert_eq!(
            action::attempt(&mut live, 0, id, &cmd, &mut sent).unwrap(),
            id == 3
        );
    }
    assert_eq!(sent, [3]);
    let view = live.observe("screen").unwrap();
    let number = |name: &str| match view.state[name] {
        Value::I64(n) => n as u32,
        _ => panic!("missing integer"),
    };
    number("left") * 100 + number("right") * 10 + number("credit")
}

#[test]
fn native_diagnostics() {
    assert_eq!(verify(), 851);
}

#[cfg(target_arch = "wasm32")]
#[no_mangle]
pub extern "C" fn check_diagnostics() -> u32 {
    verify()
}
