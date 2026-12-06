//! Ports this crate needs. Adapters: the issues store (for [`IssueBacking`]),
//! MySQL (for [`PullStore`]), and git (for [`MergeCommits`]; see
//! `gitvault_git::merge`). In-memory versions are in [`crate::memory`].

use std::future::Future;

use gitvault_core::error::{GitError, StorageError};
use gitvault_core::ids::RepoId;
use gitvault_core::refs::Oid;
use gitvault_issues::ids::{IssueId, IssueNumber, PullRequestId, UserId};

use crate::model::{Merged, PullRequest};
use crate::review_requests::ReviewRequest;
use crate::reviews::{Review, ReviewDismissed};

/// The backing issue row. In legacy a pull request is an `issues` row plus a
/// `pull_requests` row sharing the issue's number.
pub trait IssueBacking: Send + Sync {
    /// Allocates the next per-repository number shared by issues and pull
    /// requests (legacy `Issue#set_number`).
    fn allocate_number(
        &self,
        repo: RepoId,
    ) -> impl Future<Output = Result<IssueNumber, StorageError>> + Send;

    /// Creates the open issue row that backs a pull request, with the given
    /// number, title and body.
    fn create_backing_issue<'a>(
        &'a self,
        issue: &'a BackingIssue,
    ) -> impl Future<Output = Result<IssueId, StorageError>> + Send + 'a;

    /// Closes the backing issue as part of a merge (legacy `mark_as_merged`
    /// closes the issue with `actor`).
    fn close_for_merge(
        &self,
        issue: IssueId,
        actor: UserId,
    ) -> impl Future<Output = Result<(), StorageError>> + Send;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BackingIssue {
    pub repo: RepoId,
    pub number: IssueNumber,
    pub author: UserId,
    pub title: String,
    pub body: Option<String>,
}

/// Lookup key for the duplicate rule (legacy `find_existing`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DuplicateKey {
    pub repo: RepoId,
    pub base_repo: Option<RepoId>,
    pub base_ref: String,
    pub head_repo: Option<RepoId>,
    pub head_ref: String,
}

pub trait PullStore: Send + Sync {
    /// Whether an open pull request with this key exists.
    fn open_duplicate_exists<'a>(
        &'a self,
        key: &'a DuplicateKey,
    ) -> impl Future<Output = Result<bool, StorageError>> + Send + 'a;

    /// Inserts a pull request; `pull.id` is assigned by the store and returned.
    fn insert<'a>(
        &'a self,
        pull: &'a PullRequest,
    ) -> impl Future<Output = Result<PullRequestId, StorageError>> + Send + 'a;

    fn get(
        &self,
        repo: RepoId,
        number: IssueNumber,
    ) -> impl Future<Output = Result<Option<PullRequest>, StorageError>> + Send;

    /// Records a merge. Fails with `StorageError::Conflict` if already merged.
    fn mark_merged<'a>(
        &'a self,
        pull: PullRequestId,
        merged: &'a Merged,
    ) -> impl Future<Output = Result<(), StorageError>> + Send + 'a;

    fn reviews(
        &self,
        pull: PullRequestId,
    ) -> impl Future<Output = Result<Vec<Review>, StorageError>> + Send;

    /// Inserts or updates a review (the id is assigned by the caller's allocator).
    fn save_review<'a>(
        &'a self,
        review: &'a Review,
    ) -> impl Future<Output = Result<(), StorageError>> + Send + 'a;

    /// Records a `review_dismissed` timeline event.
    fn record_dismissal<'a>(
        &'a self,
        event: &'a ReviewDismissed,
    ) -> impl Future<Output = Result<(), StorageError>> + Send + 'a;

    fn review_requests(
        &self,
        pull: PullRequestId,
    ) -> impl Future<Output = Result<Vec<ReviewRequest>, StorageError>> + Send;

    fn save_review_request<'a>(
        &'a self,
        request: &'a ReviewRequest,
    ) -> impl Future<Output = Result<(), StorageError>> + Send + 'a;
}

/// A git identity with a timestamp.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Signature {
    pub name: String,
    pub email: String,
    /// Seconds since the epoch.
    pub time: i64,
    /// Offset such as `+0000`.
    pub tz: String,
}

/// What to build. `base` is the base branch tip; `head` the pull request head.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MergeSpec {
    pub repo: RepoId,
    pub method: crate::merge_method::MergeMethod,
    pub base: Oid,
    pub head: Oid,
    /// Full commit message (merge and squash). Ignored for rebase, which
    /// keeps each commit's message.
    pub message: String,
    /// Author for merge and squash commits. Ignored for rebase, which keeps
    /// each commit's author.
    pub author: Signature,
    /// Committer for every new commit (legacy web committer for merge and
    /// squash, the merging actor for rebase).
    pub committer: Signature,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MergeOutcome {
    /// The new commit (for rebase, the new tip). Not yet referenced by any ref.
    Created(Oid),
    /// The merge does not apply cleanly; nothing usable was written.
    Conflict { paths: Vec<String> },
}

/// Git plumbing for merges (legacy `rewrite_merge_commit`, `SquashMerge`,
/// `update_committer_info`). Writes objects only, never refs: the ref moves
/// through `UpdateRefService`.
pub trait MergeCommits: Send + Sync {
    fn create<'a>(
        &'a self,
        spec: &'a MergeSpec,
    ) -> impl Future<Output = Result<MergeOutcome, GitError>> + Send + 'a;
}
