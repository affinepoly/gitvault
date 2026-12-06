//! Error model (fundamental 04): one closed enum for the crate. Every variant
//! carries, or maps to, the legacy message so the API layer renders the same text.

use std::fmt;

use gitvault_core::{ErrorKind, StorageError};

/// Which endpoint family is asking for a rerun. Legacy renders different
/// messages for the same check-suite error depending on the endpoint
/// (`app/api/workflow_runs.rb:486-495` vs `:852-861`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RerunVerb {
    /// `POST .../rerun`, `.../rerun-failed-jobs`, `.../retry`, job rerun.
    Retry,
    /// `POST .../approve`.
    Approve,
}

/// Why `CheckSuite#rerequest` refused (`check_suite.rb:9-14`,
/// `check_suite/actions_dependency.rb:13-14`). Every variant is a subclass of
/// `NotRerequestableError` in legacy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RerunRefusal {
    NotRerequestable,
    AlreadyRerunning,
    ExpiredWorkflowRun,
    MissingWorkflowRun,
    DisabledWorkflow,
    ExpiredLogs,
    PreviousJobAttempt,
    UntrustedWorkflowApproval,
}

impl RerunRefusal {
    /// The legacy API message (`app/api/workflow_runs.rb:486-495`, `:852-861`).
    /// Subclasses without their own `rescue` fall through to the
    /// `NotRerequestableError` message.
    pub fn message(self, verb: RerunVerb) -> &'static str {
        use RerunRefusal::*;
        match (verb, self) {
            (RerunVerb::Retry, ExpiredWorkflowRun) => {
                "Unable to retry this workflow run because it was created over a month ago"
            }
            (RerunVerb::Retry, AlreadyRerunning) | (RerunVerb::Approve, AlreadyRerunning) => {
                "This workflow is already running"
            }
            (RerunVerb::Retry, DisabledWorkflow) => "Unable to retry disabled workflow",
            (RerunVerb::Retry, UntrustedWorkflowApproval) => "This workflow run cannot be retried through the API",
            (RerunVerb::Retry, _) => "This workflow run cannot be retried",
            (RerunVerb::Approve, ExpiredWorkflowRun) => {
                "Unable to approve and run this workflow run because it was created over a month ago"
            }
            (RerunVerb::Approve, DisabledWorkflow) => "Unable to approve and run disabled workflow",
            (RerunVerb::Approve, UntrustedWorkflowApproval) => {
                "This workflow run cannot be approved and run through the API"
            }
            (RerunVerb::Approve, _) => "This workflow run cannot be approved and run",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ActionsError {
    /// A validation failure with the legacy message (422 in legacy).
    Invalid(String),
    /// A policy refusal with the legacy message (403 in legacy).
    Forbidden(String),
    /// A state conflict with the legacy message (409 in legacy).
    StateConflict(String),
    /// A rerun / approval refused by the check suite (403 in legacy).
    Rerun { refusal: RerunRefusal, verb: RerunVerb },
    NotFound,
    /// An external service failed. `message` is the legacy 500 text.
    Upstream { message: String },
    /// An external service is unavailable (503 in legacy).
    Unavailable(String),
    Storage(StorageError),
}

impl ActionsError {
    pub fn invalid(m: impl Into<String>) -> Self {
        Self::Invalid(m.into())
    }
    pub fn forbidden(m: impl Into<String>) -> Self {
        Self::Forbidden(m.into())
    }
    pub fn conflict(m: impl Into<String>) -> Self {
        Self::StateConflict(m.into())
    }

    pub fn kind(&self) -> ErrorKind {
        match self {
            Self::Invalid(_) | Self::Forbidden(_) | Self::Rerun { .. } => ErrorKind::Client,
            Self::StateConflict(_) => ErrorKind::Conflict,
            Self::NotFound => ErrorKind::NotFound,
            Self::Unavailable(_) => ErrorKind::Retryable,
            Self::Upstream { .. } => ErrorKind::Internal,
            Self::Storage(StorageError::Conflict { .. }) => ErrorKind::Conflict,
            Self::Storage(StorageError::Deadlock | StorageError::Unavailable) => ErrorKind::Retryable,
            Self::Storage(StorageError::Other(_)) => ErrorKind::Internal,
        }
    }

    /// The client-visible message. Internal errors get a generic message.
    pub fn message(&self) -> String {
        match self {
            Self::Invalid(m) | Self::Forbidden(m) | Self::StateConflict(m) | Self::Unavailable(m) => m.clone(),
            Self::Upstream { message } => message.clone(),
            Self::Rerun { refusal, verb } => refusal.message(*verb).to_string(),
            Self::NotFound => "Not Found".to_string(),
            Self::Storage(_) => "Internal error".to_string(),
        }
    }
}

impl From<StorageError> for ActionsError {
    fn from(e: StorageError) -> Self {
        Self::Storage(e)
    }
}

impl fmt::Display for ActionsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message())
    }
}

impl std::error::Error for ActionsError {}
