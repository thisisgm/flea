//! A strict binary property list (`bplist00`) reader and writer.
//!
//! Only `bplist00` is accepted, never XML or other versions, and the reader
//! caps input size, nesting depth, and the number of values and bytes it
//! produces, so a hostile plist can't exhaust the stack or memory (SEC-3,
//! SEC-6). Object
//! references may be shared, as Apple's and Python's writers do for repeated
//! values, but never cyclic.

use std::collections::BTreeMap;
use std::fmt;

/// A dictionary. Keys are sorted, so encoding is deterministic.
pub type Dict = BTreeMap<String, Value>;

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Bool(bool),
    Integer(i64),
    Real(f64),
    /// Seconds since 2001-01-01T00:00:00Z.
    Date(f64),
    Data(Vec<u8>),
    String(String),
    Uid(u64),
    Array(Vec<Value>),
    Dict(Dict),
}

impl Value {
    /// The value for a log: strings escaped and cut at 200 bytes, data as
    /// its length. It may be anyone's, so it's escaped (SEC-4).
    pub fn describe(&self) -> String {
        match self {
            Value::Bool(b) => b.to_string(),
            Value::Integer(i) => i.to_string(),
            Value::Real(r) | Value::Date(r) => r.to_string(),
            Value::Data(d) => format!("<{} bytes>", d.len()),
            Value::String(s) => {
                let cut = s
                    .char_indices()
                    .nth(200)
                    .map_or(s.as_str(), |(i, _)| &s[..i]);
                format!("{cut:?}")
            }
            Value::Uid(u) => format!("uid {u}"),
            Value::Array(a) => {
                let items: Vec<_> = a.iter().map(Value::describe).collect();
                format!("[{}]", items.join(", "))
            }
            Value::Dict(d) => {
                let items: Vec<_> = d
                    .iter()
                    .map(|(k, v)| format!("{k:?}: {}", v.describe()))
                    .collect();
                format!("{{{}}}", items.join(", "))
            }
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::String(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Bool(b) => Some(*b),
            _ => None,
        }
    }

    pub fn as_integer(&self) -> Option<i64> {
        match self {
            Value::Integer(i) => Some(*i),
            _ => None,
        }
    }

    pub fn as_data(&self) -> Option<&[u8]> {
        match self {
            Value::Data(d) => Some(d),
            _ => None,
        }
    }

    pub fn as_array(&self) -> Option<&[Value]> {
        match self {
            Value::Array(a) => Some(a),
            _ => None,
        }
    }

    pub fn as_dict(&self) -> Option<&Dict> {
        match self {
            Value::Dict(d) => Some(d),
            _ => None,
        }
    }
}

impl From<&str> for Value {
    fn from(s: &str) -> Self {
        Value::String(s.to_string())
    }
}

impl From<String> for Value {
    fn from(s: String) -> Self {
        Value::String(s)
    }
}

impl From<bool> for Value {
    fn from(b: bool) -> Self {
        Value::Bool(b)
    }
}

impl From<i64> for Value {
    fn from(i: i64) -> Self {
        Value::Integer(i)
    }
}

impl From<Vec<u8>> for Value {
    fn from(d: Vec<u8>) -> Self {
        Value::Data(d)
    }
}

impl From<Dict> for Value {
    fn from(d: Dict) -> Self {
        Value::Dict(d)
    }
}

impl From<Vec<Value>> for Value {
    fn from(a: Vec<Value>) -> Self {
        Value::Array(a)
    }
}

/// What the reader accepts.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Largest encoded plist, in bytes.
    pub max_size: usize,
    /// Deepest nesting of arrays and dictionaries. The top-level value is at
    /// depth 1 (SEC-6).
    pub max_depth: usize,
    /// Most values produced, counting each use of a shared object, so a small
    /// plist can't expand into a huge tree.
    pub max_values: usize,
    /// Most bytes of data and string content produced, counting each use of
    /// a shared object, so a plist can't reference one large object many
    /// times over.
    pub max_bytes: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            max_size: 4 << 20,
            max_depth: 64,
            max_values: 1 << 16,
            max_bytes: 8 << 20,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    TooLarge,
    /// Not `bplist00`: XML, another version, or not a plist.
    NotBplist00,
    TooDeep,
    TooManyValues,
    TooManyBytes,
    Cycle,
    Malformed(&'static str),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::TooLarge => f.write_str("plist too large"),
            Error::NotBplist00 => f.write_str("not a bplist00 plist"),
            Error::TooDeep => f.write_str("plist nested too deeply"),
            Error::TooManyValues => f.write_str("plist has too many values"),
            Error::TooManyBytes => f.write_str("plist decodes to too many bytes"),
            Error::Cycle => f.write_str("plist contains a reference cycle"),
            Error::Malformed(what) => write!(f, "malformed plist: {what}"),
        }
    }
}

impl std::error::Error for Error {}

const MAGIC: &[u8; 8] = b"bplist00";
const TRAILER: usize = 32;

#[cfg(test)]
mod tests;

mod decode;
pub use decode::from_bytes;
mod encode;
pub use encode::to_bytes;
