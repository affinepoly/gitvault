//! Ordered JSON bodies. `serde_json::Value` sorts keys in this workspace, so
//! bodies are built as ordered pairs of pre-serialized values; nested
//! hashes from other domains (repository, user) arrive as JSON text.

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

/// JSON text from a lookup; anything that is not valid JSON becomes `null`.
pub fn raw_text(s: String) -> Box<RawValue> {
    RawValue::from_string(s).unwrap_or_else(|_| raw(&()))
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
    pub fn into_raw(self) -> Box<RawValue> {
        raw(&self)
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

/// Appends keys to a JSON object given as text (legacy `hash.update`).
pub fn extend_object(obj: &RawValue, extra: Obj) -> Box<RawValue> {
    let base = obj.get().trim();
    let Some(inner) = base.strip_prefix('{').and_then(|s| s.strip_suffix('}')) else {
        return obj.to_owned();
    };
    let added = serde_json::to_string(&extra).expect("serializable");
    let added = &added[1..added.len() - 1];
    let joined = match (inner.trim().is_empty(), added.is_empty()) {
        (_, true) => base.to_owned(),
        (true, false) => format!("{{{added}}}"),
        (false, false) => format!("{{{inner},{added}}}"),
    };
    raw_text(joined)
}

pub fn json<T: Serialize + ?Sized>(status: StatusCode, body: &T) -> Response {
    let bytes = serde_json::to_vec(body).expect("serializable");
    let mut res = (status, bytes).into_response();
    res.headers_mut()
        .insert(header::CONTENT_TYPE, HeaderValue::from_static("application/json; charset=utf-8"));
    res
}

/// `deliver_empty status:`.
pub fn empty(status: StatusCode) -> Response {
    status.into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_order_and_extends() {
        let o = Obj::new().set("z", &1).set("a", &None::<u8>);
        assert_eq!(serde_json::to_string(&o).unwrap(), r#"{"z":1,"a":null}"#);
        let r = raw_text(r#"{"b":1}"#.into());
        let e = extend_object(&r, Obj::new().set("a", "x"));
        assert_eq!(e.get(), r#"{"b":1,"a":"x"}"#);
        let e = extend_object(&raw_text("{}".into()), Obj::new().set("a", &2));
        assert_eq!(e.get(), r#"{"a":2}"#);
    }
}
