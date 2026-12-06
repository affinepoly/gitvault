//! The closed error set of gist operations.

use crate::ports::{GitStoreError, RefWriteError, StoreError};
use crate::validation::FieldError;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GistError {
    /// Model validation failed (422 with `errors`). Messages are the legacy
    /// ActiveModel ones, in validation order.
    Invalid(Vec<FieldError>),
    /// Unknown, removed, or not visible (404).
    NotFound,
    /// The action needs a signed-in user (401, `challenge: true`).
    AuthenticationRequired,
    /// Installations are refused (`allow_integrations: false`): 403
    /// "Resource not accessible by integration".
    Integration,
    /// Signed in, but the access rule denied the action. Legacy answers 404
    /// for gist resources the caller may see but not change.
    Denied,
    /// `ensure_not_blocked!` (`app/api/app/users_dependency.rb:14`): 403 "Blocked".
    Blocked,
    /// `unprocessable_if_own!` (`gists.rb`): 422 "You cannot fork your own gist."
    OwnFork,
    /// `Git::Ref::ComparisonMismatch` on update: 409 "Gist cannot be updated."
    Conflict,
    /// 422 "Cannot delete non-existent file: <name>".
    MissingFile(String),
    /// `find_commit!`: 422 "No commit found for SHA: <rev>".
    NoCommit(String),
    /// 500/503.
    Unavailable(String),
}

impl From<StoreError> for GistError {
    fn from(e: StoreError) -> Self {
        match e {
            StoreError::Unavailable => GistError::Unavailable("store unavailable".into()),
            StoreError::Other(m) => GistError::Unavailable(m),
        }
    }
}

impl From<GitStoreError> for GistError {
    fn from(e: GitStoreError) -> Self {
        match e {
            GitStoreError::MissingFile(n) => GistError::MissingFile(n),
            GitStoreError::TooLarge => GistError::Invalid(vec![FieldError::new(
                "contents",
                crate::validation::TOO_LARGE_MESSAGE,
            )]),
            GitStoreError::RepoNotFound => GistError::Unavailable("gist repository not found".into()),
            GitStoreError::Other(m) => GistError::Unavailable(m),
        }
    }
}

impl From<RefWriteError> for GistError {
    fn from(e: RefWriteError) -> Self {
        match e {
            RefWriteError::Moved => GistError::Conflict,
            RefWriteError::Rejected(m) | RefWriteError::Unavailable(m) => GistError::Unavailable(m),
        }
    }
}
