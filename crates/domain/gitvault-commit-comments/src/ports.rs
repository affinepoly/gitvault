//! Storage ports (legacy `commit_comments` and `commit_comment_reactions`).
//! In-memory adapters are in [`crate::memory`]. Validation happens in
//! [`crate::service`] before a port is called.

use std::future::Future;

use gitvault_core::error::StorageError;
use gitvault_core::ids::RepoId;
use gitvault_timeline::ids::UserId;

use crate::model::{CommitComment, CommitCommentId};
use crate::reaction::{CommitCommentReaction, Emotion, ReactStatus, ReactionId};

/// The columns a new row gets; the store assigns the id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommentRow {
    pub repo: RepoId,
    pub user: UserId,
    pub commit_id: String,
    pub body: String,
    pub path: Option<String>,
    pub position: Option<i64>,
    pub line: Option<i64>,
    pub created_at: i64,
    pub user_hidden: bool,
}

pub trait CommitCommentStore: Send + Sync {
    fn insert<'a>(&'a self, row: &'a CommentRow) -> impl Future<Output = Result<CommitComment, StorageError>> + Send + 'a;

    /// `repo.commit_comments.find_by_id`: only a comment of this repository.
    fn get(&self, repo: RepoId, id: CommitCommentId) -> impl Future<Output = Result<Option<CommitComment>, StorageError>> + Send + '_;

    /// Every comment of the repository, ordered by id.
    fn list_for_repo(&self, repo: RepoId) -> impl Future<Output = Result<Vec<CommitComment>, StorageError>> + Send + '_;

    /// Every comment on one commit (`where(commit_id:)`), ordered by id.
    fn list_for_commit<'a>(
        &'a self,
        repo: RepoId,
        commit_id: &'a str,
    ) -> impl Future<Output = Result<Vec<CommitComment>, StorageError>> + Send + 'a;

    /// Sets the body and `updated_at`; returns the stored row, or `None`
    /// when it is gone.
    fn update_body<'a>(
        &'a self,
        repo: RepoId,
        id: CommitCommentId,
        body: &'a str,
        now: i64,
    ) -> impl Future<Output = Result<Option<CommitComment>, StorageError>> + Send + 'a;

    /// Removes the row and its reactions. `true` when a row was removed.
    fn delete(&self, repo: RepoId, id: CommitCommentId) -> impl Future<Output = Result<bool, StorageError>> + Send + '_;
}

/// Reactions, unique on `(comment, user, content)`.
pub trait CommitCommentReactionStore: Send + Sync {
    /// All reactions of the comment, any order.
    fn list(&self, comment: CommitCommentId) -> impl Future<Output = Result<Vec<CommitCommentReaction>, StorageError>> + Send + '_;

    /// `comment.reactions.find_by(id:)`.
    fn get(
        &self,
        comment: CommitCommentId,
        id: ReactionId,
    ) -> impl Future<Output = Result<Option<CommitCommentReaction>, StorageError>> + Send + '_;

    /// `Reaction.react` (packages/issues/app/models/reaction/common.rb:73-100):
    /// `Exists` with the existing row when the user already reacted so,
    /// otherwise `Created` with the new row.
    fn react(
        &self,
        comment: CommitCommentId,
        user: UserId,
        emotion: Emotion,
        user_hidden: bool,
        now: i64,
    ) -> impl Future<Output = Result<(ReactStatus, CommitCommentReaction), StorageError>> + Send + '_;

    /// `Reaction.unreact` (reaction/common.rb:105-123): deletes the user's
    /// reaction with that emotion, if any.
    fn unreact(&self, comment: CommitCommentId, user: UserId, emotion: Emotion) -> impl Future<Output = Result<(), StorageError>> + Send + '_;
}
