//! Rust ownership and public data conversion for the prebuilt RYNT C ABI.
//! Set RYNT_SDK_DIR to the unpacked native SDK before invoking Cargo.
//! Enable feature `dev` only with the development binary.
#![deny(unsafe_op_in_unsafe_fn)]

mod abi;
#[cfg(feature = "dev")]
pub mod dev;
mod wire;
use abi::Slice;
pub use wire::{Fields, Value};

pub type Result<T> = std::result::Result<T, Error>;
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Code {
    Invalid,
    Unsupported,
    Denied,
    Conflict,
    Limit,
    Internal,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub code: String,
    pub path: Vec<String>,
    pub message: String,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    pub code: Code,
    pub issues: Vec<Diagnostic>,
}
impl Error {
    fn local(code: Code, name: &str) -> Self {
        Self {
            code,
            issues: vec![Diagnostic {
                code: name.to_owned(),
                path: vec![],
                message: name.replace('_', " "),
            }],
        }
    }
    fn protocol() -> Self {
        Self::local(Code::Internal, "unexpected_abi_reply")
    }
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}", self.code)?;
        for d in &self.issues {
            write!(f, " {} {}", d.path.join("."), d.message)?;
        }
        Ok(())
    }
}
impl std::error::Error for Error {}
fn issues(list: &Value) -> Result<Vec<Diagnostic>> {
    list.items()?
        .iter()
        .map(|d| {
            Ok(Diagnostic {
                code: d.get("code")?.text()?.into(),
                path: d.get("path")?.strings()?,
                message: d.get("message")?.text()?.into(),
            })
        })
        .collect()
}

pub const END: i64 = i64::MAX;
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub struct Limits {
    pub bytes: i64,
    pub events: i64,
    pub fuel: i64,
}
impl Limits {
    fn packed(self) -> Result<Vec<u8>> {
        record!["bytes"=>self.bytes,"events"=>self.events,"fuel"=>self.fuel].packed()
    }
}
#[derive(Debug, Clone, PartialEq)]
pub struct Event {
    pub at: i64,
    pub source: String,
    pub seq: i64,
    pub value: Value,
}
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Step {
    Advanced(i64),
    Waiting { before: i64, next: Option<i64> },
    End,
}
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Fault {
    Fuel,
    Arithmetic,
    Bounds,
    Schedule,
}
#[derive(Debug, Clone, PartialEq)]
pub enum Signal {
    Value(Value),
    Missing,
    Fault(Fault),
}
#[derive(Debug, Clone, PartialEq)]
pub struct Delivery {
    pub at: i64,
    pub name: String,
    pub signal: Signal,
}
#[derive(Debug, Clone, PartialEq)]
pub struct Observation {
    pub state: Fields,
    pub events: Vec<Delivery>,
}

impl Signal {
    fn parse(v: &Value) -> Result<Self> {
        Ok(match v.get("kind")?.text()? {
            "value" => Self::Value(v.get("value")?.clone()),
            "missing" => Self::Missing,
            "fault" => Self::Fault(match v.get("code")?.text()? {
                "fuel" => Fault::Fuel,
                "arithmetic" => Fault::Arithmetic,
                "bounds" => Fault::Bounds,
                "schedule" => Fault::Schedule,
                _ => return Err(Error::protocol()),
            }),
            _ => return Err(Error::protocol()),
        })
    }
}

// Only constructors below can wrap a live handle. There is no raw-pointer
// escape hatch and no Clone. Each handle is dropped by its creating library.
macro_rules! owner {
    ($name:ident, $drop:ident) => {
        pub struct $name(abi::Handle);
        impl Drop for $name {
            fn drop(&mut self) {
                // SAFETY: this object owns one live handle and cannot be used again.
                unsafe { abi::$drop(self.0.as_ptr()) }
            }
        }
        impl std::fmt::Debug for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.debug_struct(stringify!($name)).finish_non_exhaustive()
            }
        }
        // SAFETY: the v1 contract permits transfer between calls.
        unsafe impl Send for $name {}
    };
}
#[cfg(feature = "dev")]
pub(crate) use owner;
owner!(Program, rynt_v1_program_drop);
owner!(Instance, rynt_v1_instance_drop);
// SAFETY: immutable program handles allow concurrent reads by contract.
unsafe impl Sync for Program {}

// SAFETY for the calls below: receivers are live for the full call, input
// storage outlives the call, and the ABI adapter supplies separate output slots.
impl Program {
    pub fn load(packet: &[u8], limits: Limits) -> Result<Self> {
        let cfg = limits.packed()?;
        abi::create(|out, r| unsafe {
            abi::rynt_v1_load(Slice::borrow(packet), Slice::borrow(&cfg), out, r)
        })
        .map(Self)
    }
    pub fn describe(&self) -> Result<Value> {
        abi::value(|r| unsafe { abi::rynt_v1_describe(self.0.as_ptr(), r) })
    }
    pub fn start(&self, params: &Fields) -> Result<Instance> {
        let params = Value::Record(params.clone()).packed()?;
        abi::create(|out, r| unsafe {
            abi::rynt_v1_start(self.0.as_ptr(), Slice::borrow(&params), out, r)
        })
        .map(Instance)
    }
    pub fn restore(&self, snapshot: &[u8]) -> Result<Instance> {
        abi::create(|out, r| unsafe {
            abi::rynt_v1_restore(self.0.as_ptr(), Slice::borrow(snapshot), out, r)
        })
        .map(Instance)
    }
}
impl Instance {
    pub fn feed(&mut self, before: i64, events: &[Event]) -> Result<()> {
        let items=events.iter().map(|e|record!["at"=>e.at,"seq"=>e.seq,"source"=>e.source.as_str(),"value"=>e.value.clone()]).collect();
        let batch = Value::List(items).packed()?;
        abi::bytes(|r| unsafe {
            abi::rynt_v1_feed(self.0.as_ptr(), before, Slice::borrow(&batch), r)
        })?;
        Ok(())
    }
    pub fn step(&mut self) -> Result<Step> {
        let v = abi::value(|r| unsafe { abi::rynt_v1_step(self.0.as_ptr(), r) })?;
        Ok(match v.get("kind")?.text()? {
            "advanced" => Step::Advanced(v.get("at")?.integer()?),
            "waiting" => Step::Waiting {
                before: v.get("before")?.integer()?,
                next: match v.get("next")? {
                    Value::Null => None,
                    n => Some(n.integer()?),
                },
            },
            "end" => Step::End,
            _ => return Err(Error::protocol()),
        })
    }
    pub fn snapshot(&self) -> Result<Vec<u8>> {
        abi::bytes(|r| unsafe { abi::rynt_v1_snapshot(self.0.as_ptr(), r) })
    }
    pub fn fork(&self) -> Result<Self> {
        abi::create(|out, r| unsafe { abi::rynt_v1_fork(self.0.as_ptr(), out, r) }).map(Self)
    }
    pub fn observe(&self, receiver: &str) -> Result<Observation> {
        let view = abi::value(|r| unsafe {
            abi::rynt_v1_observe(self.0.as_ptr(), Slice::borrow(receiver.as_bytes()), r)
        })?;
        let Value::Record(state) = view.get("state")? else {
            return Err(Error::protocol());
        };
        let events = view
            .get("events")?
            .items()?
            .iter()
            .map(|e| {
                Ok(Delivery {
                    at: e.get("at")?.integer()?,
                    name: e.get("name")?.text()?.to_owned(),
                    signal: Signal::parse(e.get("signal")?)?,
                })
            })
            .collect::<Result<_>>()?;
        Ok(Observation {
            state: state.clone(),
            events,
        })
    }
}
