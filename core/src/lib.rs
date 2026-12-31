//! RYNT v1. The host owns time, external effects and storage.
//! Programs are immutable; an instance consumes one complete logical time per step.
//!
//! ```
//! use rynt::{Event, Fields, Limits, Program, Step, Value};
//! # fn main() -> rynt::Result<()> {
//! let bytes = include_bytes!("../tests/fixtures/meter.rynt");
//! let p = Program::load(bytes, Limits { bytes: 1 << 20, events: 128, fuel: 100_000 })?;
//! let mut run = p.start(&Fields::new())?;
//! run.feed(1, &[Event { at: 0, source: "sample".into(), seq: 0, value: Value::I64(7) }])?;
//! assert_eq!(run.step()?, Step::Advanced(0));
//! assert_eq!(run.observe("meter")?.state["total"], Value::I64(7));
//! # Ok(()) }
//! ```
#![forbid(unsafe_code)]

#[cfg(feature = "bindings")]
#[doc(hidden)]
pub mod bindings;
mod codec;
#[cfg(feature = "dev")]
pub mod dev;
mod eval;
mod load;
mod probe;
mod runtime;
mod snapshot;

use std::collections::BTreeMap;
use std::fmt;

pub use runtime::{Instance, Program};

/// Exclusive upper time bound, also used to cancel a timer.
pub const END: i64 = i64::MAX;
pub type Fields<T> = BTreeMap<String, T>;
pub type Result<T> = std::result::Result<T, Error>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Code {
    Invalid,
    Unsupported,
    Denied,
    Conflict,
    Limit,
    Internal,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub code: String,
    pub path: Vec<String>,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error {
    pub code: Code,
    pub issues: Vec<Diagnostic>,
}

impl Error {
    fn new(code: Code, reason: &str) -> Self {
        Self {
            code,
            issues: vec![Diagnostic {
                code: reason.to_owned(),
                path: vec![],
                message: reason.replace('_', " "),
            }],
        }
    }

    fn at(mut self, part: impl ToString) -> Self {
        for issue in &mut self.issues {
            issue.path.insert(0, part.to_string());
        }
        self
    }
}

fn invalid(reason: &str) -> Error {
    Error::new(Code::Invalid, reason)
}
fn limit(reason: &str) -> Error {
    Error::new(Code::Limit, reason)
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}", self.code)?;
        for issue in &self.issues {
            write!(f, " {} {}", issue.path.join("."), issue.message)?;
        }
        Ok(())
    }
}
impl std::error::Error for Error {}

/// Host admission ceilings. These never change the fuel of an individual rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    pub bytes: i64,
    pub events: i64,
    pub fuel: i64,
}
impl Limits {
    fn check_bytes(self, size: u64) -> Result<()> {
        if size > self.bytes as u64 || size > isize::MAX as u64 {
            Err(limit("bytes"))
        } else {
            Ok(())
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shape {
    Bool,
    I64,
    F64,
    Text,
    Bytes,
    List(Box<Shape>),
    Record(Fields<Shape>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Bool(bool),
    I64(i64),
    F64(f64),
    Text(String),
    Bytes(Vec<u8>),
    List(Vec<Value>),
    Record(Fields<Value>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Input {
    pub r#type: Shape,
    pub phase: i64,
    pub priority: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Output {
    pub name: String,
    pub r#type: Shape,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct View {
    pub state: Fields<Shape>,
    pub events: Vec<Output>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Interface {
    pub params: Fields<Shape>,
    pub inputs: Fields<Input>,
    pub views: Fields<View>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    pub at: i64,
    pub source: String,
    pub seq: i64,
    pub value: Value,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// The batch at this time has been committed.
    Advanced(i64),
    /// No earlier complete batch. The next timer, if any, still needs input closure.
    Waiting { before: i64, next: Option<i64> },
    /// External input closed through END, with no more events or timers.
    End,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    Fuel,
    Arithmetic,
    Schedule,
    Bounds,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Signal {
    Value(Value),
    Missing,
    Fault(Fault),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Delivery {
    pub at: i64,
    pub name: String,
    pub signal: Signal,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Observation {
    pub state: Fields<Value>,
    /// Last nonempty delivery for this receiver. Dispatch only entries at the new step time.
    pub events: Vec<Delivery>,
}

#[cfg(test)]
mod tests;
