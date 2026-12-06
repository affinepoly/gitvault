//! Ordered JSON bodies. `serde_json::Value` sorts keys in this workspace, so
//! bodies are built as ordered pairs of pre-serialized values; nested
//! hashes from other domains (owner, repository) arrive as JSON text.

use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use serde_json::value::RawValue;

/// An object whose keys keep insertion order. `None` values are skipped,
/// which is legacy `Hash#compact` on the serializer output.
#[derive(Default)]
pub struct Obj(Vec<(&'static str, Box<RawValue>)>);

pub fn raw<T: Serialize + ?Sized>(v: &T) -> Box<RawValue> {
    serde_json::value::to_raw_value(v).expect("serializable")
}

/// JSON text from a lookup; anything that is not valid JSON is dropped.
pub fn raw_text(s: String) -> Option<Box<RawValue>> {
    RawValue::from_string(s).ok()
}

impl Obj {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set<T: Serialize + ?Sized>(mut self, k: &'static str, v: &T) -> Self {
        self.0.push((k, raw(v)));
        self
    }

    /// Sets the key unless the value is `None` (`compact`).
    pub fn opt<T: Serialize>(self, k: &'static str, v: Option<T>) -> Self {
        match v {
            Some(v) => self.set(k, &v),
            None => self,
        }
    }

    pub fn opt_raw(mut self, k: &'static str, v: Option<Box<RawValue>>) -> Self {
        if let Some(v) = v {
            self.0.push((k, v));
        }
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

/// `deliver_empty status: 204`.
pub fn no_content() -> Response {
    StatusCode::NO_CONTENT.into_response()
}

/// `ERB::Util.url_encode`: everything but `[A-Za-z0-9_.~-]` is
/// percent-encoded.
pub fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'_' | b'.' | b'-' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn order_compact_and_encoding() {
        let o = Obj::new().set("z", &1).opt::<u8>("gone", None).set("a", "x");
        assert_eq!(serde_json::to_string(&o).unwrap(), r#"{"z":1,"a":"x"}"#);
        assert_eq!(url_encode("repo/img name"), "repo%2Fimg%20name");
        assert_eq!(url_encode("@scope"), "%40scope");
        assert!(raw_text("{".into()).is_none());
    }
}
