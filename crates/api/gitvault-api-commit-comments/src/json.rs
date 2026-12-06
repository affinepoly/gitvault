//! Ordered JSON bodies. `serde_json::Value` sorts keys in this workspace, so
//! bodies are built as ordered pairs of pre-serialized values; nested hashes
//! from other domains (users) arrive as JSON text.

use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use serde_json::value::RawValue;

/// An object whose keys keep insertion order.
#[derive(Default)]
pub struct Obj(Vec<(&'static str, Box<RawValue>)>);

pub fn raw<T: Serialize + ?Sized>(v: &T) -> Box<RawValue> {
    serde_json::value::to_raw_value(v).expect("serializable")
}

/// JSON text from a lookup; `None` or invalid JSON is `null`.
pub fn raw_text(s: Option<String>) -> Box<RawValue> {
    s.and_then(|s| RawValue::from_string(s).ok()).unwrap_or_else(|| raw(&()))
}

impl Obj {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn set<T: Serialize + ?Sized>(mut self, k: &'static str, v: &T) -> Self {
        self.0.push((k, raw(v)));
        self
    }
    pub fn set_raw(mut self, k: &'static str, v: Box<RawValue>) -> Self {
        self.0.push((k, v));
        self
    }
}

impl Serialize for Obj {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        let mut m = s.serialize_map(Some(self.0.len()))?;
        for (k, v) in &self.0 {
            m.serialize_entry(k, v)?;
        }
        m.end()
    }
}

pub fn json<T: Serialize + ?Sized>(status: StatusCode, body: &T) -> Response {
    let bytes = serde_json::to_vec(body).expect("serializable");
    let mut res = (status, bytes).into_response();
    res.headers_mut()
        .insert(header::CONTENT_TYPE, HeaderValue::from_static("application/json; charset=utf-8"));
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_order() {
        let o = Obj::new().set("z", &1).set("a", &None::<u8>).set_raw("u", raw_text(Some(r#"{"b":1,"a":2}"#.into())));
        assert_eq!(serde_json::to_string(&o).unwrap(), r#"{"z":1,"a":null,"u":{"b":1,"a":2}}"#);
        assert_eq!(raw_text(Some("nope".into())).get(), "null");
    }
}
