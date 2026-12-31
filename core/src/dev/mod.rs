//! Optional development host. Enable Cargo feature `dev`.
//!
//! The trusted host controls the first commit, policy and provenance of saved
//! bytes. Untrusted tools receive a copy of a Definition and propose edits.
//! Only the runtime projection produced by [Document::build] ships to a run.
mod definition;
pub mod diagnostics;
mod verify;

use crate::{
    codec::{self, record, Blob, Wire, Writer},
    *,
};
pub use definition::{Cell, Definition, Expr, Port, Rule, Timer, View};
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, MutexGuard};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Writable {
    All,
    Only(BTreeSet<String>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Policy {
    pub writable: Writable,
    pub protect: BTreeSet<String>,
}
impl Policy {
    pub fn unrestricted() -> Self {
        Self {
            writable: Writable::All,
            protect: BTreeSet::new(),
        }
    }
    fn permits(&self, id: &str) -> bool {
        match &self.writable {
            Writable::All => true,
            Writable::Only(ids) => ids.contains(id),
        }
    }
    fn value(&self) -> Value {
        let names =
            |ids: &BTreeSet<String>| Value::List(ids.iter().cloned().map(Value::Text).collect());
        Value::Record(Fields::from([
            ("protect".into(), names(&self.protect)),
            (
                "writable".into(),
                match &self.writable {
                    Writable::All => Value::Text("*".into()),
                    Writable::Only(ids) => names(ids),
                },
            ),
        ]))
    }
}

/// Identity, not a user-supplied integer or a hash. A live token keeps its
/// allocation alive, including when contents change back to an earlier value.
#[derive(Clone, Debug)]
pub struct Revision(Arc<()>);
impl PartialEq for Revision {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}
impl Eq for Revision {}

#[derive(Clone, Debug, PartialEq)]
pub struct Head {
    pub revision: Revision,
    pub definition: Definition,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Yes,
    No,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    pub verdict: Verdict,
    pub issues: Vec<Diagnostic>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Commit {
    pub verdict: Verdict,
    pub issues: Vec<Diagnostic>,
    /// Present only for a successful commit.
    pub revision: Option<Revision>,
}

struct Checked {
    definition: Definition,
    program: Program,
}
impl Checked {
    fn recover(bytes: &[u8], limits: Limits) -> Result<Self> {
        let program = Program::load(bytes, limits)?;
        let definition = Definition::recover(&program)?;
        Ok(Self {
            definition,
            program,
        })
    }
}

struct Root {
    revision: Revision,
    current: Option<Checked>,
    // Absent until the first change from the approved initial definition.
    anchor: Option<Program>,
}
impl Root {
    fn new(current: Option<Checked>, anchor: Option<Program>) -> Self {
        Self {
            revision: Revision(Arc::new(())),
            current,
            anchor,
        }
    }
    fn packet(&self) -> &[u8] {
        self.current
            .as_ref()
            .map_or(&[], |c| c.program.0.packet.as_slice())
    }
}

struct Archive<'a> {
    root: &'a Root,
    policy: Value,
}
impl Wire for Archive<'_> {
    fn put(&self, w: &mut Writer) {
        let anchor = self
            .root
            .anchor
            .as_ref()
            .map_or(&[][..], |p| p.0.packet.as_slice());
        record!(w, "anchor" => &Blob(anchor), "policy" => &self.policy, "program" => &Blob(self.root.packet()));
    }
}

/// One synchronized edit head. File transactions and external authorization
/// are owned by the host. A check never grants a transferable approval.
pub struct Document {
    policy: Policy,
    limits: Limits,
    root: Mutex<Arc<Root>>,
}

impl std::fmt::Debug for Document {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Document").finish_non_exhaustive()
    }
}

impl Document {
    /// Create an empty document, or reopen an authenticated host archive under
    /// exactly its original policy. A reopened document has a fresh identity.
    pub fn open(policy: &Policy, limits: Limits, saved: Option<&[u8]>) -> Result<Self> {
        if limits.bytes <= 0 || limits.events <= 0 || limits.fuel <= 0 {
            return Err(invalid("positive_limits_required"));
        }
        if policy.protect.iter().any(|k| !codec::id(k))
            || matches!(&policy.writable,Writable::Only(ids) if ids.iter().any(|k|!codec::id(k)))
        {
            return Err(invalid("policy_identifier"));
        }
        limits.check_bytes(policy.value().size())?;
        let root = if let Some(saved) = saved {
            let data = codec::decode(saved, 1, limits)?;
            let r = data.object(&["anchor", "policy", "program"], &[])?;
            if r["policy"] != policy.value() {
                return Err(Error::new(Code::Denied, "policy_mismatch"));
            }
            let (Value::Bytes(anchor), Value::Bytes(bytes)) = (&r["anchor"], &r["program"]) else {
                return Err(invalid("archive_packets"));
            };
            if bytes.is_empty() {
                if !anchor.is_empty() {
                    return Err(invalid("missing_head"));
                }
                Root::new(None, None)
            } else {
                let current = Checked::recover(bytes, limits)?;
                let first = if anchor.is_empty() {
                    None
                } else {
                    Some(Checked::recover(anchor, limits)?)
                };
                if let Some(initial) = &first {
                    verify::review(policy, None, &initial.definition, &initial.program)
                        .map_err(rejected_archive)?;
                }
                verify::review(
                    policy,
                    first.as_ref(),
                    &current.definition,
                    &current.program,
                )
                .map_err(rejected_archive)?;
                Root::new(Some(current), first.map(|v| v.program))
            }
        } else {
            Root::new(None, None)
        };
        Ok(Self {
            policy: policy.clone(),
            limits,
            root: Mutex::new(Arc::new(root)),
        })
    }

    fn current(&self) -> Result<MutexGuard<'_, Arc<Root>>> {
        self.root
            .lock()
            .map_err(|_| Error::new(Code::Internal, "document_lock"))
    }
    fn at(&self, revision: &Revision) -> Result<MutexGuard<'_, Arc<Root>>> {
        let head = self.current()?;
        if &head.revision != revision {
            return Err(Error::new(Code::Conflict, "stale_revision"));
        }
        Ok(head)
    }

    /// Return an owned draft from one immutable revision.
    pub fn read(&self) -> Result<Head> {
        let root = self.current()?.clone();
        Ok(Head {
            revision: root.revision.clone(),
            definition: root
                .current
                .as_ref()
                .map(|c| c.definition.clone())
                .unwrap_or_default(),
        })
    }

    fn evaluate(&self, base: &Revision, next: &Definition) -> Result<(Report, Option<Root>)> {
        let root = self.at(base)?.clone();
        // Validate the exact packet, not just the caller's editable description.
        let prepare = || -> Result<Program> {
            next.validate_source()?;
            let bytes = codec::encode(2, next, self.limits)?;
            Program::load(&bytes, self.limits)
        };
        let program = match prepare() {
            Ok(p) => p,
            Err(e) if e.code == Code::Invalid => {
                return Ok((
                    Report {
                        verdict: Verdict::No,
                        issues: e.issues,
                    },
                    None,
                ))
            }
            Err(e) => return Err(e),
        };
        if let Err(report) = verify::review(&self.policy, root.current.as_ref(), next, &program) {
            return Ok((report, None));
        }
        let anchor = root
            .anchor
            .as_ref()
            .or_else(|| root.current.as_ref().map(|c| &c.program))
            .filter(|p| p.0.packet != program.0.packet)
            .cloned();
        let candidate = Root::new(
            Some(Checked {
                definition: next.clone(),
                program,
            }),
            anchor,
        );
        Ok((
            Report {
                verdict: Verdict::Yes,
                issues: vec![],
            },
            Some(candidate),
        ))
    }

    /// Dry run against this exact head. A stale revision is a call conflict.
    pub fn check(&self, base: &Revision, next: &Definition) -> Result<Report> {
        let (report, _) = self.evaluate(base, next)?;
        drop(self.at(base)?);
        Ok(report)
    }

    /// Recompute all checks. Publish only if the same head is still current.
    pub fn commit(&self, base: &Revision, next: &Definition) -> Result<Commit> {
        let (report, candidate) = self.evaluate(base, next)?;
        let mut current = self.at(base)?;
        let revision = candidate.map(|root| {
            let revision = root.revision.clone();
            *current = Arc::new(root);
            revision
        });
        Ok(Commit {
            verdict: report.verdict,
            issues: report.issues,
            revision,
        })
    }

    /// Return the exact runtime packet admitted for this revision.
    pub fn build(&self, base: &Revision) -> Result<Vec<u8>> {
        let root = self.at(base)?.clone();
        if root.current.is_none() {
            return Err(Error::new(Code::Denied, "unapproved_document"));
        }
        Ok(root.packet().to_vec())
    }

    /// Store the current approved projection, original baseline and policy.
    /// No revision token, mutex or file path crosses this boundary.
    pub fn save(&self, base: &Revision) -> Result<Vec<u8>> {
        let root = self.at(base)?.clone();
        codec::encode(
            1,
            &Archive {
                root: &root,
                policy: self.policy.value(),
            },
            self.limits,
        )
    }
}

fn rejected_archive(report: Report) -> Error {
    Error {
        code: Code::Denied,
        issues: report.issues,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reopen_checks_the_baseline_even_with_a_valid_checksum() {
        let saved = include_bytes!("../../tests/fixtures/editor.document");
        let limits = Limits {
            bytes: 1 << 20,
            events: 1024,
            fuel: 100_000,
        };
        let policy = Policy {
            writable: Writable::Only(
                ["sum", "accumulate", "marker", "pulse"]
                    .map(String::from)
                    .into(),
            ),
            protect: ["audit".into()].into(),
        };
        let doc = Document::open(&policy, limits, Some(saved)).unwrap();
        let mut proposed = doc.read().unwrap().definition;
        proposed.cells.get_mut("marker").unwrap().initial = Expr::int(44);
        let bad_packet = codec::encode(2, &proposed, limits).unwrap();
        Program::load(&bad_packet, limits).unwrap(); // structurally valid
        let mut archive = codec::decode(saved, 1, limits).unwrap();
        let Value::Record(body) = &mut archive else {
            unreachable!()
        };
        body.insert("program".into(), Value::Bytes(bad_packet));
        let repacked = codec::encode(1, &archive, limits).unwrap();
        let err = Document::open(&policy, limits, Some(&repacked)).unwrap_err();
        assert_eq!(err.code, Code::Denied);
        assert_eq!(err.issues[0].code, "protected_initial");
    }
}
