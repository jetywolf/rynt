use super::*;
use crate::codec::Blob;
use crate::dev::{diagnostics::*, *};
use crate::load::table;
use std::sync::{
    atomic::{AtomicU32, Ordering},
    Mutex, MutexGuard,
};

fn names(v: &Value) -> Result<Vec<String>> {
    v.list()?
        .iter()
        .map(|s| s.text().map(str::to_owned))
        .collect()
}
fn ids(v: &Value) -> Result<std::collections::BTreeSet<String>> {
    let list = names(v)?;
    let n = list.len();
    let set: std::collections::BTreeSet<_> = list.into_iter().collect();
    if set.len() != n {
        return Err(invalid("duplicate_id"));
    }
    Ok(set)
}

impl Wire for Verdict {
    fn put(&self, w: &mut Writer) {
        match self {
            Self::Yes => "yes",
            Self::No => "no",
            Self::Unknown => "unknown",
        }
        .put(w);
    }
}
impl Wire for Report {
    fn put(&self, w: &mut Writer) {
        record!(w,"issues"=>&self.issues,"verdict"=>&self.verdict);
    }
}
struct Approved<'a>(&'a [u8]);
impl Wire for Approved<'_> {
    fn put(&self, w: &mut Writer) {
        record!(w,"issues"=>&[] as &[Diagnostic],"revision"=>&Blob(self.0),"verdict"=>&Verdict::Yes);
    }
}
struct Read<'a>(&'a [u8], &'a Definition);
impl Wire for Read<'_> {
    fn put(&self, w: &mut Writer) {
        record!(w,"definition"=>self.1,"revision"=>&Blob(self.0));
    }
}

// One non-recycled document ID per loaded SDK, and a non-wrapping generation
// per head. Tokens only select an existing Rust Revision, never authorize one.
struct Cursor {
    generation: u64,
    revision: Revision,
}
pub struct Editor {
    doc: Document,
    bounds: Limits,
    id: u32,
    cursor: Mutex<Cursor>,
}
impl Editor {
    pub fn open(policy: &[u8], bounds: &[u8], saved: &[u8]) -> Result<Self> {
        static NEXT: AtomicU32 = AtomicU32::new(1);
        let bounds = limits(bounds)?;
        let policy = input(policy, bounds)?;
        let r = policy.object(&["writable", "protect"], &[])?;
        let policy = Policy {
            writable: match &r["writable"] {
                Value::Text(s) if s == "*" => Writable::All,
                v => Writable::Only(ids(v)?),
            },
            protect: ids(&r["protect"])?,
        };
        let doc = Document::open(&policy, bounds, (!saved.is_empty()).then_some(saved))?;
        let id = NEXT
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
            .map_err(|_| limit("document_ids"))?;
        let head = doc.read()?;
        bounds.check_bytes(codec::packed_size(&Read(&[0; 12], &head.definition)))?;
        let revision = head.revision;
        Ok(Self {
            doc,
            bounds,
            id,
            cursor: Mutex::new(Cursor {
                generation: 0,
                revision,
            }),
        })
    }
    fn token(&self, generation: u64) -> [u8; 12] {
        let mut token = [0; 12];
        token[..4].copy_from_slice(&self.id.to_le_bytes());
        token[4..].copy_from_slice(&generation.to_le_bytes());
        token
    }
    fn lock(&self) -> Result<MutexGuard<'_, Cursor>> {
        self.cursor
            .lock()
            .map_err(|_| Error::new(Code::Internal, "revision_lock"))
    }
    fn at(&self, base: &[u8]) -> Result<MutexGuard<'_, Cursor>> {
        let c = self.lock()?;
        if self.token(c.generation) != base {
            return Err(Error::new(Code::Conflict, "stale_revision"));
        }
        Ok(c)
    }
    pub fn read(&self) -> Result<Vec<u8>> {
        let c = self.lock()?;
        let head = self.doc.read()?;
        output(
            &Read(&self.token(c.generation), &head.definition),
            self.bounds,
        )
    }
    fn draft(&self, data: &[u8]) -> Result<Definition> {
        self.bounds.check_bytes(data.len() as u64)?;
        let draft = Definition::from_value(&codec::unpack_source(data)?)?;
        // Avoid admitting a head which cannot be read back under these limits.
        self.bounds
            .check_bytes(codec::packed_size(&Read(&[0; 12], &draft)))?;
        Ok(draft)
    }
    pub fn check(&self, base: &[u8], next: &[u8]) -> Result<Vec<u8>> {
        let c = self.at(base)?;
        output(
            &self.doc.check(&c.revision, &self.draft(next)?)?,
            self.bounds,
        )
    }
    pub fn commit(&self, base: &[u8], next: &[u8]) -> Result<Vec<u8>> {
        let mut c = self.at(base)?;
        let generation = c
            .generation
            .checked_add(1)
            .ok_or_else(|| limit("revision_ids"))?;
        // Prepare the only mutating success reply before publishing a head.
        let reply = output(&Approved(&self.token(generation)), self.bounds)?;
        let result = self.doc.commit(&c.revision, &self.draft(next)?)?;
        if let Some(revision) = result.revision {
            *c = Cursor {
                generation,
                revision,
            };
            Ok(reply)
        } else {
            output(
                &Report {
                    verdict: result.verdict,
                    issues: result.issues,
                },
                self.bounds,
            )
        }
    }
    pub fn build(&self, base: &[u8]) -> Result<Vec<u8>> {
        self.doc.build(&self.at(base)?.revision)
    }
    pub fn save(&self, base: &[u8]) -> Result<Vec<u8>> {
        self.doc.save(&self.at(base)?.revision)
    }
    pub fn coverage(&self, base: &[u8], id: &[u8], required: &[u8]) -> Result<Vec<u8>> {
        let c = self.at(base)?;
        let required = table(&input(required, self.bounds)?, |v| {
            v.text().map(str::to_owned)
        })?;
        let report = check_coverage(
            &self.doc,
            &c.revision,
            receiver(id, self.bounds)?,
            &required,
        )?;
        output(&report, self.bounds)
    }
    pub fn replay(
        &self,
        base: &[u8],
        run: &Instance,
        scope: &[u8],
        budget: &[u8],
    ) -> Result<Vec<u8>> {
        let c = self.at(base)?;
        let scope = ids(&input(scope, self.bounds)?)?;
        let v = input(budget, self.bounds)?;
        let r = v.object(&["bytes", "facts"], &[])?;
        let count = |key: &str| -> Result<usize> {
            let n = r[key].int()?;
            if n <= 0 {
                return Err(invalid("trace_limits"));
            }
            usize::try_from(n).map_err(|_| limit("trace_limits"))
        };
        let budget = TraceLimits {
            bytes: count("bytes")?,
            facts: count("facts")?,
        };
        let inspector = Inspector::authorize(&self.doc, &c.revision, scope, budget)?;
        match inspector.replay(run)? {
            None => Ok(vec![0]),
            Some(trace) => output(&Replay(base, &trace), self.bounds),
        }
    }
}

struct Replay<'a>(&'a [u8], &'a Trace);
impl Wire for Replay<'_> {
    fn put(&self, w: &mut Writer) {
        record!(w,"at"=>&self.1.at,"facts"=>self.1.facts(),"revision"=>&Blob(self.0),"truncated"=>&Value::Bool(self.1.truncated));
    }
}
impl Wire for Outcome {
    fn put(&self, w: &mut Writer) {
        let kind = match self {
            Self::NotTriggered => "not_triggered",
            Self::GuardFalse => "guard_false",
            Self::UpstreamSilent => "upstream_silent",
            Self::Value => "value",
            Self::Missing => "missing",
            Self::Bool(b) => return record!(w,"kind"=>"bool","value"=>&Value::Bool(*b)),
            Self::Fault(f) => return Signal::Fault(*f).put(w),
        };
        record!(w,"kind"=>kind);
    }
}
impl Wire for Fact {
    fn put(&self, w: &mut Writer) {
        let indices: Vec<_> = self.iterations.iter().map(|n| *n as i64).collect();
        record!(w,"detail"=>&self.kind,"iterations"=>&indices,"path"=>&self.path);
    }
}
impl Wire for FactKind {
    fn put(&self, w: &mut Writer) {
        use FactKind::*;
        match self {
            Wake(e) | Event(e) => {
                let kind = if matches!(self, Wake(_)) {
                    "wake"
                } else {
                    "event"
                };
                record!(w,"kind"=>kind,"seq"=>&e.seq,"source"=>&e.source,"timer"=>&Value::Bool(e.timer));
            }
            Parameter(id) => record!(w,"id"=>id,"kind"=>"parameter"),
            Old(id) => record!(w,"id"=>id,"kind"=>"old"),
            Output(id) => record!(w,"id"=>id,"kind"=>"output"),
            Guard(b) => record!(w,"kind"=>"guard","value"=>&Value::Bool(*b)),
            Branch(b) => record!(w,"kind"=>"branch","value"=>&Value::Bool(*b)),
            ListIndex(i) => record!(w,"index"=>i,"kind"=>"list_index"),
            End { outcome, via } => {
                w.prefix(8, 2 + usize::from(via.is_some()));
                w.entry("kind", "end");
                w.entry("outcome", outcome);
                if let Some(id) = via {
                    w.entry("via", id);
                }
            }
            Cell { writer, written } => {
                record!(w,"kind"=>"cell","writer"=>writer,"written"=>&Value::Bool(*written))
            }
            Timer { writer, change } => {
                let change = match change {
                    TimerChange::Held => "held",
                    TimerChange::Expired => "expired",
                    TimerChange::Cancelled => "cancelled",
                    TimerChange::Armed => "armed",
                };
                w.prefix(8, 2 + usize::from(writer.is_some()));
                w.entry("change", change);
                w.entry("kind", "timer");
                if let Some(id) = writer {
                    w.entry("writer", id);
                }
            }
            EventList => record!(w,"kind"=>"event_list"),
            Now => record!(w,"kind"=>"now"),
            Accumulator => record!(w,"kind"=>"accumulator"),
            Item => record!(w,"kind"=>"item"),
            ZeroDivisor => record!(w,"kind"=>"zero_divisor"),
        }
    }
}
