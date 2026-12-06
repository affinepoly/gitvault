//! Error responses: `deliver_error_data` (app/api/app/error_dependency.rb:62-112)
//! with keys message, errors (optional), documentation_url, status.
//!
//! Errors use the endpoint's operation documentation URL
//! (`@documentation_url`, app/api/app/open_api.rb:44-56), as legacy does for
//! every error raised inside an operation.

use axum::http::StatusCode;
use axum::response::Response;

use gitvault_api::response::{default_message, json_response, ApiError};
use gitvault_api::ApiConfig;
use gitvault_core::error::StorageError;
use gitvault_repos::FieldError;

use crate::json::{Obj, J};

#[derive(Clone, Debug)]
pub struct Fail {
    pub status: u16,
    pub message: Option<String>,
    pub errors: Option<J>,
    /// Overrides the operation's documentation path.
    pub doc: Option<&'static str>,
}

impl Fail {
    pub fn status(status: u16) -> Self {
        Self { status, message: None, errors: None, doc: None }
    }

    pub fn new(status: u16, message: impl Into<String>) -> Self {
        Self { message: Some(message.into()), ..Self::status(status) }
    }

    pub fn not_found() -> Self {
        Self::status(404)
    }

    pub fn with_doc(mut self, doc: &'static str) -> Self {
        self.doc = Some(doc);
        self
    }

    pub fn with_errors(mut self, errors: J) -> Self {
        self.errors = Some(errors);
        self
    }

    /// 422 with ActiveModel errors (`Api::Serializer#validation_errors`).
    pub fn validation(resource: &'static str, errs: &[FieldError]) -> Self {
        Self::status(422).with_errors(validation_errors(resource, errs))
    }

    /// `deliver_schema_validation_error!` / `deliver_openapi_validation_error!`.
    pub fn invalid_request(details: &[String]) -> Self {
        Self::new(422, format!("Invalid request.\n\n{}", details.join("\n")))
    }

    pub fn render(&self, cfg: &ApiConfig, operation_doc: &str) -> Response {
        let doc = self.doc.unwrap_or(operation_doc);
        let doc = if doc.starts_with("http") { doc.to_owned() } else { format!("{}{}", cfg.docs_base, doc) };
        let mut body = Obj::new().put("message", self.message.clone().unwrap_or_else(|| default_message(self.status).to_owned()));
        if let Some(e) = &self.errors {
            body = body.put_j("errors", e.clone());
        }
        let body = body.put("documentation_url", doc).put("status", self.status.to_string());
        json_response(StatusCode::from_u16(self.status).expect("valid status"), &body)
    }
}

impl From<ApiError> for Fail {
    fn from(e: ApiError) -> Self {
        Self { status: e.status.as_u16(), message: Some(e.message), errors: None, doc: e.documentation_path }
    }
}

impl From<StorageError> for Fail {
    fn from(e: StorageError) -> Self {
        match e {
            StorageError::Unavailable | StorageError::Deadlock => Fail::status(503),
            _ => Fail::status(500),
        }
    }
}

/// `ERROR_MAP` (error_dependency.rb:11).
fn error_code(message: &str) -> Option<&'static str> {
    match message {
        "has already been taken" => Some("already_exists"),
        "is invalid" => Some("invalid"),
        "can't be blank" => Some("missing_field"),
        _ => None,
    }
}

/// `Api::Serializer#validation_errors` (app/api/serializer.rb:250-286).
pub fn validation_errors(resource: &'static str, errs: &[FieldError]) -> J {
    J::A(
        errs.iter()
            .map(|e| {
                let o = Obj::new().put("resource", resource);
                let o = match error_code(&e.message) {
                    Some(code) => o.put("code", code).put("field", e.field),
                    None if e.field == "base" => o.put("code", "custom").put("message", e.message.as_str()),
                    None => o.put("code", "custom").put("field", e.field).put("message", format!("{} {}", e.field, e.message)),
                };
                J::O(o)
            })
            .collect(),
    )
}
