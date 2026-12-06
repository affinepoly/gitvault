//! Ordered JSON objects (legacy hashes keep insertion order) and embedded
//! pre-serialised values from the lookup port.

use serde::ser::{SerializeMap, SerializeSeq};
use serde::{Serialize, Serializer};
use serde_json::value::RawValue;
use serde_json::Value;

#[derive(Clone, Debug)]
pub enum J {
    V(Value),
    Raw(Box<RawValue>),
    O(Obj),
    A(Vec<J>),
}

impl Serialize for J {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            J::V(v) => v.serialize(s),
            J::Raw(r) => r.serialize(s),
            J::O(o) => o.serialize(s),
            J::A(a) => {
                let mut seq = s.serialize_seq(Some(a.len()))?;
                for x in a {
                    seq.serialize_element(x)?;
                }
                seq.end()
            }
        }
    }
}

impl<T: Into<Value>> From<T> for J {
    fn from(v: T) -> Self {
        J::V(v.into())
    }
}

/// A JSON object in insertion order.
#[derive(Clone, Debug, Default)]
pub struct Obj(pub Vec<(&'static str, J)>);

impl Obj {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn put(mut self, k: &'static str, v: impl Into<J>) -> Self {
        self.0.push((k, v.into()));
        self
    }

    pub fn put_j(mut self, k: &'static str, v: J) -> Self {
        self.0.push((k, v));
        self
    }
}

impl Serialize for Obj {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut m = s.serialize_map(Some(self.0.len()))?;
        for (k, v) in &self.0 {
            m.serialize_entry(k, v)?;
        }
        m.end()
    }
}

/// An embedded lookup result; JSON `null` when missing or malformed.
pub fn raw(s: Option<String>) -> J {
    match s.and_then(|s| RawValue::from_string(s).ok()) {
        Some(r) => J::Raw(r),
        None => J::V(Value::Null),
    }
}

/// `Optional<String>` as a JSON string or null.
pub fn opt_str(s: Option<String>) -> J {
    s.map_or(J::V(Value::Null), |s| J::V(Value::String(s)))
}
