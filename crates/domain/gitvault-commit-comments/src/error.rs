//! Closed error enum (fundamental 04).

use std::fmt;

use gitvault_core::error::{ErrorKind, StorageError};
use gitvault_timeline::error::FieldError;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommitCommentError {
    /// Model validation failed (legacy `comment.errors`), in legacy order.
    Invalid(Vec<FieldError>),
    /// The comment or reaction does not exist.
    NotFound,
    Storage(StorageError),
}

impl CommitCommentError {
    pub fn kind(&self) -> ErrorKind {
        match self {
            Self::Invalid(_) => ErrorKind::Client,
            Self::NotFound => ErrorKind::NotFound,
            Self::Storage(StorageError::Conflict { .. }) => ErrorKind::Conflict,
            Self::Storage(StorageError::Deadlock | StorageError::Unavailable) => ErrorKind::Retryable,
            Self::Storage(_) => ErrorKind::Internal,
        }
    }
}

impl From<StorageError> for CommitCommentError {
    fn from(e: StorageError) -> Self {
        Self::Storage(e)
    }
}

impl fmt::Display for CommitCommentError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid(errs) => {
                let msgs: Vec<String> = errs.iter().map(FieldError::full_message).collect();
                write!(f, "validation failed: {}", msgs.join(", "))
            }
            Self::NotFound => f.write_str("not found"),
            Self::Storage(_) => f.write_str("storage error"),
        }
    }
}

impl std::error::Error for CommitCommentError {}
