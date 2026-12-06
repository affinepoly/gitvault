//! Errors (fundamental 04).

use gitvault_core::ErrorKind;

/// A rejected API request, carrying the legacy HTTP status and message text
/// verbatim so the API layer can render it unchanged.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApiError {
    pub status: u16,
    pub message: String,
}

impl ApiError {
    pub fn new(status: u16, message: impl Into<String>) -> Self {
        Self { status, message: message.into() }
    }

    pub fn kind(&self) -> ErrorKind {
        match self.status {
            404 => ErrorKind::NotFound,
            409 => ErrorKind::Conflict,
            503 => ErrorKind::Retryable,
            500..=599 => ErrorKind::Internal,
            _ => ErrorKind::Client,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SecurityError {
    /// A reason string that is neither a reason key nor its label
    /// (legacy `ArgumentError, "Invalid reason: ..."`).
    InvalidReason(String),
    /// Request rejected with a legacy status and message.
    Api(ApiError),
    NotFound,
    /// The external service failed or is unavailable.
    Unavailable,
}

impl SecurityError {
    pub fn kind(&self) -> ErrorKind {
        match self {
            Self::InvalidReason(_) => ErrorKind::Client,
            Self::Api(e) => e.kind(),
            Self::NotFound => ErrorKind::NotFound,
            Self::Unavailable => ErrorKind::Retryable,
        }
    }
}

impl From<ApiError> for SecurityError {
    fn from(e: ApiError) -> Self {
        Self::Api(e)
    }
}
