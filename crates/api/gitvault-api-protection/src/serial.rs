//! Ordered JSON and the legacy error body.

use axum::http::StatusCode;
use axum::response::Response;
use serde::ser::{Serialize, SerializeMap, Serializer};
use serde_json::Value;

use gitvault_api::response::{default_message, json_response, ApiError};
use gitvault_api::ApiConfig;

/// A JSON object that keeps its key order (serde_json's map sorts keys).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Obj(pub Vec<(String, Json)>);

/// A JSON value whose objects keep their key order.
#[derive(Clone, Debug, PartialEq)]
pub enum Json {
    V(Value),
    O(Obj),
    A(Vec<Json>),
}

impl Obj {
    pub fn put(mut self, k: &str, v: impl Into<Json>) -> Self {
        self.set(k, v);
        self
    }
    /// Ruby `Hash#[]=`: replaces in place, or appends.
    pub fn set(&mut self, k: &str, v: impl Into<Json>) {
        let v = v.into();
        match self.0.iter_mut().find(|(ek, _)| ek == k) {
            Some(e) => e.1 = v,
            None => self.0.push((k.to_owned(), v)),
        }
    }
    pub fn get(&self, k: &str) -> Option<&Json> {
        self.0.iter().find(|(ek, _)| ek == k).map(|(_, v)| v)
    }
    pub fn remove(&mut self, k: &str) -> Option<Json> {
        let i = self.0.iter().position(|(ek, _)| ek == k)?;
        Some(self.0.remove(i).1)
    }
    pub fn contains(&self, k: &str) -> bool {
        self.get(k).is_some()
    }
}

impl<T: Into<Value>> From<T> for Json {
    fn from(v: T) -> Self {
        Json::V(v.into())
    }
}
impl From<Obj> for Json {
    fn from(o: Obj) -> Self {
        Json::O(o)
    }
}

impl Json {
    pub fn arr(items: impl IntoIterator<Item = Obj>) -> Json {
        Json::A(items.into_iter().map(Json::O).collect())
    }
    /// Converts an unordered value; object keys keep serde_json's order.
    pub fn from_value(v: &Value) -> Json {
        match v {
            Value::Object(m) => Json::O(Obj(m.iter().map(|(k, v)| (k.clone(), Json::from_value(v))).collect())),
            Value::Array(a) => Json::A(a.iter().map(Json::from_value).collect()),
            other => Json::V(other.clone()),
        }
    }
    /// The plain value (object order is lost).
    pub fn to_value(&self) -> Value {
        match self {
            Json::V(v) => v.clone(),
            Json::O(o) => Value::Object(o.0.iter().map(|(k, v)| (k.clone(), v.to_value())).collect()),
            Json::A(a) => Value::Array(a.iter().map(Json::to_value).collect()),
        }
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
impl Serialize for Json {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Json::V(v) => v.serialize(s),
            Json::O(o) => o.serialize(s),
            Json::A(a) => a.serialize(s),
        }
    }
}

/// `deliver_error_data` (`app/api/app/error_dependency.rb:62-112`): message,
/// errors (when given), documentation_url, status. `errors` is whatever the
/// handler passed: strings, or model error objects.
#[derive(Clone, Debug, PartialEq)]
pub struct Fail {
    pub status: u16,
    pub message: String,
    pub errors: Option<Json>,
}

impl Fail {
    pub fn new(status: u16, message: impl Into<String>) -> Self {
        Self { status, message: message.into(), errors: None }
    }
    pub fn status(status: u16) -> Self {
        Self::new(status, default_message(status))
    }
    pub fn not_found() -> Self {
        Self::status(404)
    }
    /// `deliver_schema_validation_error!` (`error_dependency.rb:176`).
    pub fn invalid(details: &[String]) -> Self {
        Self::new(422, format!("Invalid request.\n\n{}", details.join("\n")))
    }
    /// `deliver_error 422, errors: [...]` with strings: message defaults to
    /// "Validation Failed" (`error_dependency.rb:98`).
    pub fn errors(strings: Vec<String>) -> Self {
        Self { errors: Some(Json::A(strings.into_iter().map(Json::from).collect())), ..Self::status(422) }
    }
    /// `deliver_error 422, errors: "..."` with one string (not an array;
    /// `repository_rules.rb:131`).
    pub fn error_string(s: impl Into<String>) -> Self {
        Self { errors: Some(Json::from(s.into())), ..Self::status(422) }
    }
    /// `deliver_error 422, errors: record.errors` (ActiveModel errors through
    /// `Api::Serializer.validation_errors`).
    pub fn model(errors: Vec<Obj>) -> Self {
        Self { errors: Some(Json::arr(errors)), ..Self::status(422) }
    }

    pub fn render(&self, cfg: &ApiConfig) -> Response {
        let mut body = Obj::default().put("message", self.message.as_str());
        if let Some(e) = &self.errors {
            body.set("errors", e.clone());
        }
        body.set("documentation_url", format!("{}/rest", cfg.docs_base));
        body.set("status", self.status.to_string());
        json_response(StatusCode::from_u16(self.status).expect("valid status"), &body)
    }
}

impl From<ApiError> for Fail {
    fn from(e: ApiError) -> Self {
        Fail::new(e.status.as_u16(), e.message)
    }
}

/// One `Api::Serializer.validation_errors` entry (`app/api/serializer.rb:250-286`)
/// for a message outside `ERROR_MAP`: `resource, code: custom, field,
/// message: "<field> <message>"`, or without the field for `:base`.
pub fn custom_error(resource: &str, field: &str, message: &str) -> Obj {
    let o = Obj::default().put("resource", resource).put("code", "custom");
    if field == "base" {
        o.put("message", message)
    } else {
        o.put("field", field).put("message", format!("{field} {message}"))
    }
}
