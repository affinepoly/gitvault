//! JSON objects that keep insertion order, like a Ruby hash: setting an
//! existing key replaces its value in place (`Hash#update`).
//!
//! `serde_json::Value` sorts object keys (the workspace does not enable
//! `preserve_order`), so ordered objects are written by hand. A nested
//! [`Obj`] is stored as a raw fragment and spliced in when written.

use serde_json::{Map, Value};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Obj(Vec<(&'static str, Value)>);

const RAW_KEY: &str = "\u{0}raw";

impl Obj {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn contains(&self, k: &str) -> bool {
        self.0.iter().any(|(key, _)| *key == k)
    }

    pub fn set(&mut self, k: &'static str, v: impl Into<Value>) -> &mut Self {
        let v = v.into();
        match self.0.iter_mut().find(|(key, _)| *key == k) {
            Some(slot) => slot.1 = v,
            None => self.0.push((k, v)),
        }
        self
    }

    pub fn to_json(&self) -> String {
        let parts: Vec<String> = self
            .0
            .iter()
            .map(|(k, v)| format!("{}:{}", serde_json::to_string(k).expect("key"), value_json(v)))
            .collect();
        format!("{{{}}}", parts.join(","))
    }
}

impl From<Obj> for Value {
    fn from(o: Obj) -> Self {
        let mut m = Map::new();
        m.insert(RAW_KEY.into(), Value::String(o.to_json()));
        Value::Object(m)
    }
}

fn as_raw(v: &Value) -> Option<&str> {
    match v {
        Value::Object(m) if m.len() == 1 => m.get(RAW_KEY).and_then(Value::as_str),
        _ => None,
    }
}

/// `serde_json::to_string`, with nested [`Obj`]s in their own order.
pub fn value_json(v: &Value) -> String {
    if let Some(r) = as_raw(v) {
        return r.to_owned();
    }
    match v {
        Value::Array(a) => array_json(a.iter().map(value_json)),
        Value::Object(m) => {
            let parts: Vec<String> = m
                .iter()
                .map(|(k, v)| format!("{}:{}", serde_json::to_string(k).expect("key"), value_json(v)))
                .collect();
            format!("{{{}}}", parts.join(","))
        }
        other => serde_json::to_string(other).expect("value serializes"),
    }
}

pub fn array_json(items: impl Iterator<Item = String>) -> String {
    let items: Vec<String> = items.collect();
    format!("[{}]", items.join(","))
}
