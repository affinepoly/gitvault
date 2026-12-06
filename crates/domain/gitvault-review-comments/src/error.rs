//! The closed error enum (fundamental 04).

use gitvault_core::error::{ErrorKind, GitError, ServiceError, StorageError};

use crate::model::Invalid;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReviewCommentError {
    /// Model validation failed. Errors are those of the first record that
    /// has any, in the order legacy reports them (comment, then thread, then
    /// review: `create_reply` / `original_create_pull_request_review_comment`,
    /// app/api/pull_comments.rb:322-326,420-424).
    Invalid(Vec<Invalid>),
    /// `PullRequest::Comparison.find` found no comparison: the commit is not
    /// part of the pull request (pull_comments.rb:91-100).
    CommitNotInPull,
    /// The comment, thread or pull request does not exist.
    NotFound,
    Storage(StorageError),
    Git(GitError),
}

impl ReviewCommentError {
    pub fn kind(&self) -> ErrorKind {
        match self {
            Self::Invalid(_) | Self::CommitNotInPull => ErrorKind::Client,
            Self::NotFound => ErrorKind::NotFound,
            Self::Storage(e) => ServiceError::Storage(e.clone()).kind(),
            Self::Git(e) => ServiceError::Git(e.clone()).kind(),
        }
    }
}

impl From<StorageError> for ReviewCommentError {
    fn from(e: StorageError) -> Self {
        Self::Storage(e)
    }
}

impl From<GitError> for ReviewCommentError {
    fn from(e: GitError) -> Self {
        Self::Git(e)
    }
}
