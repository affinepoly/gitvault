//! Handler results: legacy error bodies, including `deliver_error! status,
//! errors: "..."`, which carries the text in `errors` under the status's
//! default message.

use std::future::Future;

use axum::response::Response;

use gitvault_actions::ActionsError;
use gitvault_api::response::{default_message, ApiError};
use gitvault_api::ApiConfig;

use crate::access::{domain, error_with_errors};

/// Why a handler did not answer normally.
#[derive(Debug)]
pub enum Fail {
    /// `deliver_error! status, message: ...`.
    Api(ApiError),
    /// `deliver_error! status, errors: text`.
    Errors {
        /// The status.
        status: u16,
        /// The `errors` text.
        text: String,
    },
}

impl From<ApiError> for Fail {
    fn from(e: ApiError) -> Self {
        Self::Api(e)
    }
}

impl Fail {
    /// `deliver_error! status, errors: text`.
    ///
    /// # Parameters:
    /// - `status`: the status.
    /// - `text`: the `errors` text.
    ///
    /// # Returns
    /// The failure.
    pub fn errors(status: u16, text: impl Into<String>) -> Self {
        Self::Errors { status, text: text.into() }
    }

    /// A domain error where legacy puts the message in `errors`: conflicts
    /// (409) and validation failures (422) carry the text in `errors`; the
    /// rest render as usual.
    ///
    /// # Parameters:
    /// - `e`: the domain error.
    ///
    /// # Returns
    /// The failure.
    pub fn in_errors(e: ActionsError) -> Self {
        match e {
            ActionsError::StateConflict(m) => Self::errors(409, m),
            ActionsError::Invalid(m) => Self::errors(422, m),
            other => Self::Api(domain(other)),
        }
    }

    /// The response.
    ///
    /// # Parameters:
    /// - `cfg`: the API configuration (documentation URL).
    ///
    /// # Returns
    /// The legacy error body.
    pub fn render(&self, cfg: &ApiConfig) -> Response {
        match self {
            Self::Api(e) => e.render(cfg),
            Self::Errors { status, text } => error_with_errors(cfg, *status, default_message(*status), text),
        }
    }
}

/// Runs handlers.
pub struct Reply;

impl Reply {
    /// Renders a handler's result.
    ///
    /// # Parameters:
    /// - `cfg`: the API configuration.
    /// - `f`: the handler body.
    ///
    /// # Returns
    /// The response, or the failure's legacy body.
    pub async fn run(cfg: &ApiConfig, f: impl Future<Output = Result<Response, Fail>>) -> Response {
        match f.await {
            Ok(r) => r,
            Err(e) => e.render(cfg),
        }
    }
}
