//! Errors (fundamental 04). Validation failures carry the legacy ActiveRecord
//! attribute and message so the API layer can render legacy-compatible text.

use std::fmt;

use gitvault_core::error::{ErrorKind, GitError, ServiceError, StorageError};

/// One ActiveRecord-style validation error. `attribute` is `"base"` for
/// errors whose full message is the message alone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldError {
    pub attribute: &'static str,
    pub message: String,
}

impl FieldError {
    pub fn new(attribute: &'static str, message: impl Into<String>) -> Self {
        Self {
            attribute,
            message: message.into(),
        }
    }

    /// Rails `errors.full_messages` entry: `"Head ref must be a branch"`, or
    /// the bare message for `:base`.
    pub fn full_message(&self) -> String {
        if self.attribute == "base" {
            return self.message.clone();
        }
        let human = self.attribute.trim_end_matches("_id").replace('_', " ");
        let mut chars = human.chars();
        let human = match chars.next() {
            Some(c) => c.to_uppercase().collect::<String>() + chars.as_str(),
            None => String::new(),
        };
        format!("{human} {}", self.message)
    }
}

/// Legacy `PullRequest::Merge::FailResult::VALID_FAIL_CODES`
/// (packages/pull_requests/app/models/pull_request/merge.rb:37-55), plus the
/// codes `PullRequest#merge` returns from its rescues (pull_request.rb:2066-2074).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MergeFailCode {
    Archived,
    BaseMissing,
    Denied,
    Draft,
    HeadMismatch,
    InvalidEmail,
    MergeCommitBlocked,
    MergeConflict,
    NotMergeable,
    ParentMismatch,
    ProtectedBranch,
    Rebase,
    RebaseMergeBlocked,
    SquashMergeBlocked,
    RepositoryRuleViolation,
    /// `[false, "Could not re-write the merge commit for some reason", :rewrite]`.
    Rewrite,
}

/// Legacy `[false, message, code]` from `PullRequest#merge`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MergeFailure {
    pub code: MergeFailCode,
    pub message: String,
}

impl MergeFailure {
    pub fn new(code: MergeFailCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PullError {
    /// The record is invalid. Errors are in legacy validation order.
    Validation(Vec<FieldError>),
    /// A review or review-request workflow refused the transition (legacy
    /// `halt` message), e.g. "Can not approve your own pull request".
    Halted(String),
    /// The merge was refused before or while writing; nothing is merged.
    Merge(MergeFailure),
    NotFound,
    Storage(StorageError),
    Git(GitError),
    /// The ref write path failed for a reason that is not a merge refusal.
    Service(ServiceError),
}

impl PullError {
    pub fn kind(&self) -> ErrorKind {
        match self {
            Self::Validation(_) | Self::Halted(_) | Self::Merge(_) => ErrorKind::Client,
            Self::NotFound => ErrorKind::NotFound,
            Self::Storage(e) => ServiceError::Storage(e.clone()).kind(),
            Self::Git(e) => ServiceError::Git(e.clone()).kind(),
            Self::Service(e) => e.kind(),
        }
    }

    pub(crate) fn invalid(errors: Vec<FieldError>) -> Result<(), Self> {
        if errors.is_empty() {
            Ok(())
        } else {
            Err(Self::Validation(errors))
        }
    }
}

impl From<StorageError> for PullError {
    fn from(e: StorageError) -> Self {
        Self::Storage(e)
    }
}

impl From<GitError> for PullError {
    fn from(e: GitError) -> Self {
        Self::Git(e)
    }
}

impl From<MergeFailure> for PullError {
    fn from(e: MergeFailure) -> Self {
        Self::Merge(e)
    }
}

impl fmt::Display for PullError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Validation(errs) => {
                let msgs: Vec<String> = errs.iter().map(FieldError::full_message).collect();
                write!(f, "validation failed: {}", msgs.join(", "))
            }
            Self::Halted(m) => write!(f, "{m}"),
            Self::Merge(m) => write!(f, "{}", m.message),
            Self::NotFound => write!(f, "not found"),
            Self::Storage(e) => write!(f, "storage: {e:?}"),
            Self::Git(e) => write!(f, "git: {e:?}"),
            Self::Service(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for PullError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_messages_follow_rails_humanize() {
        assert_eq!(
            FieldError::new("head_ref", "must be a branch").full_message(),
            "Head ref must be a branch"
        );
        assert_eq!(
            FieldError::new("base", "No commits").full_message(),
            "No commits"
        );
        assert_eq!(
            FieldError::new(
                "user_id",
                "can only have one pending review per pull request"
            )
            .full_message(),
            "User can only have one pending review per pull request"
        );
    }
}
