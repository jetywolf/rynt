//! Application policy, using only runtime APIs. Keep the original instance and
//! the host's external effect log unchanged until both receipts are verified.
use rynt::{Event, Fields, Instance, Observation, Result, Signal, Step, Value};

fn current<'a>(view: &'a Observation, at: i64, name: &str) -> Option<&'a Value> {
    view.events
        .iter()
        .find(|e| e.at == at && e.name == name)
        .and_then(|e| match &e.signal {
            Signal::Value(v) => Some(v),
            _ => None,
        })
}

pub fn attempt(
    live: &mut Instance,
    at: i64,
    id: i64,
    events: &[Event],
    sent: &mut Vec<i64>,
) -> Result<bool> {
    let Some(before) = at.checked_add(3) else {
        return Ok(false);
    };
    let mut branch = live.fork()?;
    branch.feed(before, events)?;
    let mut paid = false;
    let mut complete = false;
    let mut staged = vec![];
    while let Step::Advanced(t) = branch.step()? {
        let audit = branch.observe("audit")?;
        if t == at {
            paid = current(&audit, t, "id") == Some(&Value::I64(id))
                && matches!(current(&audit, t, "cost"), Some(Value::I64(_)))
                && current(&audit, t, "ok") == Some(&Value::Bool(true));
        }
        if t == at + 2 {
            let receipt = Value::Record(Fields::from([
                ("id".into(), Value::I64(id)),
                ("done".into(), Value::Bool(true)),
            ]));
            complete = current(&audit, t, "result") == Some(&receipt)
                && matches!(current(&audit, t, "left"), Some(Value::I64(_)))
                && matches!(current(&audit, t, "right"), Some(Value::I64(_)));
        }
        // An unrelated timer is harmless. Extra action writes are not.
        if audit.events.iter().any(|e| {
            e.at == t
                && match e.name.as_str() {
                    "id" | "cost" | "ok" => t != at,
                    "result" | "left" | "right" => t != at + 2,
                    _ => true,
                }
        }) {
            return Ok(false);
        }
        if t == at && current(&branch.observe("effects")?, t, "send").is_some() {
            staged.push(id);
        }
    }
    if !paid || !complete || staged.len() != 1 {
        return Ok(false);
    }
    *live = branch;
    sent.extend(staged);
    Ok(true)
}
