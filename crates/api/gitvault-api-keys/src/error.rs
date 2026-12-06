//! Error bodies (`deliver_error_data`, `app/api/app/error_dependency.rb:62-110`):
//! `message`, `errors` (when present), `documentation_url`, `status`.

use axum::http::StatusCode;
use axum::response::Response;
use serde::Serialize;

use gitvault_api::response::{default_message, json_response};
use gitvault_core::StorageError;
use gitvault_keys::validate::Errors;

/// Where `documentation_url` points.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Doc {
    /// A path under the docs site.
    Path(&'static str),
    /// A full URL (the LDAP sync article).
    Absolute(String),
}

/// One entry of `errors` (`Api::Serializer.validation_errors`):
/// resource, code, field, message.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ErrorEntry {
    pub resource: &'static str,
    pub code: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub field: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

/// `validation_errors(model.errors)`: `ERROR_MAP` messages become codes,
/// `base` errors keep their message, others read `"<field> <message>"`.
pub fn entries(resource: &'static str, errors: &Errors) -> Vec<ErrorEntry> {
    errors
        .0
        .iter()
        .map(|e| {
            let field = e.attr.name();
            let code = match e.message.as_str() {
                "has already been taken" => Some("already_exists"),
                "is invalid" => Some("invalid"),
                "can't be blank" => Some("missing_field"),
                _ => None,
            };
            match code {
                Some(code) => ErrorEntry { resource, code, field: Some(field), message: None },
                None if field == "base" => ErrorEntry { resource, code: "custom", field: None, message: Some(e.message.clone()) },
                None => ErrorEntry { resource, code: "custom", field: Some(field), message: Some(format!("{field} {}", e.message)) },
            }
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyError {
    pub status: u16,
    pub message: String,
    pub errors: Option<Vec<ErrorEntry>>,
    pub doc: Doc,
}

#[derive(Serialize)]
struct Body<'a> {
    message: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    errors: Option<&'a [ErrorEntry]>,
    documentation_url: String,
    status: String,
}

impl KeyError {
    pub fn new(status: u16, message: impl Into<String>, doc: &'static str) -> Self {
        Self { status, message: message.into(), errors: None, doc: Doc::Path(doc) }
    }

    pub fn status(status: u16, doc: &'static str) -> Self {
        Self::new(status, default_message(status), doc)
    }

    pub fn validation(resource: &'static str, errors: &Errors, doc: &'static str) -> Self {
        Self { status: 422, message: "Validation Failed".into(), errors: Some(entries(resource, errors)), doc: Doc::Path(doc) }
    }

    /// Storage failures: unavailable stores are 503, the rest 500.
    pub fn storage(e: &StorageError, doc: &'static str) -> Self {
        match e {
            StorageError::Unavailable | StorageError::Deadlock => Self::status(503, doc),
            _ => Self::status(500, doc),
        }
    }

    pub fn render(&self, docs_base: &str) -> Response {
        let documentation_url = match &self.doc {
            Doc::Path(p) => format!("{docs_base}{p}"),
            Doc::Absolute(u) => u.clone(),
        };
        let body = Body {
            message: &self.message,
            errors: self.errors.as_deref(),
            documentation_url,
            status: self.status.to_string(),
        };
        json_response(StatusCode::from_u16(self.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR), &body)
    }
}
