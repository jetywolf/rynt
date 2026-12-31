//! One canonical encoding for artifact values, size checks and deterministic fuel.
use crate::*;

// Bound recursion before descending into untrusted input. Artifact wrappers get
// extra room above the maximum nesting of a runtime value.
pub(crate) const MAX_DEPTH: usize = 48;
const HEADER: usize = 14;
const PROFILE: [u8; 2] = [1, 0]; // semantics v1, no optional capabilities

pub(crate) trait Wire {
    fn put(&self, w: &mut Writer);
    fn size(&self) -> u64 {
        let mut w = Writer::default();
        self.put(&mut w);
        w.len
    }
}

#[derive(Default)]
pub(crate) struct Writer {
    bytes: Option<Vec<u8>>,
    len: u64,
    #[cfg(all(feature = "bindings", feature = "dev"))]
    protocol: bool,
}

impl Writer {
    pub fn raw(&mut self, data: &[u8]) {
        self.len += data.len() as u64;
        if let Some(v) = &mut self.bytes {
            v.extend_from_slice(data);
        }
    }
    pub fn prefix(&mut self, tag: u8, count: usize) {
        self.raw(&[tag]);
        self.raw(&(count as u32).to_le_bytes());
    }
    pub fn entry(&mut self, key: &str, v: &(impl Wire + ?Sized)) {
        self.raw(&(key.len() as u32).to_le_bytes());
        self.raw(key.as_bytes());
        v.put(self);
    }
    #[cfg(feature = "dev")]
    pub fn timer_first(&mut self, first: Option<i64>) {
        #[cfg(feature = "bindings")]
        if self.protocol {
            self.entry("first", &first);
            return;
        }
        self.entry("first", &first.unwrap_or(END));
    }
    pub fn blob(&mut self, b: &[u8]) {
        self.prefix(6, b.len());
        self.raw(b);
    }
}

macro_rules! record {
    ($w:expr, $($k:literal => $v:expr),+ $(,)?) => {{
        $w.prefix(8, [$($k),+].len());
        $($w.entry($k, $v);)+
    }};
}
pub(crate) use record;

impl Wire for i64 {
    fn put(&self, w: &mut Writer) {
        w.raw(&[3]);
        w.raw(&self.to_le_bytes());
    }
}
#[cfg(any(feature = "dev", feature = "bindings"))]
impl Wire for String {
    fn put(&self, w: &mut Writer) {
        self.as_str().put(w);
    }
}
impl Wire for str {
    fn put(&self, w: &mut Writer) {
        w.prefix(5, self.len());
        w.raw(self.as_bytes());
    }
}
impl<T: Wire> Wire for [T] {
    fn put(&self, w: &mut Writer) {
        w.prefix(7, self.len());
        for item in self {
            item.put(w);
        }
    }
}
impl<T: Wire> Wire for Vec<T> {
    fn put(&self, w: &mut Writer) {
        self.as_slice().put(w);
    }
}
impl<T: Wire> Wire for Fields<T> {
    fn put(&self, w: &mut Writer) {
        w.prefix(8, self.len());
        for (k, v) in self {
            w.entry(k, v);
        }
    }
}
impl Wire for Value {
    fn put(&self, w: &mut Writer) {
        match self {
            Self::Bool(b) => w.raw(&[1 + u8::from(*b)]),
            Self::I64(x) => x.put(w),
            Self::F64(x) => {
                w.raw(&[4]);
                w.raw(&x.to_le_bytes());
            }
            Self::Bytes(b) => w.blob(b),
            Self::Text(t) => t.put(w),
            Self::List(xs) => xs.put(w),
            Self::Record(r) => r.put(w),
        }
    }
}
impl Wire for Shape {
    fn put(&self, w: &mut Writer) {
        match self {
            Self::Bool => "bool".put(w),
            Self::I64 => "i64".put(w),
            Self::F64 => "f64".put(w),
            Self::Text => "text".put(w),
            Self::Bytes => "bytes".put(w),
            Self::List(t) => record!(w,"list"=>t.as_ref()),
            Self::Record(r) => record!(w,"fields"=>r),
        }
    }
}
impl Wire for Interface {
    fn put(&self, w: &mut Writer) {
        record!(w,"inputs"=>&self.inputs, "params"=>&self.params,"views"=>&self.views);
    }
}
impl Wire for Input {
    fn put(&self, w: &mut Writer) {
        record!(w,"phase"=>&self.phase,"priority"=>&self.priority,"type"=>&self.r#type);
    }
}
impl Wire for View {
    fn put(&self, w: &mut Writer) {
        record!(w,"events"=>&self.events,"state"=>&self.state);
    }
}
impl Wire for Output {
    fn put(&self, w: &mut Writer) {
        record!(w,"name"=>self.name.as_str(),"type"=>&self.r#type);
    }
}
impl Wire for Event {
    fn put(&self, w: &mut Writer) {
        record!(w,"at"=>&self.at,"seq"=>&self.seq,"source"=>self.source.as_str(),"value"=>&self.value);
    }
}
pub(crate) struct EventItem<'a>(pub &'a Event);
impl Wire for EventItem<'_> {
    fn put(&self, w: &mut Writer) {
        record!(w, "source" => self.0.source.as_str(), "value" => &self.0.value);
    }
}
impl Wire for Signal {
    fn put(&self, w: &mut Writer) {
        match self {
            Self::Value(v) => record!(w,"kind"=>"value","value"=>v),
            Self::Missing => record!(w,"kind"=>"missing"),
            Self::Fault(f) => {
                let code = match f {
                    Fault::Fuel => "fuel",
                    Fault::Arithmetic => "arithmetic",
                    Fault::Bounds => "bounds",
                    Fault::Schedule => "schedule",
                };
                record!(w,"code"=>code,"kind"=>"fault");
            }
        }
    }
}
impl Wire for Delivery {
    fn put(&self, w: &mut Writer) {
        record!(w,"at"=>&self.at,"name"=>self.name.as_str(),"signal"=>&self.signal);
    }
}
impl Wire for Observation {
    fn put(&self, w: &mut Writer) {
        record!(w,"events"=>&self.events,"state"=>&self.state);
    }
}

// Accidental corruption check only. Provenance remains the host's responsibility.
fn crc32(data: &[u8]) -> u32 {
    let mut crc = !0u32;
    for byte in data {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xedb88320 & 0u32.wrapping_sub(crc & 1));
        }
    }
    !crc
}

pub(crate) const OVERHEAD: u64 = (HEADER + PROFILE.len() + 4) as u64;

pub(crate) fn encode(kind: u8, body: &impl Wire, limits: Limits) -> Result<Vec<u8>> {
    let size = OVERHEAD + body.size();
    limits.check_bytes(size)?;
    let mut buf = Vec::new();
    buf.try_reserve_exact(size as usize)
        .map_err(|_| limit("bytes"))?;
    buf.extend_from_slice(b"RYNT");
    buf.extend_from_slice(&[kind, 1]);
    buf.extend_from_slice(&(size - HEADER as u64).to_le_bytes());
    buf.extend_from_slice(&PROFILE);
    let mut w = Writer {
        bytes: Some(buf),
        ..Writer::default()
    };
    body.put(&mut w);
    let mut buf = w.bytes.expect("encoding writer");
    buf.extend_from_slice(&crc32(&buf[HEADER..]).to_le_bytes());
    Ok(buf)
}

pub(crate) fn decode(packet: &[u8], kind: u8, limits: Limits) -> Result<Value> {
    limits.check_bytes(packet.len() as u64)?;
    if packet.len() as u64 <= OVERHEAD || &packet[..4] != b"RYNT" || packet[4] != kind {
        return Err(invalid("envelope"));
    }
    if packet[5] != 1 {
        return Err(Error::new(Code::Unsupported, "format_version"));
    }
    let n = u64::from_le_bytes(packet[6..HEADER].try_into().unwrap());
    if n != (packet.len() - HEADER) as u64 {
        return Err(invalid("payload_length"));
    }
    let (payload, check) = packet[HEADER..].split_at(n as usize - 4);
    if payload[..2] != PROFILE {
        return Err(Error::new(Code::Unsupported, "runtime_profile"));
    }
    if crc32(payload).to_le_bytes() != check {
        return Err(invalid("checksum"));
    }
    unpack(&payload[2..])
}

struct Reader<'a>(&'a [u8]);
impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let (part, rest) = self
            .0
            .split_at_checked(n)
            .ok_or_else(|| invalid("truncated"))?;
        self.0 = rest;
        Ok(part)
    }
    fn count(&mut self) -> Result<usize> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()) as usize)
    }
    fn text(&mut self) -> Result<String> {
        let len = self.count()?;
        std::str::from_utf8(self.take(len)?)
            .map(String::from)
            .map_err(|_| invalid("utf8"))
    }
    fn value(&mut self, depth: usize) -> Result<Value> {
        if depth > MAX_DEPTH + 12 {
            return Err(limit("nesting"));
        }
        Ok(match self.take(1)?[0] {
            1 => Value::Bool(false),
            2 => Value::Bool(true),
            3 => Value::I64(i64::from_le_bytes(self.take(8)?.try_into().unwrap())),
            4 => {
                let x = f64::from_le_bytes(self.take(8)?.try_into().unwrap());
                if !x.is_finite() || x.to_bits() == (-0.0f64).to_bits() {
                    return Err(invalid("noncanonical_float"));
                }
                Value::F64(x)
            }
            5 => Value::Text(self.text()?),
            6 => {
                let n = self.count()?;
                Value::Bytes(self.take(n)?.to_vec())
            }
            7 => {
                let n = self.count()?;
                if n > self.0.len() {
                    return Err(invalid("list_length"));
                }
                let mut vs = Vec::new();
                for _ in 0..n {
                    vs.push(self.value(depth + 1)?);
                }
                Value::List(vs)
            }
            8 => self.record(|r, _| r.value(depth + 1))?,
            _ => return Err(invalid("value_tag")),
        })
    }
    fn record(&mut self, read: impl Fn(&mut Self, &str) -> Result<Value>) -> Result<Value> {
        let n = self.count()?;
        if n > self.0.len() / 6 {
            return Err(invalid("field_count"));
        }
        let mut fields = Fields::new();
        for _ in 0..n {
            let k = self.text()?;
            if !id(&k) || fields.last_key_value().is_some_and(|(prev, _)| prev >= &k) {
                return Err(invalid("record_key"));
            }
            let v = read(self, &k)?;
            fields.insert(k, v);
        }
        Ok(Value::Record(fields))
    }
    #[cfg(all(feature = "dev", feature = "bindings"))]
    fn source(&mut self) -> Result<Value> {
        // Only the authoring protocol has nullable timer fields. Never accept
        // null in a value, an expression literal or an opaque artifact.
        fn object(r: &mut Reader<'_>) -> Result<()> {
            if r.take(1)?[0] != 8 {
                return Err(invalid("expected_record"));
            }
            Ok(())
        }
        object(self)?;
        self.record(|r, key| {
            if key != "timers" {
                return r.value(1);
            }
            object(r)?;
            r.record(|r, _| {
                object(r)?;
                r.record(|r, key| {
                    if key != "first" {
                        return r.value(3);
                    }
                    if r.0.first() == Some(&0) {
                        r.take(1)?;
                        return Ok(Value::I64(END));
                    }
                    let v = r.value(3)?;
                    if v == Value::I64(END) {
                        return Err(invalid("timer_first"));
                    }
                    Ok(v)
                })
            })
        })
    }
}

pub(crate) fn unpack(data: &[u8]) -> Result<Value> {
    let mut r = Reader(data);
    let v = r.value(0)?;
    if !r.0.is_empty() {
        return Err(invalid("trailing_data"));
    }
    Ok(v)
}

#[cfg(all(feature = "bindings", feature = "dev"))]
pub(crate) fn unpack_source(data: &[u8]) -> Result<Value> {
    let mut r = Reader(data);
    let v = r.source()?;
    if !r.0.is_empty() {
        return Err(invalid("trailing_data"));
    }
    Ok(v)
}

#[cfg(feature = "bindings")]
fn protocol_writer(bytes: Option<Vec<u8>>) -> Writer {
    Writer {
        bytes,
        #[cfg(feature = "dev")]
        protocol: true,
        len: 0,
    }
}
#[cfg(feature = "bindings")]
pub(crate) fn packed_size(value: &impl Wire) -> u64 {
    let mut w = protocol_writer(None);
    value.put(&mut w);
    w.len
}
#[cfg(feature = "bindings")]
pub(crate) fn pack(value: &(impl Wire + ?Sized)) -> Vec<u8> {
    let mut w = protocol_writer(Some(Vec::new()));
    value.put(&mut w);
    w.bytes.unwrap()
}

pub(crate) fn id(k: &str) -> bool {
    let mut bytes = k.bytes();
    matches!(bytes.next(), Some(b'a'..=b'z' | b'A'..=b'Z' | b'_'))
        && bytes.all(|x| x.is_ascii_alphanumeric() || matches!(x, b'_' | b'.' | b'-'))
}

impl Value {
    pub(crate) fn object(&self, required: &[&str], optional: &[&str]) -> Result<&Fields<Value>> {
        let Self::Record(r) = self else {
            return Err(invalid("expected_record"));
        };
        if !required.iter().all(|k| r.contains_key(*k))
            || !r
                .keys()
                .all(|k| required.contains(&k.as_str()) || optional.contains(&k.as_str()))
        {
            return Err(invalid("record_fields"));
        }
        Ok(r)
    }
    pub(crate) fn fields(&self) -> Result<&Fields<Value>> {
        if let Self::Record(r) = self {
            Ok(r)
        } else {
            Err(invalid("expected_fields"))
        }
    }
    pub(crate) fn list(&self) -> Result<&[Value]> {
        if let Self::List(v) = self {
            Ok(v)
        } else {
            Err(invalid("expected_list"))
        }
    }
    pub(crate) fn text(&self) -> Result<&str> {
        if let Self::Text(t) = self {
            Ok(t)
        } else {
            Err(invalid("expected_text"))
        }
    }
    pub(crate) fn int(&self) -> Result<i64> {
        if let Self::I64(i) = self {
            Ok(*i)
        } else {
            Err(invalid("expected_integer"))
        }
    }
}

impl Wire for std::collections::VecDeque<Event> {
    fn put(&self, w: &mut Writer) {
        w.prefix(7, self.len());
        for e in self {
            e.put(w);
        }
    }
}
pub(crate) struct Pending<'a>(pub &'a Instance);
impl Wire for Pending<'_> {
    fn put(&self, w: &mut Writer) {
        if w.bytes.is_none() {
            w.len += 5 + self.0.queue_bytes;
        } else {
            self.0.queue.put(w);
        }
    }
}
pub(crate) struct Blob<'a>(pub &'a [u8]);
impl Wire for Blob<'_> {
    fn put(&self, w: &mut Writer) {
        w.blob(self.0);
    }
}
