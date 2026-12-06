//! A JSON value that keeps object key order, and Ruby's `inspect` of it.
//!
//! Legacy parses request bodies into Ruby hashes, which keep insertion
//! order, and the OpenAPI validator walks keys in that order
//! (`lib/open_api/validation/schema_validator.rb:288`). `serde_json::Value`
//! sorts keys unless the workspace-wide `preserve_order` feature is on, so
//! this crate parses into its own [`Json`] instead.

use std::fmt;

use serde::de::{self, Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};

/// A parsed JSON document with ordered objects.
#[derive(Clone, Debug, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Number(serde_json::Number),
    String(String),
    Array(Vec<Json>),
    /// Keys in document order. A repeated key keeps its first position and
    /// its last value, as Ruby's `JSON.parse` does.
    Object(Vec<(String, Json)>),
}

impl Json {
    /// Parse a request body. `Err` is legacy's "Problems parsing JSON".
    pub fn parse(bytes: &[u8]) -> Result<Json, serde_json::Error> {
        serde_json::from_slice(bytes)
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Json::String(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_object(&self) -> Option<&[(String, Json)]> {
        match self {
            Json::Object(o) => Some(o),
            _ => None,
        }
    }

    pub fn get(&self, key: &str) -> Option<&Json> {
        self.as_object()?.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    pub fn is_integer(&self) -> bool {
        matches!(self, Json::Number(n) if n.is_i64() || n.is_u64())
    }

    /// Convert to a `serde_json::Value` (object keys then sort; use only
    /// where order does not matter).
    pub fn to_value(&self) -> serde_json::Value {
        use serde_json::Value;
        match self {
            Json::Null => Value::Null,
            Json::Bool(b) => Value::Bool(*b),
            Json::Number(n) => Value::Number(n.clone()),
            Json::String(s) => Value::String(s.clone()),
            Json::Array(a) => Value::Array(a.iter().map(Json::to_value).collect()),
            Json::Object(o) => Value::Object(o.iter().map(|(k, v)| (k.clone(), v.to_value())).collect()),
        }
    }

    /// Ruby `inspect` of the parsed value (Ruby 3.4+ hash syntax).
    pub fn inspect(&self) -> String {
        match self {
            Json::Null => "nil".into(),
            Json::Bool(b) => b.to_string(),
            Json::Number(n) => ruby_number(n),
            Json::String(s) => inspect_str(s),
            Json::Array(a) => format!("[{}]", a.iter().map(Json::inspect).collect::<Vec<_>>().join(", ")),
            Json::Object(o) if o.is_empty() => "{}".into(),
            Json::Object(o) => format!(
                "{{{}}}",
                o.iter().map(|(k, v)| format!("{} => {}", inspect_str(k), v.inspect())).collect::<Vec<_>>().join(", ")
            ),
        }
    }

    /// Ruby `to_s` (string interpolation): strings are bare.
    pub fn to_ruby_s(&self) -> String {
        match self {
            Json::String(s) => s.clone(),
            Json::Null => String::new(),
            other => other.inspect(),
        }
    }
}

/// Ruby `Integer#inspect` / `Float#inspect`.
fn ruby_number(n: &serde_json::Number) -> String {
    if n.is_i64() || n.is_u64() {
        return n.to_string();
    }
    let f = n.as_f64().unwrap_or(0.0);
    if f.is_finite() && f.fract() == 0.0 && f.abs() < 1e16 {
        format!("{f:.1}")
    } else if f.abs() >= 1e16 {
        // Ruby: 1.0e+20
        let s = format!("{f:e}");
        let (m, e) = s.split_once('e').unwrap_or((&s, "0"));
        let m = if m.contains('.') { m.to_string() } else { format!("{m}.0") };
        let e = if let Some(rest) = e.strip_prefix('-') { format!("-{rest:0>2}") } else { format!("+{e:0>2}") };
        format!("{m}e{e}")
    } else {
        f.to_string()
    }
}

/// Ruby `String#inspect` for UTF-8 strings.
pub fn inspect_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            '\u{0c}' => out.push_str("\\f"),
            '\u{0b}' => out.push_str("\\v"),
            '\u{08}' => out.push_str("\\b"),
            '\u{07}' => out.push_str("\\a"),
            '\u{1b}' => out.push_str("\\e"),
            // `#` only escapes before `{`, `$` and `@` (interpolation).
            '#' if matches!(chars.peek(), Some('{' | '$' | '@')) => out.push_str("\\#"),
            c if (c as u32) < 0x20 || c as u32 == 0x7f => out.push_str(&format!("\\x{:02X}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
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
    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Json, A::Error> {
        let mut out = Vec::new();
        while let Some(v) = seq.next_element()? {
            out.push(v);
        }
        Ok(Json::Array(out))
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Json, A::Error> {
        let mut out: Vec<(String, Json)> = Vec::new();
        while let Some((k, v)) = map.next_entry::<String, Json>()? {
            match out.iter_mut().find(|(ek, _)| *ek == k) {
                Some(e) => e.1 = v,
                None => out.push((k, v)),
            }
        }
        Ok(Json::Object(out))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_order_and_last_duplicate() {
        let j = Json::parse(br#"{"b":1,"a":2,"b":3}"#).unwrap();
        assert_eq!(j.inspect(), r#"{"b" => 3, "a" => 2}"#);
    }

    #[test]
    fn ruby_inspect() {
        let j = Json::parse(br#"[1, 1.0, 1.5, 1e20, "a\"b", null, true, {}, []]"#).unwrap();
        assert_eq!(j.inspect(), r#"[1, 1.0, 1.5, 1.0e+20, "a\"b", nil, true, {}, []]"#);
        assert_eq!(inspect_str("#{x} #y"), r##""\#{x} #y""##);
    }
}
