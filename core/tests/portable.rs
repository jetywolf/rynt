//! Same host code and artifacts on native Rust and wasm32 (tools/check-wasm.sh).
use rynt::{Code, Event, Fields, Instance, Limits, Program, Signal, Step, Value, END};

const METER: &[u8] = include_bytes!("../examples/standalone/meter.rynt");
const PENDING: &[u8] = include_bytes!("fixtures/pending.snapshot");
const COMMITTED: &[u8] = include_bytes!("fixtures/committed.snapshot");
const LIMITS: Limits = Limits {
    bytes: 1_048_576,
    events: 1024,
    fuel: 100_000,
};

fn sample(at: i64, seq: i64, x: i64) -> Event {
    Event {
        at,
        seq,
        source: "sample".into(),
        value: Value::I64(x),
    }
}

fn read(run: &Instance) -> i64 {
    let o = run.observe("meter").unwrap();
    let Value::I64(value) = o.state["total"] else {
        panic!("meter type")
    };
    assert_eq!(o.events.len(), 1);
    assert_eq!(o.events[0].signal, Signal::Value(Value::I64(value)));
    value
}

fn replay() -> u32 {
    let program = Program::load(METER, LIMITS).unwrap();
    let mut live = program.start(&Fields::new()).unwrap();
    live.feed(6, &[sample(5, 2, 3), sample(5, 1, 2)]).unwrap();
    assert_eq!(live.snapshot().unwrap(), PENDING);
    let mut restored = program.restore(PENDING).unwrap();
    let frozen = program.restore(COMMITTED).unwrap();
    drop(program);
    for run in [&mut live, &mut restored] {
        assert_eq!(run.step().unwrap(), Step::Advanced(5));
        assert_eq!(run.snapshot().unwrap(), COMMITTED);
        assert_eq!(
            run.step().unwrap(),
            Step::Waiting {
                before: 6,
                next: None
            }
        );
        assert_eq!(
            run.observe("meter").unwrap(),
            frozen.observe("meter").unwrap()
        );
        assert_eq!(read(run), 5);
    }
    assert_eq!(
        live.feed(7, &[sample(6, 2, 0)]).unwrap_err().code,
        Code::Invalid
    );
    let mut branch = live.fork().unwrap();
    for (run, x) in [(&mut live, 1), (&mut branch, 2)] {
        run.feed(END, &[sample(6, 3, x)]).unwrap();
        assert_eq!(run.step().unwrap(), Step::Advanced(6));
        assert_eq!(run.step().unwrap(), Step::End);
        assert_eq!(read(run), 5 + x);
    }
    assert_eq!(frozen.snapshot().unwrap(), COMMITTED);
    (1000 * read(&frozen) + 100 * read(&restored) + 10 * read(&live) + read(&branch)) as u32
}

#[test]
fn native_roundtrip() {
    fn shared<T: Send + Sync>() {}
    fn movable<T: Send>() {}
    shared::<Program>();
    movable::<Instance>();
    assert_eq!(METER, include_bytes!("fixtures/meter.rynt"));
    assert_eq!(replay(), 5567);
}

#[cfg(target_arch = "wasm32")]
#[no_mangle]
pub extern "C" fn check_runtime() -> u32 {
    replay()
}
