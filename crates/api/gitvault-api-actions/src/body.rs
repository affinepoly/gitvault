//! Request body parsing in the legacy shapes (`receive_with_schema` /
//! `receive_with_openapi`).

use serde_json::{Map, Value};

use gitvault_api::response::ApiError;

/// The JSON object body. An empty body is `{}`; invalid JSON or a
/// non-object is 400 "Problems parsing JSON".
pub fn object(body: &[u8]) -> Result<Map<String, Value>, ApiError> {
    if body.iter().all(u8::is_ascii_whitespace) {
        return Ok(Map::new());
    }
    match serde_json::from_slice::<Value>(body) {
        Ok(Value::Object(m)) => Ok(m),
        _ => Err(ApiError::new(400, "Problems parsing JSON")),
    }
}

/// The schema message for a missing required key.
pub fn missing(key: &str) -> ApiError {
    ApiError::validation(format!("Invalid request.\n\n\"{key}\" wasn't supplied."))
}

/// The schema message for a value of the wrong type.
pub fn wrong_type(key: &str, v: &Value, expected: &str) -> ApiError {
    ApiError::validation(format!("Invalid request.\n\nFor '{key}', {v} is not {expected}."))
}

pub fn req_str<'a>(m: &'a Map<String, Value>, key: &str) -> Result<&'a str, ApiError> {
    match m.get(key) {
        None => Err(missing(key)),
        Some(Value::String(s)) => Ok(s),
        Some(v) => Err(wrong_type(key, v, "a string")),
    }
}

pub fn opt_str<'a>(m: &'a Map<String, Value>, key: &str) -> Result<Option<&'a str>, ApiError> {
    match m.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s)),
        Some(v) => Err(wrong_type(key, v, "a string")),
    }
}

pub fn opt_bool(m: &Map<String, Value>, key: &str) -> Result<Option<bool>, ApiError> {
    match m.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(*b)),
        Some(v) => Err(wrong_type(key, v, "a boolean")),
    }
}

pub fn req_u32(m: &Map<String, Value>, key: &str) -> Result<u32, ApiError> {
    match m.get(key) {
        None => Err(missing(key)),
        Some(v) => v.as_u64().and_then(|n| u32::try_from(n).ok()).ok_or_else(|| wrong_type(key, v, "an integer")),
    }
}

pub fn req_str_list(m: &Map<String, Value>, key: &str) -> Result<Vec<String>, ApiError> {
    match m.get(key) {
        None => Err(missing(key)),
        Some(Value::Array(a)) => a
            .iter()
            .map(|v| v.as_str().map(str::to_owned).ok_or_else(|| wrong_type(key, v, "a string")))
            .collect(),
        Some(v) => Err(wrong_type(key, v, "an array")),
    }
}
