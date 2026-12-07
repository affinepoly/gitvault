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

/// Further body readers, in the same schema messages.
pub struct Json;

impl Json {
    /// A required boolean.
    ///
    /// # Parameters:
    /// - `m`: the body.
    /// - `key`: the key.
    ///
    /// # Returns
    /// The value.
    ///
    /// # Errors
    /// The schema's 422 when missing or not a boolean.
    pub fn req_bool(m: &Map<String, Value>, key: &str) -> Result<bool, ApiError> {
        opt_bool(m, key)?.ok_or_else(|| missing(key))
    }

    /// An optional array of strings.
    ///
    /// # Parameters:
    /// - `m`: the body.
    /// - `key`: the key.
    ///
    /// # Returns
    /// The strings, or `None` when absent or null.
    ///
    /// # Errors
    /// The schema's 422 for another type.
    pub fn opt_str_list(m: &Map<String, Value>, key: &str) -> Result<Option<Vec<String>>, ApiError> {
        match m.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(_) => req_str_list(m, key).map(Some),
        }
    }

    /// An optional array of integer ids.
    ///
    /// # Parameters:
    /// - `m`: the body.
    /// - `key`: the key.
    ///
    /// # Returns
    /// The ids, or `None` when absent or null.
    ///
    /// # Errors
    /// The schema's 422 for another type.
    pub fn opt_ids(m: &Map<String, Value>, key: &str) -> Result<Option<Vec<u64>>, ApiError> {
        match m.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::Array(a)) => {
                a.iter().map(|v| v.as_u64().ok_or_else(|| wrong_type(key, v, "an integer"))).collect::<Result<_, _>>().map(Some)
            }
            Some(v) => Err(wrong_type(key, v, "an array")),
        }
    }

    /// A required array of integer ids.
    ///
    /// # Parameters:
    /// - `m`: the body.
    /// - `key`: the key.
    ///
    /// # Returns
    /// The ids.
    ///
    /// # Errors
    /// The schema's 422 when missing or of another type.
    pub fn req_ids(m: &Map<String, Value>, key: &str) -> Result<Vec<u64>, ApiError> {
        Self::opt_ids(m, key)?.ok_or_else(|| missing(key))
    }
}
