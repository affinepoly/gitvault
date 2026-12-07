//! The engine's error type. Messages are safe to show to the caller: they
//! never contain token or secret values.

use std::fmt;

use gitvault_core::StorageError;

/// Why an engine call failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EngineError {
    /// No such row, or the caller may not know it exists.
    NotFound,
    /// The credential is missing, unknown, expired or revoked.
    Unauthorized,
    /// The caller is known but may not do this.
    Forbidden(String),
    /// The request is malformed.
    Invalid(String),
    /// The row is not in a state that allows this (for example a job that
    /// another runner acquired).
    Conflict(String),
    /// The store failed.
    Storage(StorageError),
    /// Anything else; logged, shown as a generic failure.
    Internal(String),
}

impl EngineError {
    /// A malformed request.
    ///
    /// # Parameters:
    /// - `message`: what is wrong.
    ///
    /// # Returns
    /// [`EngineError::Invalid`].
    pub fn invalid(message: impl Into<String>) -> Self {
        Self::Invalid(message.into())
    }

    /// A refused request.
    ///
    /// # Parameters:
    /// - `message`: why.
    ///
    /// # Returns
    /// [`EngineError::Forbidden`].
    pub fn forbidden(message: impl Into<String>) -> Self {
        Self::Forbidden(message.into())
    }

    /// A state conflict.
    ///
    /// # Parameters:
    /// - `message`: what conflicts.
    ///
    /// # Returns
    /// [`EngineError::Conflict`].
    pub fn conflict(message: impl Into<String>) -> Self {
        Self::Conflict(message.into())
    }

    /// The HTTP status this error maps to.
    ///
    /// # Returns
    /// 404, 401, 403, 422, 409, 503 or 500.
    pub fn status(&self) -> u16 {
        match self {
            Self::NotFound => 404,
            Self::Unauthorized => 401,
            Self::Forbidden(_) => 403,
            Self::Invalid(_) => 422,
            Self::Conflict(_) => 409,
            Self::Storage(StorageError::Unavailable | StorageError::Deadlock) => 503,
            Self::Storage(_) | Self::Internal(_) => 500,
        }
    }

    /// The message shown to the caller.
    ///
    /// # Returns
    /// The message; internal and storage details are not shown.
    pub fn public_message(&self) -> String {
        match self {
            Self::NotFound => "Not Found".into(),
            Self::Unauthorized => "Bad credentials".into(),
            Self::Forbidden(m) | Self::Invalid(m) | Self::Conflict(m) => m.clone(),
            Self::Storage(_) | Self::Internal(_) => "Internal error".into(),
        }
    }
}

impl EngineError {
    /// The error as the Actions ports report upstream failures.
    ///
    /// # Returns
    /// The status and public message.
    pub fn into_upstream(self) -> gitvault_actions::ports::Upstream {
        gitvault_actions::ports::Upstream { status: self.status(), message: Some(self.public_message()) }
    }
}

impl From<StorageError> for EngineError {
    fn from(e: StorageError) -> Self {
        Self::Storage(e)
    }
}

impl fmt::Display for EngineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Storage(e) => write!(f, "storage: {e:?}"),
            Self::Internal(m) => write!(f, "internal: {m}"),
            other => f.write_str(&other.public_message()),
        }
    }
}

impl std::error::Error for EngineError {}
