//! Read each foreign editor's opaque files using the public Rust API alone.
use rynt::dev::{diagnostics::*, Document, Policy, Writable};
use rynt::{Event, Fault, Fields, Limits, Program, Signal, Step, Value};
use std::path::Path;

fn main() {
    let limits = Limits {
        bytes: 1 << 20,
        events: 1024,
        fuel: 100_000,
    };
    let policy = Policy {
        writable: Writable::All,
        protect: ["meter".into()].into(),
    };
    let t = 9_007_199_254_740_993;
    for dir in std::env::args().skip(1) {
        let read = |name| std::fs::read(Path::new(&dir).join(name)).unwrap();
        let packet = read("packet");
        let doc = Document::open(&policy, limits, Some(&read("archive"))).unwrap();
        let head = doc.read().unwrap();
        assert_eq!(head.definition.timers["idle"].first, None);
        assert_eq!(doc.build(&head.revision).unwrap(), packet);
        assert_eq!(doc.save(&head.revision).unwrap(), read("archive"));
        let program = Program::load(&packet, limits).unwrap();
        let mut run = program.start(&Fields::new()).unwrap();
        let sample = |seq, n| Event {
            at: t,
            seq,
            source: "sample".into(),
            value: Value::I64(n),
        };
        run.feed(t + 1, &[sample(t, 0), sample(t + 1, 4)]).unwrap();
        assert_eq!(run.snapshot().unwrap(), read("pending"));
        let restored = program.restore(&read("pending")).unwrap();
        let trace = Inspector::authorize(
            &doc,
            &head.revision,
            ["sample", "forward", "ratio"],
            TraceLimits {
                facts: 128,
                bytes: 4096,
            },
        )
        .unwrap()
        .replay(&restored)
        .unwrap()
        .unwrap();
        assert_eq!(
            trace
                .chain("forward")
                .iter()
                .map(|f| f.path[1].as_str())
                .collect::<Vec<_>>(),
            ["forward", "ratio"]
        );
        assert_eq!(run.step().unwrap(), Step::Advanced(t));
        assert_eq!(
            run.observe("meter").unwrap().events[0].signal,
            Signal::Fault(Fault::Arithmetic)
        );
        assert_eq!(run.snapshot().unwrap(), read("after"));
        println!("Rust OK: {dir}, archive, program, both snapshots and trace");
    }
}
