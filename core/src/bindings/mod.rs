//! Canonical values at the language boundary. No handles or foreign memory.
//! Kept out of the default Rust runtime and its public SDK surface.
use crate::codec::{pack, record, unpack, Wire, Writer};
use crate::*;

#[cfg(feature = "dev")]
mod editor;
#[cfg(feature = "dev")]
pub use editor::Editor;

impl Wire for Diagnostic {
    fn put(&self, w: &mut Writer) {
        record!(w,"code"=>&self.code,"message"=>&self.message,"path"=>&self.path);
    }
}
impl Wire for Option<i64> {
    fn put(&self, w: &mut Writer) {
        if let Some(n) = self {
            n.put(w);
        } else {
            w.raw(&[0]);
        }
    }
}
impl Wire for Step {
    fn put(&self, w: &mut Writer) {
        match self {
            Step::Advanced(at) => record!(w,"at"=>at,"kind"=>"advanced"),
            Step::Waiting { before, next } => {
                record!(w,"before"=>before,"kind"=>"waiting","next"=>next)
            }
            Step::End => record!(w,"kind"=>"end"),
        }
    }
}

pub fn failure(error: &Error) -> Vec<u8> {
    pack(&error.issues)
}
pub fn bad_argument() -> Error {
    invalid("abi_argument")
}

fn limits(data: &[u8]) -> Result<Limits> {
    // The three required fixed-width fields have exactly one encoded length.
    if data.len() != 59 {
        return Err(invalid("limits"));
    }
    let v = unpack(data)?;
    let r = v.object(&["bytes", "events", "fuel"], &[])?;
    let l = Limits {
        bytes: r["bytes"].int()?,
        events: r["events"].int()?,
        fuel: r["fuel"].int()?,
    };
    if l.bytes <= 0 || l.events <= 0 || l.fuel <= 0 {
        return Err(invalid("positive_limits_required"));
    }
    Ok(l)
}
fn input(data: &[u8], l: Limits) -> Result<Value> {
    l.check_bytes(data.len() as u64)?;
    unpack(data)
}
fn output(data: &impl Wire, l: Limits) -> Result<Vec<u8>> {
    l.check_bytes(codec::packed_size(data))?;
    Ok(pack(data))
}
fn receiver(data: &[u8], l: Limits) -> Result<&str> {
    l.check_bytes(data.len() as u64)?;
    std::str::from_utf8(data)
        .ok()
        .filter(|s| codec::id(s))
        .ok_or_else(|| invalid("receiver"))
}

pub fn load(packet: &[u8], bounds: &[u8]) -> Result<Program> {
    Program::load(packet, limits(bounds)?)
}
pub fn describe(p: &Program) -> Result<Vec<u8>> {
    output(&p.describe()?, p.0.limits)
}
pub fn start(p: &Program, params: &[u8]) -> Result<Instance> {
    p.start(input(params, p.0.limits)?.fields()?)
}
pub fn feed(i: &mut Instance, before: i64, events: &[u8]) -> Result<Vec<u8>> {
    let data = input(events, i.program.0.limits)?;
    let list = data.list()?;
    if list.len() as u64 > i.program.0.limits.events as u64 {
        return Err(limit("events"));
    }
    let parse = |v: &Value| {
        let r = v.object(&["at", "source", "seq", "value"], &[])?;
        Ok(Event {
            at: r["at"].int()?,
            source: r["source"].text()?.to_owned(),
            seq: r["seq"].int()?,
            value: r["value"].clone(),
        })
    };
    let batch = list
        .iter()
        .enumerate()
        .map(|(n, v)| parse(v).map_err(|e: Error| e.at(n)))
        .collect::<Result<Vec<_>>>()?;
    i.feed(before, &batch)?;
    Ok(vec![])
}
pub fn step(i: &mut Instance) -> Result<Vec<u8>> {
    // Every step reply fits within the minimum admitted instance snapshot.
    Ok(pack(&i.step()?))
}
pub fn observe(i: &Instance, id: &[u8]) -> Result<Vec<u8>> {
    Ok(pack(&i.observe(receiver(id, i.program.0.limits)?)?))
}
