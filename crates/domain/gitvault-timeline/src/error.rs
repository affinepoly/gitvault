//! Closed error enums for the timeline domain (fundamental 04).

use std::fmt;

use gitvault_core::error::{ErrorKind, StorageError};

/// A failed model validation: `attribute` plus the legacy message, so
/// `full_message()` reproduces Rails' `errors.full_messages` text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldError {
    /// Rails attribute name (`body`, `content`, `subject`, `base`, ...).
    pub attribute: &'static str,
    pub message: String,
}

impl FieldError {
    pub fn new(attribute: &'static str, message: impl Into<String>) -> Self {
        Self { attribute, message: message.into() }
    }

    /// Rails `full_message`: `"Body cannot be blank"`; `base` errors are bare.
    pub fn full_message(&self) -> String {
        if self.attribute == "base" {
            return self.message.clone();
        }
        let mut human = self.attribute.replace('_', " ");
        if let Some(first) = human.get_mut(0..1) {
            first.make_ascii_uppercase();
        }
        format!("{human} {}", self.message)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TimelineError {
    /// One or more validation failures (legacy `record.errors`).
    Invalid(Vec<FieldError>),
    /// The comment, event or subject does not exist (or is not visible).
    NotFound,
    /// The subject's conversation is locked (reactions are refused).
    Locked,
    /// A cursor the client sent could not be decoded
    /// (legacy `Platform::Errors::Cursor`).
    BadCursor,
    Storage(StorageError),
}

impl TimelineError {
    pub fn kind(&self) -> ErrorKind {
        match self {
            TimelineError::Invalid(_) | TimelineError::BadCursor => ErrorKind::Client,
            TimelineError::Locked => ErrorKind::Client,
            TimelineError::NotFound => ErrorKind::NotFound,
            TimelineError::Storage(StorageError::Conflict { .. }) => ErrorKind::Conflict,
            TimelineError::Storage(StorageError::Deadlock | StorageError::Unavailable) => ErrorKind::Retryable,
            TimelineError::Storage(_) => ErrorKind::Internal,
        }
    }
}

impl From<StorageError> for TimelineError {
    fn from(e: StorageError) -> Self {
        TimelineError::Storage(e)
    }
}

impl fmt::Display for TimelineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TimelineError::Invalid(errs) => {
                let msgs: Vec<String> = errs.iter().map(FieldError::full_message).collect();
                write!(f, "validation failed: {}", msgs.join(", "))
            }
            TimelineError::NotFound => f.write_str("not found"),
            TimelineError::Locked => f.write_str("conversation is locked"),
            TimelineError::BadCursor => f.write_str("invalid cursor"),
            TimelineError::Storage(_) => f.write_str("storage error"),
        }
    }
}

impl std::error::Error for TimelineError {}
