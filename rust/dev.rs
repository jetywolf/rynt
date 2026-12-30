//! Optional editor bindings. Only the trusted host should hold a Document.
//! The accepted v1 records are documented in types/dev.d.ts and types/diagnostics.d.ts.
use crate::{
    abi, issues, owner, record, Code, Diagnostic, Error, Instance, Limits, Result, Slice, Value,
};

owner!(Document, rynt_v1_document_drop);
// SAFETY: v1 explicitly synchronizes concurrent calls on a document.
unsafe impl Sync for Document {}

/// Opaque, process-local identity. Reopening a document creates a different identity.
#[derive(Clone, PartialEq, Eq)]
pub struct Revision(Vec<u8>);
impl std::fmt::Debug for Revision {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Revision(..)")
    }
}
impl Revision {
    fn parse(value: &Value) -> Result<Self> {
        match value {
            Value::Bytes(b) if !b.is_empty() => Ok(Self(b.clone())),
            _ => Err(Error::protocol()),
        }
    }
    fn raw(&self) -> Slice {
        Slice::borrow(&self.0)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Head {
    pub revision: Revision,
    pub definition: Value,
}
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Verdict {
    Yes,
    No,
    Unknown,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub verdict: Verdict,
    pub issues: Vec<Diagnostic>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Commit {
    pub verdict: Verdict,
    pub issues: Vec<Diagnostic>,
    pub revision: Option<Revision>,
}

impl Report {
    fn parse(r: &Value) -> Result<Self> {
        let verdict = match r.get("verdict")?.text()? {
            "yes" => Verdict::Yes,
            "no" => Verdict::No,
            "unknown" => Verdict::Unknown,
            _ => return Err(Error::protocol()),
        };
        Ok(Self {
            verdict,
            issues: issues(r.get("issues")?)?,
        })
    }
}

/// All calls are synchronous. The SDK borrows the encoded buffers only for
/// the duration of the call. Returned revisions own a copy of their bytes.
impl Document {
    pub fn open(policy: &Value, limits: Limits, saved: Option<&[u8]>) -> Result<Self> {
        if matches!(saved, Some([])) {
            return Err(Error::local(Code::Invalid, "empty_archive"));
        }
        let cfg = limits.packed()?;
        let policy = policy.packed()?;
        abi::create(|out, r| unsafe {
            abi::rynt_v1_open(
                Slice::borrow(&policy),
                Slice::borrow(&cfg),
                Slice::borrow(saved.unwrap_or_default()),
                out,
                r,
            )
        })
        .map(Self)
    }
    pub fn read(&self) -> Result<Head> {
        let v = abi::value(|r| unsafe { abi::rynt_v1_read(self.0.as_ptr(), r) })?;
        Ok(Head {
            revision: Revision::parse(v.get("revision")?)?,
            definition: v.get("definition")?.clone(),
        })
    }
    pub fn check(&self, base: &Revision, draft: &Value) -> Result<Report> {
        let d = draft.packed()?;
        let v = abi::value(|r| unsafe {
            abi::rynt_v1_check(self.0.as_ptr(), base.raw(), Slice::borrow(&d), r)
        })?;
        Report::parse(&v)
    }
    pub fn commit(&self, base: &Revision, draft: &Value) -> Result<Commit> {
        let d = draft.packed()?;
        let v = abi::value(|r| unsafe {
            abi::rynt_v1_commit(self.0.as_ptr(), base.raw(), Slice::borrow(&d), r)
        })?;
        let Report { verdict, issues } = Report::parse(&v)?;
        let revision = v.field("revision").map(Revision::parse).transpose()?;
        if revision.is_some() != (verdict == Verdict::Yes) {
            return Err(Error::protocol());
        }
        Ok(Commit {
            verdict,
            issues,
            revision,
        })
    }
    pub fn build(&self, revision: &Revision) -> Result<Vec<u8>> {
        abi::bytes(|r| unsafe { abi::rynt_v1_build(self.0.as_ptr(), revision.raw(), r) })
    }
    pub fn save(&self, revision: &Revision) -> Result<Vec<u8>> {
        abi::bytes(|r| unsafe { abi::rynt_v1_save(self.0.as_ptr(), revision.raw(), r) })
    }
}

pub mod diagnostics {
    use super::*;
    #[derive(Debug, Copy, Clone)]
    pub struct TraceLimits {
        pub bytes: i64,
        pub facts: i64,
    }
    #[derive(Debug, Clone, PartialEq)]
    pub struct Fact {
        pub path: Vec<String>,
        pub iterations: Vec<i64>,
        pub detail: Value,
    }
    #[derive(Debug, Clone, PartialEq)]
    pub struct Trace {
        pub revision: Revision,
        pub at: i64,
        pub truncated: bool,
        pub facts: Vec<Fact>,
    }

    /// Check the required event-to-writer bindings on one receiver.
    pub fn check_coverage(
        doc: &Document,
        revision: &Revision,
        receiver: &str,
        required: &Value,
    ) -> Result<Report> {
        let data = required.packed()?;
        let v = abi::value(|r| unsafe {
            abi::rynt_v1_check_coverage(
                doc.0.as_ptr(),
                revision.raw(),
                Slice::borrow(receiver.as_bytes()),
                Slice::borrow(&data),
                r,
            )
        })?;
        Report::parse(&v)
    }
    /// Authorize and replay the next batch without advancing the live instance.
    /// None also covers a batch outside the authorized scope.
    pub fn replay(
        doc: &Document,
        revision: &Revision,
        before: &Instance,
        scope: &[&str],
        limits: TraceLimits,
    ) -> Result<Option<Trace>> {
        let ids = Value::List(scope.iter().map(|s| Value::from(*s)).collect()).packed()?;
        let budget = record!["bytes"=>limits.bytes,"facts"=>limits.facts].packed()?;
        let v = abi::value(|r| unsafe {
            abi::rynt_v1_replay(
                doc.0.as_ptr(),
                revision.raw(),
                before.0.as_ptr(),
                Slice::borrow(&ids),
                Slice::borrow(&budget),
                r,
            )
        })?;
        if v == Value::Null {
            return Ok(None);
        }
        let who = Revision::parse(v.get("revision")?)?;
        if &who != revision {
            return Err(Error::protocol());
        }
        let Value::Bool(truncated) = v.get("truncated")? else {
            return Err(Error::protocol());
        };
        let facts = v
            .get("facts")?
            .items()?
            .iter()
            .map(|f| {
                Ok(Fact {
                    path: f.get("path")?.strings()?,
                    iterations: f
                        .get("iterations")?
                        .items()?
                        .iter()
                        .map(Value::integer)
                        .collect::<Result<_>>()?,
                    detail: f.get("detail")?.clone(),
                })
            })
            .collect::<Result<_>>()?;
        Ok(Some(Trace {
            revision: who,
            at: v.get("at")?.integer()?,
            truncated: *truncated,
            facts,
        }))
    }
}
