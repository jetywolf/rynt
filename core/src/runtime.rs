use crate::codec::{self, Wire};
use crate::eval::Batch;
use crate::load::{matches_fields, Initial, Plan};
use crate::probe::Probe;
use crate::*;
use std::{collections::VecDeque, sync::Arc};

/// Immutable, shareable executable. Loaded bytes are owned by the program.
#[derive(Clone)]
pub struct Program(pub(crate) Arc<Loaded>);

pub(crate) struct Loaded {
    pub plan: Plan,
    pub packet: Vec<u8>,
    pub limits: Limits,
}

#[derive(Clone)]
pub(crate) struct Memory {
    pub last: i64,
    pub cells: Fields<Value>,
    pub timers: Fields<i64>,
    pub delivered: Fields<Vec<Delivery>>,
}

/// A single run. All changes require exclusive access.
pub struct Instance {
    pub(crate) program: Program,
    pub(crate) params: Fields<Value>,
    pub(crate) before: i64,
    pub(crate) seq: Fields<i64>,
    pub(crate) queue: VecDeque<Event>,
    pub(crate) queue_bytes: u64,
    pub(crate) mem: Memory,
}

// Keep private state, program data and hidden deliveries out of host logs.
impl fmt::Debug for Program {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Program").finish_non_exhaustive()
    }
}

impl fmt::Debug for Instance {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Instance").finish_non_exhaustive()
    }
}

fn normalize(v: &mut Value) {
    match v {
        Value::F64(x) if *x == 0.0 => *x = 0.0,
        Value::List(xs) => xs.iter_mut().for_each(normalize),
        Value::Record(fs) => fs.values_mut().for_each(normalize),
        _ => {}
    }
}

impl Program {
    /// Load a v1 runtime packet. The host must separately establish its provenance.
    pub fn load(packet: &[u8], limits: Limits) -> Result<Self> {
        if limits.bytes <= 0 || limits.events <= 0 || limits.fuel <= 0 {
            return Err(invalid("positive_limits_required"));
        }
        // The exact program is embedded as one v1 byte string in snapshots.
        if packet.len() > u32::MAX as usize {
            return Err(limit("packet_length"));
        }
        let body = codec::decode(packet, 2, limits)?;
        let plan = Plan::compile(&body, limits)?;
        Ok(Self(Arc::new(Loaded {
            plan,
            limits,
            packet: packet.to_vec(),
        })))
    }

    /// Returns only the public input and receiver schemas.
    pub fn describe(&self) -> Result<Interface> {
        Ok(self.0.plan.interface.clone())
    }

    /// Create a new run at the boundary before logical time zero.
    pub fn start(&self, params: &Fields<Value>) -> Result<Instance> {
        let plan = &self.0.plan;
        if !matches_fields(&plan.interface.params, params) {
            return Err(invalid("parameters"));
        }
        self.0.limits.check_bytes(params.size())?;
        let mut params = params.clone();
        params.values_mut().for_each(normalize);
        let mut cells = Fields::new();
        let mut total = 0;
        for (k, c) in &plan.cells {
            let v = match &c.initial {
                Initial::Const(v) => v,
                Initial::Param(name) => &params[name],
            };
            total += v.size();
            self.0.limits.check_bytes(total)?;
            cells.insert(k.clone(), v.clone());
        }
        let timers = plan
            .timers
            .iter()
            .map(|(k, t)| (k.clone(), t.first))
            .collect();
        let mem = Memory {
            last: -1,
            cells,
            timers,
            delivered: Fields::new(),
        };
        let run = Instance {
            program: self.clone(),
            params,
            before: 0,
            seq: Fields::new(),
            queue: VecDeque::new(),
            queue_bytes: 0,
            mem,
        };
        self.0.limits.check_bytes(run.snapshot_size())?;
        Ok(run)
    }
}

impl Plan {
    pub(crate) fn check_input(&self, e: &Event) -> Result<()> {
        let Some(input) = self.interface.inputs.get(&e.source) else {
            if self.timers.contains_key(&e.source) {
                return Err(Error::new(Code::Denied, "reserved_timer"));
            }
            return Err(invalid("unknown_source"));
        };
        if !input.r#type.accepts(&e.value) {
            return Err(invalid("payload_type"));
        }
        if e.seq < 0 || !(0..END).contains(&e.at) {
            return Err(invalid("event_key"));
        }
        Ok(())
    }
}

impl Instance {
    /// Atomically append *all* external inputs in [previous_before, before).
    pub fn feed(&mut self, before: i64, events: &[Event]) -> Result<()> {
        if before <= self.before {
            return Err(invalid("closed_interval"));
        }
        let loaded = &self.program.0;
        let count = self.queue.len() as u64 + events.len() as u64;
        if count > loaded.limits.events as u64 || count > u32::MAX as u64 {
            return Err(limit("events"));
        }
        for (i, e) in events.iter().enumerate() {
            if e.at < self.before || e.at >= before {
                return Err(invalid("event_interval").at(i));
            }
            loaded.plan.check_input(e).map_err(|err| err.at(i))?;
        }
        let size = events.size();
        loaded.limits.check_bytes(size)?;
        let mut chunk = events.to_vec();
        chunk.sort_unstable_by(|a, b| loaded.plan.order_key(a).cmp(&loaded.plan.order_key(b)));
        let mut seq = self.seq.clone();
        for e in &mut chunk {
            if seq
                .insert(e.source.clone(), e.seq)
                .is_some_and(|old| old >= e.seq)
            {
                return Err(invalid("source_sequence").at(&e.source));
            }
            normalize(&mut e.value);
        }
        let extra = size - 5; // list prefix is already present in the snapshot
        loaded
            .limits
            .check_bytes(self.snapshot_size() - self.seq.size() + seq.size() + extra)?;
        self.queue
            .try_reserve(chunk.len())
            .map_err(|_| limit("events"))?;
        self.queue.extend(chunk);
        self.queue_bytes += extra;
        self.seq = seq;
        self.before = before;
        Ok(())
    }

    /// Advance exactly the earliest closed batch, or wait without consuming anything.
    pub fn step(&mut self) -> Result<Step> {
        self.step_with(&mut ())
    }

    pub(crate) fn step_with(&mut self, probe: &mut impl Probe) -> Result<Step> {
        let Loaded { plan, limits, .. } = self.program.0.as_ref();
        let timer = self.mem.timers.values().copied().min().unwrap_or(END);
        let at = timer.min(self.queue.front().map_or(END, |e| e.at));
        if at >= self.before {
            return Ok(if self.before == END {
                Step::End
            } else {
                Step::Waiting {
                    before: self.before,
                    next: (at != END).then_some(at),
                }
            });
        }

        let mut events: Vec<_> = self
            .queue
            .iter()
            .take_while(|e| e.at == at)
            .cloned()
            .collect();
        let consumed = events.len();
        let bytes = events.iter().map(Wire::size).sum::<u64>();
        for (name, &time) in &self.mem.timers {
            if time == at {
                events.push(Event {
                    at,
                    source: name.clone(),
                    seq: at,
                    value: Value::I64(at),
                });
            }
        }
        if timer == at {
            events.sort_unstable_by(|a, b| plan.order_key(a).cmp(&plan.order_key(b)));
        }
        probe.batch(at, &events);
        let mut outputs = Fields::new();
        for (name, rule) in &plan.rules {
            let batch = Batch {
                at,
                events: &events,
                params: &self.params,
                old: &self.mem.cells,
                outputs: &outputs,
            };
            probe.begin(name, rule, &events);
            let result = rule.run(&batch, probe);
            probe.end(result.as_ref());
            if let Some(pulse) = result {
                outputs.insert(name.clone(), pulse);
            }
        }
        let mut next = self.mem.clone();
        next.last = at;
        let success = |writer: &Option<String>| match outputs.get(writer.as_ref()?)? {
            Signal::Value(v) => Some(v),
            _ => None,
        };
        for (name, t) in &plan.timers {
            let update = success(&t.write);
            probe.timer(name, t.write.as_deref(), next.timers[name] == at, update);
            if let Some(Value::I64(deadline)) = update {
                next.timers.insert(name.clone(), *deadline);
            } else if next.timers[name] == at {
                next.timers.insert(name.clone(), END);
            }
        }
        // A single large output can fan out to many cells and receivers.
        // Bound the copies incrementally, then check the full snapshot below.
        let mut copied = 0;
        for (name, cell) in &plan.cells {
            let proposal = success(&cell.write);
            if let Some(writer) = &cell.write {
                probe.cell(name, writer, proposal.is_some());
            }
            if let Some(v) = proposal {
                copied += v.size();
                limits.check_bytes(copied)?;
                next.cells.insert(name.clone(), v.clone());
            }
        }
        for (receiver, view) in &plan.views {
            let mut deliveries = Vec::new();
            for (name, rule) in &view.events {
                if let Some(signal) = outputs.get(rule) {
                    copied += signal.size();
                    limits.check_bytes(copied)?;
                    deliveries.push(Delivery {
                        at,
                        name: name.clone(),
                        signal: signal.clone(),
                    });
                }
            }
            if !deliveries.is_empty() {
                next.delivered.insert(receiver.clone(), deliveries);
            }
        }

        // All fallible checks precede the single commit, including snapshot capacity.
        limits.check_bytes(self.snapshot_size() - self.mem.size() - bytes + next.size())?;
        self.mem = next;
        self.queue.drain(..consumed);
        self.queue_bytes -= bytes;
        Ok(Step::Advanced(at))
    }

    /// Read a receiver's persistent projection and most recent nonempty delivery.
    pub fn observe(&self, receiver: &str) -> Result<Observation> {
        let loaded = &self.program.0;
        let view = loaded
            .plan
            .views
            .get(receiver)
            .ok_or_else(|| Error::new(Code::Denied, "receiver"))?;
        let mut state = Fields::new();
        let mut size = 0;
        for (name, key) in &view.state {
            let v = &self.mem.cells[key];
            size += v.size();
            loaded.limits.check_bytes(size)?;
            state.insert(name.clone(), v.clone());
        }
        let observation = Observation {
            state,
            events: self
                .mem
                .delivered
                .get(receiver)
                .cloned()
                .unwrap_or_default(),
        };
        loaded.limits.check_bytes(observation.size())?;
        Ok(observation)
    }

    /// Independent value copy. No device or permission is inherited.
    pub fn fork(&self) -> Result<Self> {
        Ok(Self {
            program: self.program.clone(),
            params: self.params.clone(),
            before: self.before,
            seq: self.seq.clone(),
            queue: self.queue.clone(),
            queue_bytes: self.queue_bytes,
            mem: self.mem.clone(),
        })
    }
}
