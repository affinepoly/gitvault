//! Errors (fundamental 04): one closed enum with `kind()`.

use std::fmt;

use gitvault_core::{ErrorKind, StorageError};

/// One failed validation, shaped like an ActiveRecord error: the attribute and
/// the legacy message text (rendered by legacy as `"#{Attr} #{message}"`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValidationError {
    pub field: &'static str,
    pub message: String,
}

impl ValidationError {
    pub fn new(field: &'static str, message: impl Into<String>) -> Self {
        Self { field, message: message.into() }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IssueError {
    /// Input failed validation; never empty.
    Invalid(Vec<ValidationError>),
    /// The actor's access does not allow the action.
    Forbidden,
    /// No such issue, label or milestone in the repository.
    NotFound,
    Storage(StorageError),
}

impl IssueError {
    pub fn invalid(field: &'static str, message: impl Into<String>) -> Self {
        Self::Invalid(vec![ValidationError::new(field, message)])
    }

    pub fn kind(&self) -> ErrorKind {
        match self {
            Self::Invalid(_) => ErrorKind::Client,
            // Hidden as not found, like `ServiceError::Unauthorized`.
            Self::Forbidden | Self::NotFound => ErrorKind::NotFound,
            Self::Storage(StorageError::Conflict { .. }) => ErrorKind::Conflict,
            Self::Storage(StorageError::Deadlock | StorageError::Unavailable) => ErrorKind::Retryable,
            Self::Storage(StorageError::Other(_)) => ErrorKind::Internal,
        }
    }

    /// The validation errors, if this is `Invalid`.
    pub fn validation(&self) -> &[ValidationError] {
        match self {
            Self::Invalid(v) => v,
            _ => &[],
        }
    }
}

impl From<StorageError> for IssueError {
    fn from(e: StorageError) -> Self {
        Self::Storage(e)
    }
}

impl fmt::Display for IssueError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid(v) => {
                let parts: Vec<String> = v.iter().map(|e| format!("{} {}", e.field, e.message)).collect();
                write!(f, "invalid: {}", parts.join(", "))
            }
            Self::Forbidden => f.write_str("forbidden"),
            Self::NotFound => f.write_str("not found"),
            Self::Storage(e) => write!(f, "storage: {e:?}"),
        }
    }
}

impl std::error::Error for IssueError {}

/// Collects validation errors and turns them into a result.
#[derive(Default)]
pub(crate) struct Errors(Vec<ValidationError>);

impl Errors {
    pub(crate) fn add(&mut self, field: &'static str, message: impl Into<String>) {
        self.0.push(ValidationError::new(field, message));
    }
    pub(crate) fn finish(self) -> Result<(), IssueError> {
        if self.0.is_empty() {
            Ok(())
        } else {
            Err(IssueError::Invalid(self.0))
        }
    }
}
