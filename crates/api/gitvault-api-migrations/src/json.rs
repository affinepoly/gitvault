//! Ordered JSON bodies and error responses. `serde_json::Value` sorts keys
//! in this workspace, so bodies are built from ordered pairs of
//! pre-serialized values; owner and repository hashes come from the backend
//! as JSON text.

use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use serde_json::value::RawValue;

use gitvault_api::response::default_message;
use gitvault_api::ApiConfig;

#[derive(Default)]
pub struct Obj(Vec<(&'static str, Box<RawValue>)>);

pub fn raw<T: Serialize + ?Sized>(v: &T) -> Box<RawValue> {
    serde_json::value::to_raw_value(v).expect("serializable")
}

/// JSON text from the backend; invalid JSON becomes `null`.
pub fn raw_text(s: String) -> Box<RawValue> {
    RawValue::from_string(s).unwrap_or_else(|_| raw(&()))
}

impl Obj {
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
    res.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static("application/json; charset=utf-8"));
    res
}

/// `deliver_empty status:`.
pub fn empty(status: StatusCode) -> Response {
    status.into_response()
}

/// `deliver_error_data` (`app/api/app/error_dependency.rb`): message,
/// errors (when given), documentation_url, status.
#[derive(Debug)]
pub struct Fail {
    pub status: u16,
    pub message: String,
    pub errors: Option<Box<RawValue>>,
    /// Overrides the documentation URL.
    pub documentation_url: Option<String>,
}

impl Fail {
    pub fn new(status: u16, message: impl Into<String>) -> Self {
        Self { status, message: message.into(), errors: None, documentation_url: None }
    }
    pub fn status(status: u16) -> Self {
        Self::new(status, default_message(status))
    }
    pub fn not_found() -> Self {
        Self::status(404)
    }
    /// 422 "Validation Failed" with an `errors` array.
    pub fn validation<T: Serialize + ?Sized>(errors: &T) -> Self {
        Self { errors: Some(raw(errors)), ..Self::status(422) }
    }
    /// A schema violation: `Invalid request.\n\n<details>`.
    pub fn invalid(details: &[String]) -> Self {
        Self::new(422, format!("Invalid request.\n\n{}", details.join("\n")))
    }

    pub fn render(&self, cfg: &ApiConfig) -> Response {
        let mut body = Obj::default().set("message", &self.message);
        if let Some(e) = &self.errors {
            body = body.set_raw("errors", e.clone());
        }
        let doc = self.documentation_url.clone().unwrap_or_else(|| format!("{}/rest", cfg.docs_base));
        body = body.set("documentation_url", &doc).set("status", &self.status.to_string());
        json(StatusCode::from_u16(self.status).expect("valid status"), &body)
    }
}

impl From<gitvault_api::response::ApiError> for Fail {
    fn from(e: gitvault_api::response::ApiError) -> Self {
        Self::new(e.status.as_u16(), e.message)
    }
}
