//! Ordered JSON objects (`serde_json::Value` sorts keys in this workspace)
//! and response helpers.

use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use serde_json::value::RawValue;

/// An object whose keys keep insertion order.
#[derive(Default)]
pub struct Obj(Vec<(String, Box<RawValue>)>);

pub fn raw<T: Serialize + ?Sized>(v: &T) -> Box<RawValue> {
    serde_json::value::to_raw_value(v).expect("serializable")
}

impl Obj {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set<T: Serialize + ?Sized>(mut self, k: impl Into<String>, v: &T) -> Self {
        self.push(k, v);
        self
    }

    pub fn push<T: Serialize + ?Sized>(&mut self, k: impl Into<String>, v: &T) {
        self.0.push((k.into(), raw(v)));
    }

    pub fn remove(&mut self, k: &str) {
        self.0.retain(|(key, _)| key != k);
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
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

/// `deliver_raw` of JSON.
pub fn json<T: Serialize>(status: StatusCode, body: &T) -> Response {
    gitvault_api::response::json_response(status, body)
}

/// A body with an explicit content type.
pub fn with_type(status: StatusCode, content_type: &str, body: String) -> Response {
    let mut res = (status, body).into_response();
    if let Ok(v) = HeaderValue::from_str(content_type) {
        res.headers_mut().insert(header::CONTENT_TYPE, v);
    }
    res
}

/// `deliver_error` with an `errors` array: message, errors,
/// documentation_url, status (`error_dependency.rb:62-110`).
pub fn error_with_errors(status: u16, message: &str, errors: &[Obj], documentation_url: &str) -> Response {
    let body = Obj::new()
        .set("message", message)
        .set("errors", errors)
        .set("documentation_url", documentation_url)
        .set("status", &status.to_string());
    json(StatusCode::from_u16(status).expect("status"), &body)
}
