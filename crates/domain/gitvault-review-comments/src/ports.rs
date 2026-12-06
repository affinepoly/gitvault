//! Ports. Pull requests and reviews come from `gitvault_pulls::ports::PullStore`;
//! these cover the review comment tables and the git reads positioning needs.
//! In-memory adapters are in [`crate::memory`].

use std::future::Future;

use gitvault_core::error::{GitError, StorageError};
use gitvault_core::ids::RepoId;
use gitvault_core::refs::Oid;
use gitvault_issues::ids::{PullRequestId, UserId};
use gitvault_timeline::reaction::Emotion;

use crate::diff::Diff;
use crate::model::{Comment, Reaction, ReactionId, ReviewCommentId, ReviewId, ReviewThreadId, Thread};

/// `pull_request_review_threads`, `pull_request_review_comments` and
/// `pull_request_review_comment_reactions`.
pub trait CommentStore: Send + Sync {
    /// Allocates a `pull_request_reviews` id. `PullStore::save_review`
    /// leaves allocation to the caller.
    fn next_review_id(&self) -> impl Future<Output = Result<ReviewId, StorageError>> + Send + '_;

    /// Inserts the comment, and the thread first when it is new (the legacy
    /// transaction, pull_comments.rb:317-320,415-418). Ids are assigned by
    /// the store; `comment.thread` is replaced by the new thread's id.
    fn create(
        &self,
        thread: Option<Thread>,
        comment: Comment,
    ) -> impl Future<Output = Result<(Thread, Comment), StorageError>> + Send + '_;

    fn thread(&self, id: ReviewThreadId) -> impl Future<Output = Result<Option<Thread>, StorageError>> + Send + '_;

    /// `repo.pull_request_review_comments.find_by_id`.
    fn comment(
        &self,
        repo: RepoId,
        id: ReviewCommentId,
    ) -> impl Future<Output = Result<Option<Comment>, StorageError>> + Send + '_;

    /// Every comment in the repository, by id.
    fn repo_comments(&self, repo: RepoId) -> impl Future<Output = Result<Vec<Comment>, StorageError>> + Send + '_;

    /// Every comment on the pull request, by id.
    fn pull_comments(&self, pull: PullRequestId) -> impl Future<Output = Result<Vec<Comment>, StorageError>> + Send + '_;

    /// The thread's comments, by id (the first is the thread's root).
    fn thread_comments(
        &self,
        thread: ReviewThreadId,
    ) -> impl Future<Output = Result<Vec<Comment>, StorageError>> + Send + '_;

    fn update_comment(&self, comment: Comment) -> impl Future<Output = Result<(), StorageError>> + Send + '_;

    /// Deletes the comment, reparents its replies (`reparent_replies`,
    /// pull_request_review_comment.rb:1394) and drops the thread once empty
    /// (`clean_up_review_thread`, :1237). `false` when nothing was deleted.
    fn delete_comment(&self, id: ReviewCommentId) -> impl Future<Output = Result<bool, StorageError>> + Send + '_;

    /// Reactions on a comment, by id.
    fn reactions(
        &self,
        comment: ReviewCommentId,
    ) -> impl Future<Output = Result<Vec<Reaction>, StorageError>> + Send + '_;

    /// Inserts unless the user already has this emotion on the comment;
    /// returns the row and whether it was created.
    fn react(&self, reaction: Reaction) -> impl Future<Output = Result<(Reaction, bool), StorageError>> + Send + '_;

    /// Removes the user's reaction with this emotion (`Reaction.unreact`).
    fn unreact(
        &self,
        comment: ReviewCommentId,
        user: UserId,
        emotion: Emotion,
    ) -> impl Future<Output = Result<(), StorageError>> + Send + '_;

    fn reaction(
        &self,
        comment: ReviewCommentId,
        id: ReactionId,
    ) -> impl Future<Output = Result<Option<Reaction>, StorageError>> + Send + '_;
}

/// Git reads for positioning. A `gitvault_git::compare::CompareReader`
/// adapter is in `gitvault-api-review-comments`.
pub trait DiffSource: Send + Sync {
    /// The best common ancestor (`find_best_merge_base_sha`).
    fn merge_base<'a>(
        &'a self,
        repo: RepoId,
        base: &'a Oid,
        head: &'a Oid,
    ) -> impl Future<Output = Result<Option<Oid>, GitError>> + Send + 'a;

    /// Commits in `head` and not in `base` (the pull request's commits).
    fn commits<'a>(
        &'a self,
        repo: RepoId,
        base: &'a Oid,
        head: &'a Oid,
    ) -> impl Future<Output = Result<Vec<Oid>, GitError>> + Send + 'a;

    /// The diff from `base` to `head`, every file with its patch.
    fn diff<'a>(
        &'a self,
        repo: RepoId,
        base: &'a Oid,
        head: &'a Oid,
    ) -> impl Future<Output = Result<Diff, GitError>> + Send + 'a;
}
