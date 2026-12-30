//! Public ABI values only. The adapter never opens a program, archive or snapshot.
use crate::{Code, Error, Result};
use std::collections::BTreeMap;

pub type Fields = BTreeMap<String, Value>;

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    /// Protocol-only null, e.g. an unarmed timer.
    Null,
    Bool(bool),
    I64(i64),
    F64(f64),
    Text(String),
    Bytes(Vec<u8>),
    List(Vec<Value>),
    Record(Fields),
}

macro_rules! conversion {
    ($ty:ty, $variant:ident) => {
        impl From<$ty> for Value {
            fn from(v: $ty) -> Self {
                Self::$variant(v)
            }
        }
    };
}
conversion!(bool, Bool);
conversion!(i64, I64);
conversion!(f64, F64);
conversion!(String, Text);
conversion!(Vec<u8>, Bytes);
conversion!(Vec<Value>, List);
conversion!(Fields, Record);
impl From<&str> for Value {
    fn from(s: &str) -> Self {
        Self::Text(s.to_owned())
    }
}

/// Construct a v1 record. Keys are sorted before the foreign call.
#[macro_export]
macro_rules! record {
    ($($k:expr => $v:expr),* $(,)?) => {{
        let items: $crate::Fields = [$( (String::from($k), $crate::Value::from($v)) ),*].into();
        $crate::Value::Record(items)
    }};
}
/// Construct an ordered v1 list, including expression tuples.
#[macro_export]
macro_rules! list {
    ($($v:expr),* $(,)?) => {
        $crate::Value::List(vec![$($crate::Value::from($v)),*])
    };
}

impl Value {
    pub fn field(&self, name: &str) -> Option<&Value> {
        match self {
            Self::Record(map) => map.get(name),
            _ => None,
        }
    }
    pub fn field_mut(&mut self, name: &str) -> Option<&mut Value> {
        match self {
            Self::Record(map) => map.get_mut(name),
            _ => None,
        }
    }
    pub fn as_text(&self) -> Option<&str> {
        match self {
            Self::Text(s) => Some(s),
            _ => None,
        }
    }
    pub(crate) fn get(&self, k: &str) -> Result<&Self> {
        self.field(k).ok_or_else(Error::protocol)
    }
    pub(crate) fn text(&self) -> Result<&str> {
        self.as_text().ok_or_else(Error::protocol)
    }
    pub(crate) fn integer(&self) -> Result<i64> {
        match self {
            Self::I64(n) => Ok(*n),
            _ => Err(Error::protocol()),
        }
    }
    pub(crate) fn items(&self) -> Result<&[Self]> {
        match self {
            Self::List(xs) => Ok(xs),
            _ => Err(Error::protocol()),
        }
    }
    pub(crate) fn strings(&self) -> Result<Vec<String>> {
        self.items()?
            .iter()
            .map(|s| s.text().map(str::to_owned))
            .collect()
    }
    pub(crate) fn packed(&self) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        write(self, &mut out, 0)?;
        Ok(out)
    }
}

fn count(out: &mut Vec<u8>, n: usize) -> Result<()> {
    let n = u32::try_from(n).map_err(|_| Error::local(Code::Limit, "wire_length"))?;
    out.extend_from_slice(&n.to_le_bytes());
    Ok(())
}
fn blob(out: &mut Vec<u8>, b: &[u8]) -> Result<()> {
    count(out, b.len())?;
    out.extend_from_slice(b);
    Ok(())
}

fn write(v: &Value, out: &mut Vec<u8>, depth: usize) -> Result<()> {
    if depth > 60 {
        return Err(Error::local(Code::Limit, "wire_depth"));
    }
    use Value::*;
    match v {
        Null => out.push(0),
        Bool(b) => out.push(if *b { 2 } else { 1 }),
        I64(n) => {
            out.push(3);
            out.extend_from_slice(&n.to_le_bytes());
        }
        F64(x) => {
            if !x.is_finite() {
                return Err(Error::local(Code::Invalid, "nonfinite"));
            }
            out.push(4);
            let x = if *x == 0.0 { 0.0 } else { *x };
            out.extend_from_slice(&x.to_le_bytes());
        }
        Text(s) => {
            out.push(5);
            blob(out, s.as_bytes())?;
        }
        Bytes(b) => {
            out.push(6);
            blob(out, b)?;
        }
        List(xs) => {
            out.push(7);
            count(out, xs.len())?;
            for elem in xs {
                write(elem, out, depth + 1)?;
            }
        }
        Record(fields) => {
            out.push(8);
            count(out, fields.len())?;
            for (key, elem) in fields {
                blob(out, key.as_bytes())?;
                write(elem, out, depth + 1)?;
            }
        }
    }
    Ok(())
}

pub(crate) fn decode(data: &[u8]) -> Result<Value> {
    use std::io::{Cursor, Read};
    type Stream<'a> = Cursor<&'a [u8]>;
    fn bytes<const N: usize>(s: &mut Stream<'_>) -> Result<[u8; N]> {
        let mut buf = [0; N];
        s.read_exact(&mut buf).map_err(|_| Error::protocol())?;
        Ok(buf)
    }
    fn size(s: &mut Stream<'_>) -> Result<usize> {
        Ok(u32::from_le_bytes(bytes(s)?) as usize)
    }
    fn body<'a>(s: &mut Stream<'a>) -> Result<&'a [u8]> {
        let len = size(s)?;
        let start = s.position() as usize;
        let end = start.checked_add(len).ok_or_else(Error::protocol)?;
        let data = *s.get_ref();
        s.set_position(end as u64);
        data.get(start..end).ok_or_else(Error::protocol)
    }
    fn text(s: &mut Stream<'_>) -> Result<String> {
        std::str::from_utf8(body(s)?)
            .map(str::to_owned)
            .map_err(|_| Error::protocol())
    }
    fn next(s: &mut Stream<'_>, depth: usize) -> Result<Value> {
        if depth > 80 {
            return Err(Error::protocol());
        }
        Ok(match bytes::<1>(s)?[0] {
            0 => Value::Null,
            1 => Value::Bool(false),
            2 => Value::Bool(true),
            3 => Value::I64(i64::from_le_bytes(bytes(s)?)),
            4 => Value::F64(f64::from_le_bytes(bytes(s)?)),
            5 => Value::Text(text(s)?),
            6 => Value::Bytes(body(s)?.to_vec()),
            7 => {
                let mut xs = Vec::new();
                for _ in 0..size(s)? {
                    xs.push(next(s, depth + 1)?);
                }
                Value::List(xs)
            }
            8 => {
                let mut map = Fields::new();
                for _ in 0..size(s)? {
                    let key = text(s)?;
                    if map.insert(key, next(s, depth + 1)?).is_some() {
                        return Err(Error::protocol());
                    }
                }
                Value::Record(map)
            }
            _ => return Err(Error::protocol()),
        })
    }
    let mut stream = Cursor::new(data);
    let v = next(&mut stream, 0)?;
    if stream.position() != data.len() as u64 {
        return Err(Error::protocol());
    }
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn round_trip() {
        let v = record!["large"=>i64::MAX,"small"=>i64::MIN,"text"=>"你好","array"=>list![Value::Null, false,true, -2.5,vec![1_u8, 2]]];
        assert_eq!(decode(&v.packed().unwrap()).unwrap(), v);
        assert_eq!(
            Value::F64(-0.0).packed().unwrap(),
            Value::F64(0.0).packed().unwrap()
        );
        assert_eq!(
            Value::F64(f64::NAN).packed().unwrap_err().code,
            Code::Invalid
        );
    }
    #[test]
    fn malformed_replies_fail_closed() {
        for data in [
            &[0, 0][..],
            &[255],
            &[5, 1, 0, 0, 0, 255],
            &[7, 255, 255, 255, 255],
            &[3, 1],
        ] {
            assert_eq!(decode(data).unwrap_err().code, Code::Internal);
        }
        let mut deep = Value::I64(0);
        for _ in 0..61 {
            deep = list![deep];
        }
        assert_eq!(deep.packed().unwrap_err().code, Code::Limit);
    }
}
