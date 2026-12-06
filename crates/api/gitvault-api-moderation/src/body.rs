//! Ordered JSON bodies, legacy error bodies, and the request schema checks
//! (`interaction-limit.json`, `user.json` `block`/`unblock` links).
//!
//! Schema messages follow the `json_schema` gem (vendored
//! json_schema-0.20.9 `validator.rb`): per property `enum` then `type`;
//! for objects `additionalProperties` before `properties` and `required`.
//! Joined under `Invalid request.` (`deliver_schema_validation_error!`,
//! app/api/app/error_dependency.rb:176-182).

use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use serde_json::value::RawValue;
use serde_json::{Map, Value};

use gitvault_api::response::ApiError;
use gitvault_api::ApiConfig;
use gitvault_moderation::interaction::{Expiry, LimitInput, Restriction};

/// An object whose keys keep insertion order.
#[derive(Default)]
pub struct Obj(Vec<(&'static str, Box<RawValue>)>);

pub fn raw<T: Serialize + ?Sized>(v: &T) -> Box<RawValue> {
    serde_json::value::to_raw_value(v).expect("serializable")
}

impl Obj {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn set<T: Serialize + ?Sized>(mut self, k: &'static str, v: &T) -> Self {
        self.0.push((k, raw(v)));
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

/// A handler failure: a plain `ApiError`, or a `deliver_error!` with an
/// `errors:` string (`deliver_error_data`, error_dependency.rb:59-115):
/// `{message, errors, documentation_url, status}`.
#[derive(Debug)]
pub enum Fail {
    Api(ApiError),
    WithErrors { status: u16, errors: String },
}

impl From<ApiError> for Fail {
    fn from(e: ApiError) -> Self {
        Fail::Api(e)
    }
}

impl Fail {
    pub fn render(&self, cfg: &ApiConfig) -> Response {
        match self {
            Fail::Api(e) => e.render(cfg),
            Fail::WithErrors { status, errors } => {
                let body = Obj::new()
                    .set("message", gitvault_api::response::default_message(*status))
                    .set("errors", errors)
                    .set("documentation_url", &format!("{}/rest", cfg.docs_base))
                    .set("status", &status.to_string());
                json(StatusCode::from_u16(*status).expect("valid status"), &body)
            }
        }
    }
}

fn bad_json() -> ApiError {
    ApiError::new(400, "Problems parsing JSON")
}

fn invalid(errs: &[String]) -> ApiError {
    ApiError::validation(format!("Invalid request.\n\n{}", errs.join("\n")))
}

/// `receive`: blank is no data; malformed JSON is 400 (input_dependency.rb:161-179).
pub fn parse(raw: &[u8]) -> Result<Option<Value>, ApiError> {
    if raw.iter().all(u8::is_ascii_whitespace) {
        return Ok(None);
    }
    serde_json::from_slice(raw).map(Some).map_err(|_| bad_json())
}

/// Ruby `inspect` for parsed JSON (Ruby 3.4+ hash style).
pub fn inspect(v: &Value) -> String {
    match v {
        Value::Null => "nil".into(),
        Value::Array(a) => format!("[{}]", a.iter().map(inspect).collect::<Vec<_>>().join(", ")),
        Value::Object(m) => {
            if m.is_empty() {
                "{}".into()
            } else {
                format!(
                    "{{{}}}",
                    m.iter().map(|(k, v)| format!("{} => {}", Value::String(k.clone()), inspect(v))).collect::<Vec<_>>().join(", ")
                )
            }
        }
        other => other.to_string(),
    }
}

/// Ruby `to_s` (string interpolation) for parsed JSON.
fn to_s(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        other => inspect(other),
    }
}

/// `additionalProperties: false`: sorted, quoted keys.
fn permitted_keys(m: &Map<String, Value>, allowed: &[&str]) -> Option<String> {
    let mut extra: Vec<&String> = m.keys().filter(|k| !allowed.contains(&k.as_str())).collect();
    extra.sort();
    match extra.as_slice() {
        [] => None,
        [one] => Some(format!("{one:?} is not a permitted key.")),
        many => Some(format!("{} are not permitted keys.", many.iter().map(|k| format!("{k:?}")).collect::<Vec<_>>().join(", "))),
    }
}

fn enum_list(names: &[&str]) -> String {
    format!("[{}]", names.iter().map(|n| format!("{n:?}")).collect::<Vec<_>>().join(", "))
}

fn check_enum(errs: &mut Vec<String>, m: &Map<String, Value>, key: &str, names: &[&str]) {
    if let Some(v) = m.get(key) {
        if !v.as_str().is_some_and(|s| names.contains(&s)) {
            errs.push(format!("{} is not a member of {}.", to_s(v), enum_list(names)));
        }
        if !v.is_string() {
            errs.push(format!("For 'properties/{key}', {} is not a string.", inspect(v)));
        }
    }
}

/// `receive_with_schema("interaction-limit", "update-for-*")`: `limit`
/// (required) and `expiry`, nothing else; then `limit_name` and
/// `limit_expiry` (interaction_limits.rb:507-523).
pub fn limit_body(raw: &[u8]) -> Result<(Option<LimitInput>, Option<Expiry>), ApiError> {
    let m = match parse(raw)? {
        None | Some(Value::Null) => Map::new(),
        Some(Value::Object(m)) => m,
        Some(other) => return Err(invalid(&[format!("For 'properties', {} is not an object.", inspect(&other))])),
    };
    let mut errs = Vec::new();
    errs.extend(permitted_keys(&m, &["limit", "expiry"]));
    check_enum(&mut errs, &m, "limit", &Restriction::API_NAMES);
    check_enum(&mut errs, &m, "expiry", &Expiry::API_NAMES);
    if !m.contains_key("limit") {
        errs.push("\"limit\" wasn't supplied.".into());
    }
    if !errs.is_empty() {
        return Err(invalid(&errs));
    }
    let limit = m.get("limit").and_then(Value::as_str).and_then(LimitInput::from_api);
    let expiry = Expiry::from_api(m.get("expiry").and_then(Value::as_str));
    Ok((limit, expiry))
}

/// `receive_with_schema("interaction-limit", "delete-for-*")`: `type: "null"`.
pub fn null_body(raw: &[u8]) -> Result<(), ApiError> {
    match parse(raw)? {
        None | Some(Value::Null) => Ok(()),
        Some(other) => {
            let mut errs = vec![format!("For 'properties', {} is not a null.", inspect(&other))];
            if let Value::Object(m) = &other {
                errs.extend(permitted_keys(m, &[]));
            }
            Err(invalid(&errs))
        }
    }
}

/// `user.json` `unblock`/`unblock-in-org`: `type: ["null", "object"]`, no
/// properties. `validate` is false for the `block` links, which skip
/// validation (user_blocking.rb:41,112): only malformed JSON fails.
pub fn null_or_empty_object(raw: &[u8], validate: bool) -> Result<(), ApiError> {
    let v = parse(raw)?;
    if !validate {
        return Ok(());
    }
    match v {
        None | Some(Value::Null) => Ok(()),
        Some(Value::Object(m)) => match permitted_keys(&m, &[]) {
            None => Ok(()),
            Some(e) => Err(invalid(&[e])),
        },
        Some(other) => Err(invalid(&[format!("For 'properties', {} is not a null or object.", inspect(&other))])),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limit_messages() {
        let e = limit_body(br#"{"limit": 5, "x": 1}"#).unwrap_err();
        assert_eq!(
            e.message,
            "Invalid request.\n\n\"x\" is not a permitted key.\n5 is not a member of [\"existing_users\", \"contributors_only\", \"collaborators_only\"].\nFor 'properties/limit', 5 is not a string."
        );
        assert_eq!(limit_body(b"").unwrap_err().message, "Invalid request.\n\n\"limit\" wasn't supplied.");
        assert_eq!(
            limit_body(br#"{"limit":"existing_users"}"#).unwrap(),
            (Some(LimitInput::Limit(Restriction::SockpuppetDisallowed)), Some(Expiry::OneDay))
        );
        assert_eq!(limit_body(b"{").unwrap_err().status.as_u16(), 400);
        assert_eq!(null_body(br#"{"a":1}"#).unwrap_err().message, "Invalid request.\n\nFor 'properties', {\"a\" => 1} is not a null.\n\"a\" is not a permitted key.");
    }
}
