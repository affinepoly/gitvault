//! Error model (fundamental 04). Each layer has a closed enum; `ErrorKind` is the
//! only thing the API layer maps to a response.

use std::fmt;

use crate::refs::Oid;

/// What a caller should do about an error. Exhaustive: the API layer maps this to
/// a status code and nothing else does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorKind {
    /// The request is wrong; fixing the input is the fix. Maps to 4xx.
    Client,
    /// The precondition no longer holds; re-read and decide. Maps to 409.
    Conflict,
    /// The resource is not visible to the caller. Maps to 404.
    NotFound,
    /// Transient; the same request may succeed later. Maps to 503.
    Retryable,
    /// A defect or an unexpected failure. Generic message only. Maps to 500.
    Internal,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DomainError {
    InvalidRefName,
    InvalidOid,
    NoOp,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StorageError {
    Conflict { table: &'static str },
    Deadlock,
    Unavailable,
    /// Logged, never returned to clients.
    Other(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GitError {
    /// The compare-and-swap failed. `actual` is the ref's current value, if known.
    RefMoved { actual: Option<Oid> },
    /// No repository is stored for this id on the reachable hosts.
    RepoNotFound,
    /// Another writer holds the ref lock. Transient: retry after a re-read.
    Locked,
    Unreachable,
    Protocol(String),
    Other(String),
}

/// A write refused by policy before anything was written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Rejection {
    /// Branch protection rules failed. `message` is the legacy rule suite message.
    ProtectedBranch { message: String },
    /// A repository ruleset rule failed (legacy `RepositoryRuleViolationError`).
    /// `message` is its `detailed_message`: `Repository rule violations found`
    /// and the failure messages.
    RulesetViolation { message: String },
    /// A pre-receive hook exited non-zero. `output` is its stdout then stderr.
    HookFailed { output: String },
    /// A name the write path refuses (legacy `Git::Ref::InvalidName`).
    InvalidName(String),
    /// The credential (token or app installation) lacks `workflow` scope or
    /// `workflows: write` and the update creates or changes a workflow file
    /// (legacy `RefUpdates::WorkflowUpdatesPolicy`). `path` is the first such file.
    WorkflowUpdate { path: String, kind: crate::auth::CredentialKind },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ServiceError {
    Domain(DomainError),
    Rejected(Rejection),
    Storage(StorageError),
    Git(GitError),
    NotFound,
    Unauthorized,
}

impl ServiceError {
    pub fn kind(&self) -> ErrorKind {
        match self {
            Self::Domain(_) | Self::Rejected(_) => ErrorKind::Client,
            Self::Storage(StorageError::Conflict { .. }) => ErrorKind::Conflict,
            Self::Storage(StorageError::Deadlock | StorageError::Unavailable) => ErrorKind::Retryable,
            Self::Storage(StorageError::Other(_)) => ErrorKind::Internal,
            Self::Git(GitError::RefMoved { .. }) => ErrorKind::Conflict,
            Self::Git(GitError::RepoNotFound) => ErrorKind::NotFound,
            Self::Git(GitError::Unreachable | GitError::Locked) => ErrorKind::Retryable,
            Self::Git(GitError::Protocol(_) | GitError::Other(_)) => ErrorKind::Internal,
            Self::NotFound | Self::Unauthorized => ErrorKind::NotFound,
        }
    }

    /// Text safe to return to a client. Internal details never leave the server.
    pub fn client_message(&self) -> &'static str {
        match self.kind() {
            ErrorKind::Client => "request is invalid",
            ErrorKind::Conflict => "resource changed; re-read and retry",
            ErrorKind::NotFound => "not found",
            ErrorKind::Retryable => "temporarily unavailable; retry later",
            ErrorKind::Internal => "internal error",
        }
    }
}

impl From<DomainError> for ServiceError {
    fn from(e: DomainError) -> Self {
        Self::Domain(e)
    }
}

impl From<StorageError> for ServiceError {
    fn from(e: StorageError) -> Self {
        Self::Storage(e)
    }
}

impl From<GitError> for ServiceError {
    fn from(e: GitError) -> Self {
        Self::Git(e)
    }
}

impl fmt::Display for ServiceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Logs get the detail; clients get `client_message`.
        write!(f, "{:?}", self)
    }
}

impl std::error::Error for ServiceError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ref_moved_is_a_conflict_not_retryable() {
        let e = ServiceError::Git(GitError::RefMoved { actual: None });
        assert_eq!(e.kind(), ErrorKind::Conflict);
    }

    #[test]
    fn deadlock_is_retryable() {
        let e = ServiceError::Storage(StorageError::Deadlock);
        assert_eq!(e.kind(), ErrorKind::Retryable);
    }

    #[test]
    fn internal_details_are_not_client_visible() {
        let e = ServiceError::Storage(StorageError::Other("secret table x".into()));
        assert_eq!(e.client_message(), "internal error");
        assert!(!e.client_message().contains("secret"));
    }
}
