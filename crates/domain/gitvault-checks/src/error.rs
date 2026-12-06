//! Error model (fundamental 04): one closed enum for the crate.

use std::fmt;

use gitvault_core::{ErrorKind, StorageError};

/// A validation failure. `field` is the legacy ActiveModel attribute (or
/// `"base"`), `message` the legacy message text, so the API layer can render the
/// same `errors` array.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Invalid {
    pub field: &'static str,
    pub message: String,
}

impl Invalid {
    pub fn new(field: &'static str, message: impl Into<String>) -> Self {
        Self { field, message: message.into() }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChecksError {
    /// One or more validation errors, in the order legacy adds them.
    Invalid(Vec<Invalid>),
    /// `CheckSuite::NotRerequestableError` (check_suite.rb:9).
    NotRerequestable,
    /// `CheckSuite::AlreadyRerunningError` (check_suite.rb:10).
    AlreadyRerunning,
    /// `ExpiredWorkflowRunError` raised by `CheckSuite#rerequest` (check_suite.rb:413).
    ExpiredWorkflowRun,
    /// `CheckSuite::MissingWorkflowRunError` (check_suite.rb:12).
    MissingWorkflowRun,
    /// `CheckSuite::DisabledWorkflowError` (check_suite.rb:11).
    DisabledWorkflow,
    /// `CheckRun#rerequest` on a suite whose runs are not rerunnable
    /// (check_run.rb:679-691; legacy raises a bare RuntimeError).
    CheckRunsNotRerunnable,
    /// Deleting an active deployment that is not alone in its environment
    /// (app/api/deployments.rb:127-129).
    ActiveDeploymentNotDeletable,
    NotFound,
    Storage(StorageError),
}

impl ChecksError {
    pub fn invalid(field: &'static str, message: impl Into<String>) -> Self {
        Self::Invalid(vec![Invalid::new(field, message)])
    }

    pub fn kind(&self) -> ErrorKind {
        match self {
            Self::Invalid(_)
            | Self::NotRerequestable
            | Self::ExpiredWorkflowRun
            | Self::MissingWorkflowRun
            | Self::DisabledWorkflow
            | Self::CheckRunsNotRerunnable
            | Self::ActiveDeploymentNotDeletable => ErrorKind::Client,
            Self::AlreadyRerunning => ErrorKind::Conflict,
            Self::NotFound => ErrorKind::NotFound,
            Self::Storage(StorageError::Conflict { .. }) => ErrorKind::Conflict,
            Self::Storage(StorageError::Deadlock | StorageError::Unavailable) => ErrorKind::Retryable,
            Self::Storage(StorageError::Other(_)) => ErrorKind::Internal,
        }
    }
}

impl From<StorageError> for ChecksError {
    fn from(e: StorageError) -> Self {
        Self::Storage(e)
    }
}

impl fmt::Display for ChecksError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid(errs) => {
                let msgs: Vec<_> = errs.iter().map(|e| format!("{} {}", e.field, e.message)).collect();
                write!(f, "validation failed: {}", msgs.join(", "))
            }
            Self::ActiveDeploymentNotDeletable => f.write_str(
                "We cannot delete an active deployment unless it is the only deployment in a given environment.",
            ),
            other => write!(f, "{other:?}"),
        }
    }
}

impl std::error::Error for ChecksError {}
