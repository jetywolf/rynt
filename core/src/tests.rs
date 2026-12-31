use super::*;
use codec::{decode, encode, Wire};
use Value::{Bool, Bytes, List, Record, Text, F64, I64};

const LIMITS: Limits = Limits {
    bytes: 1 << 20,
    events: 128,
    fuel: 100_000,
};
const METER: &[u8] = include_bytes!("../tests/fixtures/meter.rynt");
const PENDING: &[u8] = include_bytes!("../tests/fixtures/pending.snapshot");

fn text(s: &str) -> Value {
    Text(s.into())
}
macro_rules! obj {
    ($($k:literal=>$v:expr),* $(,)?) => {Record(Fields::from([$(($k.to_string(),$v)),*]))};
}
macro_rules! e {
    ($op:literal $(,$arg:expr)* $(,)?)=>{List(vec![text($op),$($arg),*])};
}
fn int(i: i64) -> Value {
    e!("const", text("i64"), I64(i))
}
fn flag(b: bool) -> Value {
    e!("const", text("bool"), Bool(b))
}
fn f(x: f64) -> Value {
    e!("const", text("f64"), F64(x))
}
fn map(v: &mut Value) -> &mut Fields<Value> {
    let Record(fields) = v else {
        panic!("expected record")
    };
    fields
}
fn at<'a>(v: &'a mut Value, path: &[&str]) -> &'a mut Value {
    let mut v = v;
    for key in path {
        v = map(v).get_mut(*key).unwrap();
    }
    v
}
fn meter() -> Value {
    decode(METER, 2, LIMITS).unwrap()
}
fn packet(v: &Value) -> Vec<u8> {
    encode(2, v, LIMITS).unwrap()
}
fn load(v: &Value) -> Program {
    Program::load(&packet(v), LIMITS).unwrap()
}
fn start(v: &Value) -> Instance {
    load(v).start(&Fields::new()).unwrap()
}
fn sample(at: i64, seq: i64, value: i64) -> Event {
    Event {
        at,
        seq,
        source: "sample".into(),
        value: I64(value),
    }
}
fn total(run: &Instance) -> Value {
    run.observe("meter").unwrap().state["total"].clone()
}
fn rule(v: Value) -> Value {
    obj!("on"=>List(vec![text("sample")]),"fuel"=>I64(10000),"value"=>v)
}
fn emit(d: &mut Value, id: &str, expr: Value) {
    map(at(d, &["rules"])).insert(id.into(), rule(expr));
    let List(ports) = at(d, &["views", "meter", "events"]) else {
        unreachable!()
    };
    ports.push(obj!("name"=>text(id),"from"=>text(id)));
}
fn timer(d: &mut Value, first: i64, write: Option<&str>) {
    let mut spec = obj!("first"=>I64(first),"phase"=>I64(-1),"priority"=>I64(4));
    if let Some(id) = write {
        map(&mut spec).insert("write".into(), text(id));
    }
    map(at(d, &["timers"])).insert("clock".into(), spec);
}
fn set_value(d: &mut Value, expr: Value) {
    *at(d, &["rules", "accumulate", "value"]) = expr;
}
fn once(d: &Value) -> Vec<Signal> {
    let mut x = start(d);
    x.feed(END, &[sample(1, 0, 1)]).unwrap();
    x.step().unwrap();
    x.observe("meter")
        .unwrap()
        .events
        .into_iter()
        .map(|e| e.signal)
        .collect()
}

#[test]
fn exclusive_prefix_source_order_and_atomic_retries() {
    let mut d = meter();
    timer(&mut d, 5, None);
    let ids = List(vec![text("sample"), text("clock")]);
    *at(&mut d, &["rules", "accumulate", "on"]) = ids.clone();
    set_value(
        &mut d,
        e!(
            "fold",
            e!("events", ids),
            int(0),
            e!(
                "add",
                e!("mul", e!("acc"), int(10)),
                e!("field", e!("item"), text("value"))
            )
        ),
    );
    let mut x = start(&d);
    x.feed(5, &[]).unwrap();
    let saved = x.snapshot().unwrap();
    assert_eq!(
        x.step().unwrap(),
        Step::Waiting {
            before: 5,
            next: Some(5)
        }
    );
    let mut reserved = sample(5, 0, 1);
    reserved.source = "clock".into();
    assert_eq!(x.feed(6, &[reserved]).unwrap_err().code, Code::Denied);
    for bad in [
        sample(4, 0, 0),
        sample(6, 0, 0),
        sample(5, 1, 5),
        sample(5, -1, 2),
        Event {
            source: "unknown".into(),
            ..sample(5, 2, 1)
        },
        Event {
            value: Bool(true),
            ..sample(5, 2, 1)
        },
    ] {
        assert_eq!(
            x.feed(6, &[sample(5, 1, 2), bad]).unwrap_err().code,
            Code::Invalid
        );
        assert_eq!(x.snapshot().unwrap(), saved);
    }
    x.feed(6, &[sample(5, 2, 3), sample(5, 1, 2)]).unwrap();
    assert_eq!(x.step().unwrap(), Step::Advanced(5));
    assert_eq!(total(&x), I64(523)); // earlier phase, then seq 1, seq 2
    assert_eq!(
        x.step().unwrap(),
        Step::Waiting {
            before: 6,
            next: None
        }
    );
    assert!(x.feed(6, &[]).is_err());
    x.feed(END, &[]).unwrap();
    assert_eq!(x.step().unwrap(), Step::End);
    assert!(x.feed(END, &[]).is_err());
}

#[test]
fn rearm_future_cancel_and_illegal_reschedule() {
    let mut d = meter();
    timer(&mut d, 0, Some("accumulate"));
    *at(&mut d, &["rules", "accumulate", "on"]) = List(vec![text("clock")]);
    set_value(
        &mut d,
        e!(
            "if",
            e!("lt", e!("now"), int(2)),
            e!("add", e!("now"), int(2)),
            int(END)
        ),
    );
    let p = load(&d);
    let mut x = p.start(&Fields::new()).unwrap();
    x.feed(END, &[]).unwrap();
    assert_eq!(x.step().unwrap(), Step::Advanced(0));
    assert_eq!(total(&x), I64(2));
    let mut copy = p.restore(&x.snapshot().unwrap()).unwrap();
    assert_eq!(copy.step().unwrap(), Step::Advanced(2));
    assert_eq!(copy.step().unwrap(), Step::End);
    set_value(&mut d, e!("now"));
    emit(&mut d, "follows", e!("out", text("accumulate")));
    *at(&mut d, &["rules", "follows", "on"]) = List(vec![text("clock")]);
    let mut x = start(&d);
    x.feed(END, &[]).unwrap();
    x.step().unwrap();
    let o = x.observe("meter").unwrap();
    assert_eq!(o.events.len(), 2);
    assert!(o
        .events
        .iter()
        .all(|x| x.signal == Signal::Fault(Fault::Schedule)));
    assert_eq!(x.step().unwrap(), Step::End);
}

#[test]
fn hidden_batch_preserves_only_the_last_visible_delivery() {
    let mut d = meter();
    timer(&mut d, 2, None);
    let p = load(&d);
    let mut x = p.start(&Fields::new()).unwrap();
    assert_eq!(x.observe("secret").unwrap_err().code, Code::Denied);
    assert!(x.observe("meter").unwrap().events.is_empty());
    x.feed(END, &[sample(1, 1, 4), sample(3, 2, 8)]).unwrap();
    x.step().unwrap();
    let first = x.observe("meter").unwrap();
    assert_eq!(x.step().unwrap(), Step::Advanced(2));
    assert_eq!(x.observe("meter").unwrap(), first);
    let mut other = p.restore(&x.snapshot().unwrap()).unwrap();
    assert_eq!(other.observe("meter").unwrap(), first);
    other.step().unwrap();
    assert_eq!(total(&other), I64(12));
    assert_eq!(other.observe("meter").unwrap().events[0].at, 3);
    assert_eq!(total(&x), I64(4));
}

#[test]
fn old_memory_typed_edges_and_local_faults() {
    let mut d = meter();
    emit(&mut d, "aa", e!("out", text("accumulate"))); // stored before its producer
    emit(&mut d, "previous", e!("old", text("sum")));
    emit(
        &mut d,
        "absent",
        e!("at", e!("list", text("i64"), List(vec![])), int(0)),
    );
    emit(&mut d, "silent", int(1));
    map(at(&mut d, &["rules", "silent"])).insert("when".into(), flag(false));
    emit(&mut d, "empty", e!("out", text("silent")));
    emit(&mut d, "overflow", e!("add", int(i64::MAX), int(1)));
    emit(&mut d, "divide", e!("div", int(i64::MIN), int(-1)));
    emit(&mut d, "modulo", e!("rem", int(i64::MIN), int(-1)));
    emit(
        &mut d,
        "lazy",
        e!("if", flag(true), int(3), e!("div", int(3), int(0))),
    );
    *at(&mut d, &["rules", "silent", "fuel"]) = I64(2); // false guard costs exactly two
    assert_eq!(
        once(&d),
        vec![
            Signal::Value(I64(1)),
            Signal::Value(I64(1)),
            Signal::Value(I64(0)),
            Signal::Missing,
            Signal::Fault(Fault::Arithmetic),
            Signal::Fault(Fault::Arithmetic),
            Signal::Value(I64(0)),
            Signal::Value(I64(3))
        ]
    );
}

#[test]
fn exact_fuel_and_failed_writes() {
    let mut d = meter();
    set_value(&mut d, int(7));
    emit(&mut d, "other", int(9));
    for fuel in [9, 10] {
        *at(&mut d, &["rules", "accumulate", "fuel"]) = I64(fuel);
        let mut x = start(&d);
        x.feed(END, &[sample(1, 1, 1)]).unwrap();
        x.step().unwrap();
        let events = x.observe("meter").unwrap().events;
        assert_eq!(events[1].signal, Signal::Value(I64(9)));
        if fuel == 9 {
            assert_eq!(total(&x), I64(0));
            assert_eq!(events[0].signal, Signal::Fault(Fault::Fuel));
        } else {
            assert_eq!(total(&x), I64(7));
        }
    }
    let mut d = meter();
    // Enter events, encode list; enter old; enter acc,item,field,add; then fold.
    let item = obj!("source"=>text("sample"),"value"=>I64(1)).size() as i64;
    let budget = 1 + (1 + 5 + item) + 10 + 10 + (1 + 1 + item + 9) + 10 + 9;
    *at(&mut d, &["rules", "accumulate", "fuel"]) = I64(budget);
    assert_eq!(once(&d), vec![Signal::Value(I64(1))]);
    *at(&mut d, &["rules", "accumulate", "fuel"]) = I64(budget - 1);
    assert_eq!(once(&d), vec![Signal::Fault(Fault::Fuel)]);
}

#[test]
fn composite_parameters_and_nested_folds() {
    let mut d = meter();
    let shape =
        obj!("fields"=>obj!("bytes"=>text("bytes"),"label"=>text("text"),"scale"=>text("f64")));
    map(at(&mut d, &["params"])).insert("config".into(), shape);
    map(at(&mut d, &["cells"])).insert("meta".into(), obj!("initial"=>e!("param",text("config"))));
    map(at(&mut d, &["views", "meter", "state"])).insert("meta".into(), text("meta"));
    let list = e!(
        "append",
        e!("list", text("i64"), List(vec![int(2)])),
        int(3)
    );
    let inner = e!(
        "fold",
        list.clone(),
        e!("acc"),
        e!("add", e!("acc"), e!("item"))
    );
    set_value(&mut d, e!("fold", list.clone(), int(0), inner));
    emit(
        &mut d,
        "detail",
        e!(
            "record",
            obj!(
        "n"=>e!("len",list.clone()),"first"=>e!("at",list,int(0)),
        "meta"=>e!("param",text("config")))
        ),
    );
    let p = load(&d);
    assert!(p.start(&Fields::new()).is_err());
    let v = obj!("label"=>text("测试"),"bytes"=>Bytes(vec![0,1,255]),"scale"=>F64(-0.0));
    let mut run = p
        .start(&Fields::from([("config".into(), v.clone())]))
        .unwrap();
    run.feed(END, &[sample(0, 1, 11)]).unwrap();
    run.step().unwrap();
    let restored = p.restore(&run.snapshot().unwrap()).unwrap();
    assert_eq!(total(&restored), I64(10));
    let view = restored.observe("meter").unwrap();
    assert_eq!(view.state["meta"], v);
    assert_eq!(
        view.events[1].signal,
        Signal::Value(obj!("n"=>I64(2),"first"=>I64(2),"meta"=>v))
    );
}

#[test]
fn float_rounding_subnormals_and_rejection() {
    let mut d = meter();
    emit(&mut d, "tie", e!("add", f(1.0), f(f64::EPSILON / 2.0)));
    emit(&mut d, "subnormal", e!("div", f(f64::from_bits(2)), f(2.0)));
    emit(&mut d, "divZero", e!("div", f(1.0), f(0.0)));
    emit(&mut d, "overflow", e!("mul", f(f64::MAX), f(2.0)));
    emit(&mut d, "negativeZero", e!("mul", f(-1.0), f(0.0)));
    let values = once(&d);
    assert_eq!(values[1], Signal::Value(F64(1.0)));
    assert_eq!(values[2], Signal::Value(F64(f64::from_bits(1))));
    assert_eq!(
        values[3..5],
        [
            Signal::Fault(Fault::Arithmetic),
            Signal::Fault(Fault::Arithmetic)
        ]
    );
    assert!(matches!(values[5],Signal::Value(F64(x)) if x.to_bits()==0));
    *at(&mut d, &["inputs", "sample", "type"]) = text("f64");
    set_value(&mut d, int(0));
    let p = load(&d);
    let mut x = p.start(&Fields::new()).unwrap();
    for bad in [f64::INFINITY, f64::NAN, f64::NEG_INFINITY] {
        assert!(x
            .feed(
                1,
                &[Event {
                    value: F64(bad),
                    ..sample(0, 0, 0)
                }]
            )
            .is_err());
    }
    x.feed(
        1,
        &[Event {
            value: F64(-0.0),
            ..sample(0, 0, 0)
        }],
    )
    .unwrap();
    assert!(p.restore(&x.snapshot().unwrap()).is_ok());
}

#[test]
fn loader_checks_hidden_edges_and_types() {
    let bad = |d: &Value| {
        assert_eq!(
            Program::load(&packet(d), LIMITS).err().unwrap().code,
            Code::Invalid
        )
    };
    for expr in [
        e!("out", text("accumulate")),
        e!("if", flag(true), int(0), e!("out", text("accumulate"))),
        e!("out", text("notHere")),
        e!("acc"),
        e!("old", text("absent")),
        flag(true),
        e!("mul", flag(true), int(1)),
        e!("unknown", int(1)),
        e!(
            "fold",
            e!("list", text("i64"), List(vec![])),
            int(1),
            flag(false)
        ),
    ] {
        let mut d = meter();
        set_value(&mut d, expr);
        bad(&d);
    }
    let mut d = meter();
    emit(
        &mut d,
        "computed",
        e!("eq", e!("out", text("accumulate")), int(1)),
    );
    map(at(&mut d, &["rules", "accumulate"])).insert("when".into(), e!("out", text("computed")));
    bad(&d);
    let mut d = meter();
    timer(&mut d, END, None);
    emit(&mut d, "leak", e!("events", List(vec![text("clock")])));
    bad(&d);
    let mut d = meter();
    *at(&mut d, &["views", "meter", "events"]) = List(vec![
        obj!("name"=>text("bad name"),"from"=>text("accumulate")),
    ]);
    bad(&d);
    // Lists of text in literal data cannot create fake dependency edges.
    let mut d = meter();
    emit(
        &mut d,
        "data",
        e!(
            "const",
            obj!("list"=>text("text")),
            List(vec![text("out"), text("absent")])
        ),
    );
    assert!(Program::load(&packet(&d), LIMITS).is_ok());
}

#[test]
fn event_and_snapshot_ceilings_are_atomic() {
    assert_eq!(
        Program::load(
            METER,
            Limits {
                fuel: 9999,
                ..LIMITS
            }
        )
        .err()
        .unwrap()
        .code,
        Code::Limit
    );
    let p = Program::load(
        METER,
        Limits {
            events: 1,
            ..LIMITS
        },
    )
    .unwrap();
    assert!(p.restore(PENDING).is_err());
    let mut x = p.start(&Fields::new()).unwrap();
    x.feed(1, &[sample(0, 0, 1)]).unwrap();
    let old = x.snapshot().unwrap();
    assert_eq!(x.feed(2, &[sample(1, 1, 2)]).unwrap_err().code, Code::Limit);
    assert_eq!(x.snapshot().unwrap(), old);
    x.step().unwrap();
    x.feed(2, &[sample(1, 1, 2)]).unwrap();

    let mut d = meter();
    emit(
        &mut d,
        "large",
        e!("const", text("bytes"), Bytes(vec![5; 512])),
    );
    let mut run = start(&d);
    run.feed(END, &[sample(0, 1, 20)]).unwrap();
    let saved = run.snapshot().unwrap();
    let p = Program::load(
        &packet(&d),
        Limits {
            bytes: saved.len() as i64,
            ..LIMITS
        },
    )
    .unwrap();
    let mut run = p.restore(&saved).unwrap();
    assert_eq!(run.step().unwrap_err().code, Code::Limit);
    assert_eq!(run.snapshot().unwrap(), saved);
    assert_eq!(total(&run), I64(0));
    let p = Program::load(
        METER,
        Limits {
            bytes: PENDING.len() as i64 - 1,
            ..LIMITS
        },
    )
    .unwrap();
    let mut run = p.start(&Fields::new()).unwrap();
    let before = run.snapshot().unwrap();
    assert!(run.feed(6, &[sample(5, 2, 3), sample(5, 1, 2)]).is_err());
    assert_eq!(before, run.snapshot().unwrap());
}

#[test]
fn corrupt_incompatible_and_structurally_invalid_artifacts() {
    let p = load(&meter());
    for n in 0..METER.len() {
        assert!(Program::load(&METER[..n], LIMITS).is_err());
    }
    for n in 0..PENDING.len() {
        assert!(p.restore(&PENDING[..n]).is_err());
    }
    let mut bytes = METER.to_vec();
    bytes[14] = 2;
    assert_eq!(
        Program::load(&bytes, LIMITS).err().unwrap().code,
        Code::Unsupported
    );
    bytes[14] = 1;
    bytes[40] ^= 1;
    assert!(Program::load(&bytes, LIMITS).is_err());
    let mut d = meter();
    *at(&mut d, &["cells", "sum", "initial"]) = int(100);
    assert_eq!(
        load(&d).restore(PENDING).err().unwrap().code,
        Code::Conflict
    );
    assert!(load(&d).restore(METER).is_err());
    let mut state = decode(PENDING, 3, LIMITS).unwrap();
    let List(es) = at(&mut state, &["queue"]) else {
        unreachable!()
    };
    es.reverse();
    assert!(p.restore(&encode(3, &state, LIMITS).unwrap()).is_err());
    let mut state = decode(PENDING, 3, LIMITS).unwrap();
    *at(&mut state, &["seq", "sample"]) = I64(3);
    assert!(p.restore(&encode(3, &state, LIMITS).unwrap()).is_err());
    assert_eq!(encode(2, &meter(), LIMITS).unwrap(), METER);
    assert_eq!(
        p.restore(PENDING).unwrap().snapshot_size(),
        PENDING.len() as u64
    );
    assert_eq!(meter().size() + codec::OVERHEAD, METER.len() as u64);
}

#[test]
fn parameterized_decimal_fold_and_multiple_intervals() {
    let mut d = meter();
    map(at(&mut d, &["params"])).insert("base".into(), text("i64"));
    set_value(
        &mut d,
        e!(
            "fold",
            e!("events", List(vec![text("sample")])),
            e!("old", text("sum")),
            e!(
                "add",
                e!("mul", e!("acc"), e!("param", text("base"))),
                e!("field", e!("item"), text("value"))
            )
        ),
    );
    let p = load(&d);
    let mut r = p.start(&Fields::from([("base".into(), I64(10))])).unwrap();
    r.feed(6, &[sample(5, 2, 3), sample(5, 1, 2)]).unwrap();
    r.feed(8, &[sample(7, 4, 5), sample(6, 3, 4)]).unwrap();
    for (t, n) in [(5, 23), (6, 234), (7, 2345)] {
        let saved = r.snapshot().unwrap();
        assert_eq!(saved.len() as u64, r.snapshot_size());
        r = p.restore(&saved).unwrap();
        assert_eq!(r.step().unwrap(), Step::Advanced(t));
        assert_eq!(total(&r), I64(n));
    }
}

#[test]
fn bounded_syntax_and_long_rule_chains() {
    let mut d = meter();
    let nested = (0..48).fold(int(1), |e, _| e!("add", e, int(1)));
    set_value(&mut d, nested);
    assert_eq!(once(&d), [Signal::Value(I64(49))]);
    let too_deep = (0..75).fold(int(1), |e, _| e!("add", e, int(1)));
    set_value(&mut d, too_deep);
    assert_eq!(
        Program::load(&packet(&d), LIMITS).err().unwrap().code,
        Code::Limit
    );

    let mut d = meter();
    let mut previous = "accumulate".to_string();
    for i in 0..2048 {
        let name = format!("copy{i}");
        let mut r = rule(e!("out", text(&previous)));
        map(&mut r).insert("fuel".into(), I64(10));
        map(at(&mut d, &["rules"])).insert(name.clone(), r);
        previous = name;
    }
    emit(&mut d, "lastCopy", e!("out", text(&previous)));
    assert_eq!(once(&d), vec![Signal::Value(I64(1)); 2]);
}
