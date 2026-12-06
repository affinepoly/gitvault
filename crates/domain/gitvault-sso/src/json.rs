//! An insertion-ordered JSON value.
//!
//! Legacy SCIM bodies are Ruby hashes, which keep insertion order, and IdP
//! payloads are parsed with `JSON.parse`, which keeps the order of the input.
//! The SCIM serializers merge hashes (`Hash#merge` keeps the position of an
//! existing key and appends new ones), so key order is part of the contract.
//! `serde_json::Value` sorts keys unless the workspace enables
//! `preserve_order` for every crate, so this crate carries its own value.

use std::fmt;

use serde::de::{self, MapAccess, SeqAccess, Visitor};
use serde::ser::{SerializeMap, SerializeSeq};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

#[derive(Clone, Debug, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Number(serde_json::Number),
    String(String),
    Array(Vec<Json>),
    /// Keys in insertion order, unique.
    Object(Vec<(String, Json)>),
}

impl Json {
    pub fn str(s: impl Into<String>) -> Self {
        Json::String(s.into())
    }

    pub fn object() -> Self {
        Json::Object(Vec::new())
    }

    pub fn parse(text: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(text)
    }

    pub fn is_null(&self) -> bool {
        matches!(self, Json::Null)
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Json::String(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_array(&self) -> Option<&[Json]> {
        match self {
            Json::Array(a) => Some(a),
            _ => None,
        }
    }

    pub fn as_object(&self) -> Option<&[(String, Json)]> {
        match self {
            Json::Object(o) => Some(o),
            _ => None,
        }
    }

    pub fn is_object(&self) -> bool {
        matches!(self, Json::Object(_))
    }

    /// `hash[key]` on an object; `None` otherwise or when missing.
    pub fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Object(o) => o.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    /// `hash[key] = value`: replaces in place or appends (`Hash#[]=`).
    pub fn set(&mut self, key: impl Into<String>, value: Json) {
        if let Json::Object(o) = self {
            let key = key.into();
            match o.iter_mut().find(|(k, _)| *k == key) {
                Some((_, v)) => *v = value,
                None => o.push((key, value)),
            }
        }
    }

    /// `Hash#delete`.
    pub fn remove(&mut self, key: &str) -> Option<Json> {
        match self {
            Json::Object(o) => o.iter().position(|(k, _)| k == key).map(|i| o.remove(i).1),
            _ => None,
        }
    }

    /// `Hash#merge(other)`: existing keys keep their position.
    pub fn merge(&mut self, other: Json) {
        if let Json::Object(o) = other {
            for (k, v) in o {
                self.set(k, v);
            }
        }
    }

    /// Ruby truthiness for a JSON value: only `nil` and `false` are falsy.
    pub fn truthy(&self) -> bool {
        !matches!(self, Json::Null | Json::Bool(false))
    }

    /// ActiveSupport `present?`: not nil, not false, and not an empty or
    /// whitespace-only string, array or hash.
    pub fn present(&self) -> bool {
        match self {
            Json::Null | Json::Bool(false) => false,
            Json::String(s) => !s.trim().is_empty(),
            Json::Array(a) => !a.is_empty(),
            Json::Object(o) => !o.is_empty(),
            _ => true,
        }
    }

    /// Ruby `to_s` for scalars. Arrays and hashes render as JSON text: legacy
    /// would render Ruby `inspect` output, which IdPs do not send for the
    /// attributes this is used on.
    pub fn to_ruby_s(&self) -> String {
        match self {
            Json::Null => String::new(),
            Json::Bool(b) => b.to_string(),
            Json::Number(n) => n.to_string(),
            Json::String(s) => s.clone(),
            other => serde_json::to_string(other).unwrap_or_default(),
        }
    }

    /// Ruby class name, for legacy error messages.
    pub fn ruby_class(&self) -> &'static str {
        match self {
            Json::Null => "NilClass",
            Json::Bool(true) => "TrueClass",
            Json::Bool(false) => "FalseClass",
            Json::Number(n) if n.is_f64() => "Float",
            Json::Number(_) => "Integer",
            Json::String(_) => "String",
            Json::Array(_) => "Array",
            Json::Object(_) => "Hash",
        }
    }

    /// Ruby (3.4+) `inspect`, for messages that interpolate a value
    /// (`"Invalid operation value: #{value}"` uses `to_s`, which for a Hash
    /// is `inspect`).
    pub fn ruby_inspect(&self) -> String {
        match self {
            Json::Null => "nil".into(),
            Json::Bool(b) => b.to_string(),
            Json::Number(n) => n.to_string(),
            Json::String(s) => format!("{s:?}"),
            Json::Array(a) => format!("[{}]", a.iter().map(Json::ruby_inspect).collect::<Vec<_>>().join(", ")),
            Json::Object(o) => format!(
                "{{{}}}",
                o.iter().map(|(k, v)| format!("{k:?} => {}", v.ruby_inspect())).collect::<Vec<_>>().join(", ")
            ),
        }
    }

    /// `"#{value}"` interpolation: strings as is, everything else as
    /// `to_s` (which is `inspect` for arrays and hashes, empty for nil).
    pub fn interpolate(&self) -> String {
        match self {
            Json::Null => String::new(),
            Json::String(s) => s.clone(),
            Json::Array(_) | Json::Object(_) => self.ruby_inspect(),
            other => other.to_ruby_s(),
        }
    }
}

impl From<&str> for Json {
    fn from(s: &str) -> Self {
        Json::String(s.into())
    }
}

impl From<String> for Json {
    fn from(s: String) -> Self {
        Json::String(s)
    }
}

impl From<bool> for Json {
    fn from(b: bool) -> Self {
        Json::Bool(b)
    }
}

impl From<u64> for Json {
    fn from(n: u64) -> Self {
        Json::Number(n.into())
    }
}

impl<T: Into<Json>> From<Option<T>> for Json {
    fn from(v: Option<T>) -> Self {
        v.map_or(Json::Null, Into::into)
    }
}

impl From<serde_json::Value> for Json {
    fn from(v: serde_json::Value) -> Self {
        match v {
            serde_json::Value::Null => Json::Null,
            serde_json::Value::Bool(b) => Json::Bool(b),
            serde_json::Value::Number(n) => Json::Number(n),
            serde_json::Value::String(s) => Json::String(s),
            serde_json::Value::Array(a) => Json::Array(a.into_iter().map(Json::from).collect()),
            serde_json::Value::Object(o) => Json::Object(o.into_iter().map(|(k, v)| (k, Json::from(v))).collect()),
        }
    }
}

impl Serialize for Json {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Json::Null => s.serialize_unit(),
            Json::Bool(b) => s.serialize_bool(*b),
            Json::Number(n) => n.serialize(s),
            Json::String(v) => s.serialize_str(v),
            Json::Array(a) => {
                let mut seq = s.serialize_seq(Some(a.len()))?;
                for v in a {
                    seq.serialize_element(v)?;
                }
                seq.end()
            }
            Json::Object(o) => {
                let mut map = s.serialize_map(Some(o.len()))?;
                for (k, v) in o {
                    map.serialize_entry(k, v)?;
                }
                map.end()
            }
        }
    }
}

impl<'de> Deserialize<'de> for Json {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        d.deserialize_any(JsonVisitor)
    }
}

struct JsonVisitor;

impl<'de> Visitor<'de> for JsonVisitor {
    type Value = Json;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("any JSON value")
    }

    fn visit_bool<E>(self, v: bool) -> Result<Json, E> {
        Ok(Json::Bool(v))
    }

    fn visit_i64<E>(self, v: i64) -> Result<Json, E> {
        Ok(Json::Number(v.into()))
    }

    fn visit_u64<E>(self, v: u64) -> Result<Json, E> {
        Ok(Json::Number(v.into()))
    }

    fn visit_f64<E: de::Error>(self, v: f64) -> Result<Json, E> {
        serde_json::Number::from_f64(v).map(Json::Number).ok_or_else(|| E::custom("non-finite number"))
    }

    fn visit_str<E>(self, v: &str) -> Result<Json, E> {
        Ok(Json::String(v.to_owned()))
    }

    fn visit_string<E>(self, v: String) -> Result<Json, E> {
        Ok(Json::String(v))
    }

    fn visit_unit<E>(self) -> Result<Json, E> {
        Ok(Json::Null)
    }

    fn visit_none<E>(self) -> Result<Json, E> {
        Ok(Json::Null)
    }

    fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<Json, D::Error> {
        Json::deserialize(d)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Json, A::Error> {
        let mut out = Vec::new();
        while let Some(v) = seq.next_element()? {
            out.push(v);
        }
        Ok(Json::Array(out))
    }

    /// `JSON.parse` with a duplicate key: the last value wins, at the first
    /// key's position.
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Json, A::Error> {
        let mut out = Json::object();
        while let Some((k, v)) = map.next_entry::<String, Json>()? {
            out.set(k, v);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_order_and_dedups() {
        let j = Json::parse(r#"{"b":1,"a":{"z":true,"y":null},"b":2}"#).unwrap();
        assert_eq!(serde_json::to_string(&j).unwrap(), r#"{"b":2,"a":{"z":true,"y":null}}"#);
    }

    #[test]
    fn merge_keeps_existing_positions() {
        let mut a = Json::parse(r#"{"x":1,"active":"true"}"#).unwrap();
        a.merge(Json::parse(r#"{"schemas":[],"active":false}"#).unwrap());
        assert_eq!(serde_json::to_string(&a).unwrap(), r#"{"x":1,"active":false,"schemas":[]}"#);
    }

    #[test]
    fn ruby_strings() {
        assert_eq!(Json::Bool(true).to_ruby_s(), "true");
        assert_eq!(Json::parse(r#"{"a":"b"}"#).unwrap().interpolate(), r#"{"a" => "b"}"#);
        assert!(!Json::str("  ").present());
    }
}
