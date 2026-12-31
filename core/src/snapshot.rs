//! Snapshots contain the exact program bytes. No native addresses, hash
//! collisions, or process-local registry are involved in matching a program.
use crate::codec::{self, record, Blob, Pending, Wire, Writer};
use crate::load::{matches_fields, table};
use crate::runtime::Memory;
use crate::*;
use std::collections::VecDeque;

impl Wire for Memory {
    fn put(&self, w: &mut Writer) {
        record!(w,"cells"=>&self.cells,"delivered"=>&self.delivered,"last"=>&self.last,"timers"=>&self.timers);
    }
}
impl Wire for Instance {
    fn put(&self, w: &mut Writer) {
        record!(w,"before"=>&self.before, "memory"=>&self.mem, "params"=>&self.params,
            "program"=>&Blob(&self.program.0.packet), "queue"=>&Pending(self), "seq"=>&self.seq);
    }
}

impl Instance {
    pub(crate) fn snapshot_size(&self) -> u64 {
        codec::OVERHEAD + self.size()
    }
    /// Portable, owned bytes, including the closed but not yet consumed input.
    pub fn snapshot(&self) -> Result<Vec<u8>> {
        codec::encode(3, self, self.program.0.limits)
    }
}

impl Program {
    /// Restore into a new run. Never changes an existing instance.
    pub fn restore(&self, snapshot: &[u8]) -> Result<Instance> {
        let data = codec::decode(snapshot, 3, self.0.limits)?;
        let r = data.object(
            &["before", "memory", "params", "program", "queue", "seq"],
            &[],
        )?;
        let Value::Bytes(packet) = &r["program"] else {
            return Err(invalid("program_binding"));
        };
        if *packet != self.0.packet {
            return Err(Error::new(Code::Conflict, "program_binding"));
        }
        let plan = &self.0.plan;
        let before = r["before"].int()?;
        let m = r["memory"].object(&["cells", "delivered", "last", "timers"], &[])?;
        let last = m["last"].int()?;
        if last < -1 || last >= before {
            return Err(invalid("snapshot_time"));
        }
        let params = r["params"].fields()?;
        if !matches_fields(&plan.interface.params, params) {
            return Err(invalid("parameters"));
        }
        let cells = m["cells"].fields()?;
        if cells.len() != plan.cells.len()
            || !plan
                .cells
                .iter()
                .all(|(k, c)| cells.get(k).is_some_and(|v| c.shape.accepts(v)))
        {
            return Err(invalid("snapshot_cells"));
        }
        let timers = table(&m["timers"], Value::int)?;
        if timers.keys().ne(plan.timers.keys()) || timers.values().any(|&at| at <= last) {
            return Err(invalid("snapshot_timers"));
        }
        let delivered = deliveries(&m["delivered"], &plan.interface, last)?;
        let mem = Memory {
            last,
            cells: cells.clone(),
            timers,
            delivered,
        };
        if last == -1 {
            let initial = self.start(params)?;
            if mem.cells != initial.mem.cells || mem.timers != initial.mem.timers {
                return Err(invalid("initial_snapshot"));
            }
        }
        let seq = table(&r["seq"], Value::int)?;
        if seq
            .iter()
            .any(|(k, &v)| v < 0 || !plan.interface.inputs.contains_key(k))
        {
            return Err(invalid("snapshot_sequences"));
        }
        let events = r["queue"].list()?;
        if events.len() as u64 > self.0.limits.events as u64 {
            return Err(limit("events"));
        }
        let mut seen = Fields::new();
        let mut queue = VecDeque::new();
        for raw in events {
            let entry = raw.object(&["at", "seq", "source", "value"], &[])?;
            let event = Event {
                at: entry["at"].int()?,
                seq: entry["seq"].int()?,
                source: entry["source"].text()?.to_owned(),
                value: entry["value"].clone(),
            };
            plan.check_input(&event)
                .map_err(|_| invalid("snapshot_input"))?;
            if event.at <= last
                || event.at >= before
                || queue
                    .back()
                    .is_some_and(|prev| plan.order_key(prev) >= plan.order_key(&event))
                || seen
                    .insert(event.source.clone(), event.seq)
                    .is_some_and(|prev| prev >= event.seq)
            {
                return Err(invalid("snapshot_queue"));
            }
            queue.push_back(event);
        }
        if seen.iter().any(|(k, n)| seq.get(k) != Some(n)) || (last == -1 && seq != seen) {
            return Err(invalid("snapshot_sequences"));
        }
        let queue_bytes = queue.size() - 5;
        Ok(Instance {
            program: self.clone(),
            params: params.clone(),
            before,
            seq,
            queue,
            queue_bytes,
            mem,
        })
    }
}

fn deliveries(data: &Value, interface: &Interface, last: i64) -> Result<Fields<Vec<Delivery>>> {
    let mut result = Fields::new();
    for (receiver, entries) in data.fields()? {
        let view = interface
            .views
            .get(receiver)
            .ok_or_else(|| invalid("snapshot_receiver"))?;
        let mut ports = view.events.iter();
        let mut items = Vec::new();
        let mut time = None;
        for item in entries.list()? {
            let r = item.object(&["at", "name", "signal"], &[])?;
            let at = r["at"].int()?;
            let name = r["name"].text()?;
            if at < 0 || at > last || time.replace(at).is_some_and(|prev| prev != at) {
                return Err(invalid("delivery_time"));
            }
            let port = ports
                .find(|p| p.name == name)
                .ok_or_else(|| invalid("delivery_port"))?;
            let signal = &r["signal"];
            let s = signal.object(&["kind"], &["value", "code"])?;
            let signal = match s["kind"].text()? {
                "value"
                    if s.len() == 2 && s.get("value").is_some_and(|v| port.r#type.accepts(v)) =>
                {
                    Signal::Value(s["value"].clone())
                }
                "missing" if s.len() == 1 => Signal::Missing,
                "fault" if s.len() == 2 && s.contains_key("code") => {
                    Signal::Fault(match s["code"].text()? {
                        "fuel" => Fault::Fuel,
                        "arithmetic" => Fault::Arithmetic,
                        "schedule" => Fault::Schedule,
                        "bounds" => Fault::Bounds,
                        _ => return Err(invalid("delivery_fault")),
                    })
                }
                _ => return Err(invalid("delivery_signal")),
            };
            items.push(Delivery {
                at,
                name: name.into(),
                signal,
            });
        }
        if items.is_empty() {
            return Err(invalid("empty_delivery"));
        }
        result.insert(receiver.clone(), items);
    }
    Ok(result)
}
