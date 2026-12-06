//! `gitvault-api-review-comments`: pull request review comments and their
//! reactions, over the shared pull request store.
//!
//! The crate reads a granular credential's pull request write through
//! `WriteRef` (contents); the credential layer `access`
//! (`Perm::PullRequests`) runs first and checks `pull_requests` itself, so
//! a fine-grained token needs both (never looser than legacy). Classic
//! writes need `oauth_allows_access?` there too, which the crate's
//! reaction check does not apply.

use gitvault_api_issues::gitvault_issues::ids::UserId;
use gitvault_api_issues::gitvault_issues::IssueStore;
use gitvault_api_pulls::gitvault_pulls::model::PullRequest;
use gitvault_api_review_comments::gitvault_review_comments::diff::{Diff, DiffEntry};
use gitvault_api_review_comments::gitvault_review_comments::memory::MemComments;
use gitvault_api_review_comments::gitvault_review_comments::ports::DiffSource;
use gitvault_api_review_comments::{ReviewCommentLookups, ReviewCommentsBackend};
use gitvault_core::error::GitError;
use gitvault_core::ids::RepoId;
use gitvault_core::refs::Oid;
use gitvault_git::compare::CompareReader;
use serde_json::Value;

use super::discussions::author_association;
use super::now_or_never;
use super::pulls::Pulls;
use crate::mount::people::simple_user_json;
use crate::state::Full;

/// Files per diff, as `gitvault_api_review_comments::git::MAX_FILES`.
const MAX_FILES: usize = gitvault_api_review_comments::git::MAX_FILES;

/// Review comments get ids of their own; their reviews are numbered from
/// here so they never collide with the pull request store's reviews.
pub const REVIEW_BASE: u64 = 1_000_000_000;

pub fn store() -> MemComments {
    MemComments::with_review_base(REVIEW_BASE)
}

/// [`DiffSource`] over `Full`'s git adapter, as
/// `gitvault_api_review_comments::git::GitDiffs` (which must own it).
impl DiffSource for Full {
    async fn merge_base(&self, repo: RepoId, base: &Oid, head: &Oid) -> Result<Option<Oid>, GitError> {
        self.core.git.merge_base(repo, base, head).await
    }

    async fn commits(&self, repo: RepoId, base: &Oid, head: &Oid) -> Result<Vec<Oid>, GitError> {
        self.core.git.rev_list(repo, base, head).await
    }

    async fn diff(&self, repo: RepoId, base: &Oid, head: &Oid) -> Result<Diff, GitError> {
        let files = self.core.git.diff_files(repo, base, head, MAX_FILES).await?;
        let entries =
            files.into_iter().map(|f| DiffEntry::from_patch(f.path, f.old_path, f.patch.as_deref())).collect();
        Ok(Diff { base: base.clone(), head: head.clone(), entries })
    }
}

impl ReviewCommentLookups for Full {
    fn user(&self, id: UserId) -> Option<Value> {
        Some(simple_user_json(self, id.0)).filter(|v| !v.is_null())
    }
    fn author_association(&self, repo: RepoId, author: UserId, _viewer: Option<UserId>) -> String {
        author_association(self, repo, author.0).to_owned()
    }
    fn conversation_locked(&self, pull: &PullRequest) -> bool {
        now_or_never(self.collab.issues.issue_by_id(pull.issue_id))
            .and_then(Result::ok)
            .flatten()
            .is_some_and(|i| i.locked)
    }
    /// Blocks are not modelled.
    fn blocked(&self, _pull: &PullRequest, _user: UserId) -> bool {
        false
    }
}

impl ReviewCommentsBackend for Full {
    type Api = Full;
    type Pulls = Pulls;
    type Comments = MemComments;
    type Diffs = Full;
    type Lookups = Full;

    fn api(&self) -> &Full {
        self
    }
    fn pulls(&self) -> &Pulls {
        &self.collab.pulls
    }
    fn comments(&self) -> &MemComments {
        &self.collab.review_comments
    }
    fn diffs(&self) -> &Full {
        self
    }
    fn lookups(&self) -> &Full {
        self
    }
    fn now(&self) -> i64 {
        Full::now(self)
    }
    fn web_base(&self) -> String {
        self.core.config.web_base.clone()
    }
}
