//! Error responses: plain `ApiError`s, and the `errors:` variant of
//! `deliver_error` (`app/api/app/error_dependency.rb:62-112`), whose body is
//! message, errors, documentation_url, status.

use axum::http::StatusCode;
use axum::response::Response;
use serde::Serialize;
use serde_json::{Map, Value};

use gitvault_api::response::{default_message, json_response, ApiError};
use gitvault_api::ApiConfig;
use gitvault_issues::{IssueError, ValidationError};

#[derive(Debug)]
pub enum Failure {
    Api(ApiError),
    Errors { status: u16, message: Option<String>, errors: Vec<ErrorEntry> },
}

pub type Result<T> = std::result::Result<T, Failure>;

impl From<ApiError> for Failure {
    fn from(e: ApiError) -> Self {
        Self::Api(e)
    }
}

/// One entry of `errors`. Field order follows the Ruby hashes: `api_error`
/// puts its options (message, value) before resource, field, code
/// (error_dependency.rb:37); `validation_errors` gives resource, code, field,
/// message (`app/api/serializer.rb:262-283`).
#[derive(Clone, Debug, Serialize)]
#[serde(untagged)]
pub enum ErrorEntry {
    Api {
        #[serde(skip_serializing_if = "Option::is_none")]
        message: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        value: Option<Value>,
        resource: &'static str,
        field: &'static str,
        code: &'static str,
    },
    Model {
        resource: &'static str,
        code: &'static str,
        #[serde(skip_serializing_if = "Option::is_none")]
        field: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        message: Option<String>,
    },
}

#[derive(Serialize)]
struct Body<'a> {
    message: &'a str,
    errors: &'a [ErrorEntry],
    documentation_url: String,
    status: String,
}

impl Failure {
    pub fn render(&self, cfg: &ApiConfig) -> Response {
        match self {
            Self::Api(e) => e.render(cfg),
            Self::Errors { status, message, errors } => json_response(
                StatusCode::from_u16(*status).expect("valid status"),
                &Body {
                    message: message.as_deref().unwrap_or(default_message(*status)),
                    errors,
                    documentation_url: format!("{}/rest", cfg.docs_base),
                    status: status.to_string(),
                },
            ),
        }
    }
}

pub fn not_found() -> Failure {
    ApiError::not_found().into()
}

pub fn msg(status: u16, message: impl Into<String>) -> Failure {
    ApiError::new(status, message).into()
}

/// `deliver_error! 422, errors: [api_error(resource, field, code, value:)]`.
pub fn api_error(resource: &'static str, field: &'static str, code: &'static str, value: Option<Value>) -> Failure {
    Failure::Errors {
        status: 422,
        message: None,
        errors: vec![ErrorEntry::Api { message: None, value, resource, field, code }],
    }
}

/// `Api::Serializer.validation_errors(model.errors)`.
pub fn model_entry(resource: &'static str, e: &ValidationError) -> ErrorEntry {
    let code = match e.message.as_str() {
        "has already been taken" => Some("already_exists"),
        "is invalid" => Some("invalid"),
        "can't be blank" => Some("missing_field"),
        _ => None,
    };
    match code {
        Some(code) => ErrorEntry::Model { resource, code, field: Some(e.field.to_owned()), message: None },
        None if e.field == "base" => ErrorEntry::Model { resource, code: "custom", field: None, message: Some(e.message.clone()) },
        None => ErrorEntry::Model {
            resource,
            code: "custom",
            field: Some(e.field.to_owned()),
            message: Some(format!("{} {}", e.field, e.message)),
        },
    }
}

/// `deliver_error 422, errors: model.errors` for a domain error; other
/// domain errors map to 404 (hidden) or 5xx.
pub fn domain(resource: &'static str, e: IssueError) -> Failure {
    match e {
        IssueError::Invalid(v) => Failure::Errors {
            status: 422,
            message: None,
            errors: v.iter().map(|e| model_entry(resource, e)).collect(),
        },
        IssueError::Forbidden | IssueError::NotFound => not_found(),
        IssueError::Storage(s) => ApiError::from_service(&s.into()).into(),
    }
}

/// Storage failures on reads.
pub fn internal(e: IssueError) -> Failure {
    domain("Issue", e)
}

/// `Invalid request.\n\n<detail>` (schema validation).
pub fn invalid_request(detail: &str) -> Failure {
    ApiError::validation(format!("Invalid request.\n\n{detail}")).into()
}

/// A JSON object body; an empty body is `{}`, as Rack reads it.
pub fn parse_object(body: &[u8]) -> Result<Map<String, Value>> {
    if body.iter().all(u8::is_ascii_whitespace) {
        return Ok(Map::new());
    }
    match serde_json::from_slice::<Value>(body) {
        Ok(Value::Object(m)) => Ok(m),
        Ok(_) => Err(invalid_request("Request body must be a JSON object.")),
        Err(_) => Err(msg(400, "Problems parsing JSON")),
    }
}

/// Any JSON body (label endpoints accept a bare array).
pub fn parse_value(body: &[u8]) -> Result<Value> {
    if body.iter().all(u8::is_ascii_whitespace) {
        return Ok(Value::Object(Map::new()));
    }
    serde_json::from_slice(body).map_err(|_| msg(400, "Problems parsing JSON"))
}

/// Optional string; `null` is absent.
pub fn opt_string(data: &Map<String, Value>, key: &str) -> Result<Option<String>> {
    match data.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(_) => Err(invalid_request(&format!("\"{key}\" must be a string."))),
    }
}
