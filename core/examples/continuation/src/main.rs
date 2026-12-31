//! Independent v1 host. Only this host knows the two definitions' stop point,
//! units, origin, journal, external obligations and application-level defaults.
#[cfg(feature = "dev")]
mod author;
use rynt::{Code, Event, Fault, Fields, Instance, Limits, Program, Signal, Step, Value};
use std::{fs, path::Path};

const LIMITS: Limits = Limits {
    bytes: 1 << 20,
    events: 1024,
    fuel: 100_000,
};
fn event(id: &str, at: i64, seq: i64, x: i64) -> Event {
    Event {
        at,
        seq,
        source: id.to_owned(),
        value: Value::I64(x),
    }
}
fn read(dir: &Path, name: &str) -> Vec<u8> {
    fs::read(dir.join(name)).unwrap()
}
fn load(dir: &Path, name: &str) -> Program {
    Program::load(&read(dir, &format!("{name}.rynt")), LIMITS).unwrap()
}
fn journal(dir: &Path) -> Vec<Event> {
    fs::read_to_string(dir.join("journal.tsv"))
        .unwrap()
        .lines()
        .map(|line| {
            let fields: Vec<_> = line.split('\t').collect();
            let [name, at, seq, value] = fields.as_slice() else {
                panic!("journal")
            };
            event(
                name,
                at.parse().unwrap(),
                seq.parse().unwrap(),
                value.parse().unwrap(),
            )
        })
        .collect()
}
fn checkpoint(source: &Program, before: i64, events: &[Event]) -> Vec<u8> {
    let mut old = source.start(&Fields::new()).unwrap();
    old.feed(before, events).unwrap();
    assert!(matches!(old.step().unwrap(), Step::Advanced(_)));
    old.snapshot().unwrap()
}

#[derive(Clone)]
struct Transition<'a> {
    stop: i64,
    before: i64,
    journal: &'a [Event],
    unit: &'a str,
    origin: &'a str,
    map_adjust: bool,
    outstanding: &'a [u64],
}
impl<'a> Transition<'a> {
    fn normal(journal: &'a [Event]) -> Self {
        Self {
            stop: 2000,
            before: 4001,
            journal,
            unit: "ms",
            origin: "old",
            map_adjust: true,
            outstanding: &[],
        }
    }
}
#[derive(Debug, PartialEq)]
enum Refusal {
    WrongSource,
    Journal,
    Stale,
    Schema,
    Clock,
    Unmapped,
    Unsettled,
    Candidate,
}

// This example admits exactly one old prefix: a mark plus zero or more future
// adjustments. Reproduce it and compare the opaque snapshot before remapping.
// A host with other histories needs its own stop-point contract.
fn resume(
    source: &Program,
    target: &Program,
    saved: &[u8],
    tx: &Transition<'_>,
) -> Result<Instance, Refusal> {
    use Refusal::*;
    if !tx.outstanding.is_empty() {
        return Err(Unsettled);
    }
    let old = source.restore(saved).map_err(|_| WrongSource)?;
    let mut proof = source.start(&Fields::new()).map_err(|_| Journal)?;
    proof.feed(tx.before, tx.journal).map_err(|_| Journal)?;
    if proof.step().map_err(|_| Journal)? != Step::Advanced(tx.stop) {
        return Err(Stale);
    }
    if proof.snapshot().map_err(|_| Journal)? != saved {
        return Err(Journal);
    }
    let view = old.observe("handoff").map_err(|_| Schema)?;
    let [mark] = view.events.as_slice() else {
        return Err(Stale);
    };
    if mark.name != "marked" || mark.at != tx.stop {
        return Err(Stale);
    }
    let Signal::Value(Value::Record(r)) = &mark.signal else {
        return Err(Schema);
    };
    let (Some(Value::I64(left)), Some(Value::Bool(held)), Some(Value::I64(0))) = (
        r.get("left"),
        view.state.get("held"),
        view.state.get("total"),
    ) else {
        return Err(Schema);
    };
    if tx.unit != "ms"
        || tx.origin != "old"
        || r.get("unit") != Some(&Value::Text(tx.unit.into()))
        || r.get("origin") != Some(&Value::Text(tx.origin.into()))
        || !(0..=5000).contains(left)
        || tx.stop.checked_add(*left) != Some(5000)
        || *held != (*left > 0)
    {
        return Err(Clock);
    }
    let mut inputs = vec![event("resume", 0, 1, 0)];
    let mut seen = false;
    for e in tx.journal {
        if e.at == tx.stop && e.source == "mark" && !seen {
            seen = true;
            continue;
        }
        if e.at <= tx.stop || e.source != "adjust" || !tx.map_adjust {
            return Err(Unmapped);
        }
        inputs.push(event(
            "delta",
            e.at - tx.stop,
            e.seq,
            match e.value {
                Value::I64(x) => x,
                _ => return Err(Schema),
            },
        ));
    }
    if !seen {
        return Err(Stale);
    }
    let mut next = target
        .start(&Fields::from([
            ("flag".into(), Value::Bool(*held)),
            ("left".into(), Value::I64(*left)),
        ]))
        .map_err(|_| Candidate)?;
    next.feed(tx.before - tx.stop, &inputs)
        .map_err(|_| Candidate)?;
    if next.step().map_err(|_| Candidate)? != Step::Advanced(0) {
        return Err(Candidate);
    }
    let v = next.observe("current").map_err(|_| Candidate)?;
    let (name, signal) = if *left == 0 {
        ("expire", Value::Bool(false))
    } else {
        ("arm", Value::I64(*left))
    };
    if v.events.len() != 1
        || v.events[0].at != 0
        || v.events[0].name != name
        || v.events[0].signal != Signal::Value(signal)
        || v.state.get("added") != Some(&Value::I64(3))
        || v.state.get("held") != Some(&Value::Bool(*held))
        || v.state.get("total") != Some(&Value::I64(0))
    {
        return Err(Candidate);
    }
    Ok(next)
}
fn finish(run: &mut Instance) {
    assert_eq!(run.step().unwrap(), Step::Advanced(1200));
    assert_eq!(
        run.observe("current").unwrap().state["total"],
        Value::I64(7)
    );
    run.feed(3000, &[]).unwrap();
    assert_eq!(
        run.step().unwrap(),
        Step::Waiting {
            before: 3000,
            next: Some(3000)
        }
    );
    assert_eq!(
        run.observe("current").unwrap().state["held"],
        Value::Bool(true)
    );
    run.feed(3001, &[]).unwrap();
    assert_eq!(run.step().unwrap(), Step::Advanced(3000));
    let view = run.observe("current").unwrap();
    assert_eq!(view.state["held"], Value::Bool(false));
    assert_eq!(view.events[0].name, "expire");
    assert_eq!(view.events[0].at, 3000);
}
fn verify(dir: &Path) {
    let old = load(dir, "old");
    let new = load(dir, "new");
    let saved = read(dir, "mark.snapshot");
    let mut original = old.restore(&saved).unwrap();
    assert_eq!(new.restore(&saved).unwrap_err().code, Code::Conflict);
    let events = journal(dir);
    let tx = Transition::normal(&events);
    for (bad, reason) in [
        (
            Transition {
                stop: 2001,
                ..tx.clone()
            },
            Refusal::Stale,
        ),
        (
            Transition {
                unit: "s",
                ..tx.clone()
            },
            Refusal::Clock,
        ),
        (
            Transition {
                origin: "new",
                ..tx.clone()
            },
            Refusal::Clock,
        ),
        (
            Transition {
                map_adjust: false,
                ..tx.clone()
            },
            Refusal::Unmapped,
        ),
        (
            Transition {
                journal: &events[..1],
                ..tx.clone()
            },
            Refusal::Journal,
        ),
        (
            Transition {
                outstanding: &[17],
                ..tx.clone()
            },
            Refusal::Unsettled,
        ),
    ] {
        assert_eq!(resume(&old, &new, &saved, &bad).unwrap_err(), reason);
        assert_eq!(original.snapshot().unwrap(), saved);
    }
    let absent = [event("adjust", 2000, 1, 0)];
    let no_mark = checkpoint(&old, 4001, &absent);
    assert_eq!(
        resume(&old, &new, &no_mark, &Transition::normal(&absent)).unwrap_err(),
        Refusal::Stale
    );
    let mut candidate = resume(&old, &new, &saved, &tx).unwrap();
    assert_eq!(candidate.snapshot().unwrap(), read(dir, "moved.snapshot"));
    finish(&mut candidate);
    assert_eq!(candidate.snapshot().unwrap(), read(dir, "expired.snapshot"));
    let due_events = [event("mark", 5000, 1, 0)];
    let mut due = resume(
        &old,
        &new,
        &read(dir, "due.snapshot"),
        &Transition {
            before: 5001,
            stop: 5000,
            ..Transition::normal(&due_events)
        },
    )
    .unwrap();
    assert_eq!(
        due.step().unwrap(),
        Step::Waiting {
            before: 1,
            next: None
        }
    );
    assert_eq!(original.snapshot().unwrap(), saved);
    assert_eq!(original.step().unwrap(), Step::Advanced(3200));
    assert_eq!(original.observe("handoff").unwrap().events[0].at, 2000);
    assert_eq!(
        resume(
            &old,
            &new,
            &original.snapshot().unwrap(),
            &Transition { stop: 3200, ..tx }
        )
        .unwrap_err(),
        Refusal::Stale
    );
    assert_eq!(read(dir, "mark.snapshot"), saved);
}
fn cases(dir: &Path) {
    let packet = read(dir, "cases.rynt");
    let p = Program::load(&packet, LIMITS).unwrap();
    let mut i = p.start(&Fields::new()).unwrap();
    i.feed(5, &[]).unwrap();
    assert_eq!(
        i.step().unwrap(),
        Step::Waiting {
            before: 5,
            next: Some(5)
        }
    );
    let old = i.snapshot().unwrap();
    let batch = [event("sample", 5, 2, 3), event("sample", 5, 1, 2)];
    assert_eq!(
        i.feed(6, &[batch[0].clone(), event("sample", 4, 1, 2)])
            .unwrap_err()
            .code,
        Code::Invalid
    );
    assert_eq!(i.snapshot().unwrap(), old);
    i.feed(6, &batch).unwrap();
    assert_eq!(i.snapshot().unwrap(), read(dir, "batch.snapshot"));
    assert_eq!(i.step().unwrap(), Step::Advanced(5));
    let seen = i.observe("meter").unwrap();
    assert_eq!(
        seen.events.iter().map(|e| &e.signal).collect::<Vec<_>>(),
        [
            &Signal::Value(Value::I64(5)),
            &Signal::Value(Value::I64(23)),
            &Signal::Fault(Fault::Schedule),
            &Signal::Fault(Fault::Fuel)
        ]
    );
    let mut branch = i.fork().unwrap();
    i.feed(7, &[event("hidden", 6, 1, 1)]).unwrap();
    assert_eq!(i.step().unwrap(), Step::Advanced(6));
    assert_eq!(i.observe("meter").unwrap(), seen);
    for (run, n) in [(&mut i, 1), (&mut branch, 2)] {
        run.feed(8, &[event("sample", 7, 3, n)]).unwrap();
        assert_eq!(run.step().unwrap(), Step::Advanced(7));
        assert_eq!(
            run.observe("meter").unwrap().state["total"],
            Value::I64(5 + n)
        );
    }
    let mut bad = packet.clone();
    bad[5] = 2;
    assert_eq!(
        Program::load(&bad, LIMITS).unwrap_err().code,
        Code::Unsupported
    );
    bad = packet.clone();
    bad[6..14].fill(255);
    assert_eq!(Program::load(&bad, LIMITS).unwrap_err().code, Code::Invalid);
    assert_eq!(
        Program::load(&packet[..packet.len() - 1], LIMITS)
            .unwrap_err()
            .code,
        Code::Invalid
    );
}
fn main() {
    let mut args = std::env::args_os().skip(1);
    let path = args.next().expect("fixture directory");
    let dir = Path::new(&path);
    #[cfg(feature = "dev")]
    if args.next().as_deref() == Some(std::ffi::OsStr::new("--export")) {
        author::export(dir);
    }
    verify(dir);
    cases(dir);
    println!("Rust {} {} OK: 5/23, 6/7, 2000 -> 3000 ms, pending=7, immediate expiry, refusals preserve original",
        std::env::consts::OS,std::env::consts::ARCH);
}
