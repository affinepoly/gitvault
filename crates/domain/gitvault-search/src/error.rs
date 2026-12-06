//! Errors (fundamental 04).

use std::fmt;

use gitvault_core::ErrorKind;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SearchError {
    /// The query is invalid; the message is the legacy `invalid_reason`,
    /// sent as a 422 `errors[].message`.
    Invalid(String),
    /// Past the result window (legacy `MaxOffsetError`), sent as a 422 `message`.
    MaxOffset(String),
    /// Page arithmetic overflow, sent as a 422 `message`.
    Pagination(String),
    /// The backend timed out or is unavailable.
    Unavailable,
    /// A backend defect; logged, never shown.
    Backend(String),
}

impl SearchError {
    pub fn kind(&self) -> ErrorKind {
        match self {
            Self::Invalid(_) | Self::MaxOffset(_) | Self::Pagination(_) => ErrorKind::Client,
            Self::Unavailable => ErrorKind::Retryable,
            Self::Backend(_) => ErrorKind::Internal,
        }
    }

    pub fn message(&self) -> &str {
        match self {
            Self::Invalid(m) | Self::MaxOffset(m) | Self::Pagination(m) => m,
            Self::Unavailable => "Search is unavailable",
            Self::Backend(_) => "internal server error",
        }
    }
}

impl fmt::Display for SearchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.message())
    }
}

impl std::error::Error for SearchError {}
