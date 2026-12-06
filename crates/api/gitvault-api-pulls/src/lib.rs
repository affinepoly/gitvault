//! Pull request REST endpoints over `gitvault-pulls`.
//!
//! Ported from `app/api/pulls.rb` (list, create, get, update, check-if-merged,
//! merge, update-branch, commits, files), `app/api/pull_request_reviews.rb`
//! and `pull_request_review_events.rb` (reviews), and
//! `app/api/pull_request_review_requests.rb` (requested reviewers). Bodies
//! follow `pull_request_hash` (`app/api/serializer/pulls_dependency.rb:21`),
//! `graphql_pull_request_review_hash`
//! (`app/api/serializer/pull_request_reviews_dependency.rb:118`) and
//! `requested_reviewers_hash` (same file, line 83).
//!
//! Merges and branch updates move refs only through
//! `gitvault_core::UpdateRefService` (via `gitvault_pulls::service::merge`
//! for merges), so authorization, protections, rulesets and hooks apply.
//!
//! [`PullsBackend`] extends `gitvault_api::branches::BranchesBackend` (which
//! brings `Backend` and the compare port) with the pull request store, the
//! issue backing, the merge-commit builder, a clock and a user directory.
//! [`memory`] has in-memory adapters and [`memory::WithPulls`], which wraps
//! any `BranchesBackend`. Mount with
//! `.merge(gitvault_api_pulls::routes::<B>().with_state(backend))`.

mod common;
mod handlers;
pub use handlers::{PullJson, REVIEW_POLICY_UNKNOWN};
pub mod memory;
mod reviews;
mod serial;
pub mod timeline;

use std::future::Future;
use std::sync::Arc;

use axum::routing::{get, put};
use axum::Router;
use serde_json::value::RawValue;

use gitvault_api::branches::BranchesBackend;
use gitvault_api::platform::clock::Clock;
use gitvault_core::error::StorageError;
use gitvault_core::auth::Principal;
use gitvault_core::ids::RepoId;
use gitvault_core::ports::RepoInfo;
use gitvault_issues::ids::PullRequestId;
use gitvault_pulls::merge_method::RepoMergeSettings;
use gitvault_pulls::model::PullRequest;
use gitvault_pulls::ports::{IssueBacking, MergeCommits, PullStore};
use gitvault_pulls::review_requests::ReviewRequestId;
use gitvault_pulls::reviews::{ReviewId, ReviewPolicy};

/// Timestamps and lock state the REST body shows. Not in
/// `gitvault_pulls::PullRequest` yet (see the crate report).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PullMeta {
    pub created_at: u64,
    /// The later of the pull request's and its issue's `updated_at`.
    pub updated_at: u64,
    pub closed_at: Option<u64>,
    pub merged_at: Option<u64>,
    pub locked: bool,
}

/// What the endpoints need from the pull request store beyond
/// `gitvault_pulls::ports::PullStore`: listing, updating, deleting pending
/// reviews, id allocation and timestamps. These belong in `PullStore`; they
/// live here until the domain crate grows them.
pub trait PullQueries: Send + Sync {
    /// Every pull request of the repository.
    fn list(&self, repo: RepoId) -> impl Future<Output = Result<Vec<PullRequest>, StorageError>> + Send + '_;
    /// Replaces the stored row (title, body, state, base, head shas,
    /// mergeability, fork collaboration).
    fn update<'a>(&'a self, pull: &'a PullRequest) -> impl Future<Output = Result<(), StorageError>> + Send + 'a;
    fn meta(&self, pull: PullRequestId) -> impl Future<Output = Result<PullMeta, StorageError>> + Send + '_;
    fn set_meta(&self, pull: PullRequestId, meta: PullMeta) -> impl Future<Output = Result<(), StorageError>> + Send + '_;
    /// `true` when a row was removed.
    fn delete_review(&self, review: ReviewId) -> impl Future<Output = Result<bool, StorageError>> + Send + '_;
    fn review_submitted_at(&self, review: ReviewId) -> impl Future<Output = Result<Option<u64>, StorageError>> + Send + '_;
    fn set_review_submitted_at(&self, review: ReviewId, at: u64) -> impl Future<Output = Result<(), StorageError>> + Send + '_;
    fn next_review_id(&self) -> impl Future<Output = Result<ReviewId, StorageError>> + Send + '_;
    fn next_review_request_id(&self) -> impl Future<Output = Result<ReviewRequestId, StorageError>> + Send + '_;
}

/// What `pull_request_hash` reads from the backing issue and the comment
/// stores (pulls_dependency.rb:55-59, :165-166, :357-365).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PullCounts {
    /// `comments_count`: the issue's comments, spam filtered for the viewer.
    pub comments: u64,
    /// `pull.review_comments.count`.
    pub review_comments: u64,
    /// The backing issue's `updated_at` (unix seconds); the body shows the
    /// later of it and the pull request's.
    pub issue_updated_at: Option<u64>,
}

/// What an author association is computed for (`CommentAuthorAssociation`
/// branches on the resource class).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AssociationSubject {
    PullRequest,
    Review,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PersonKind {
    User,
    Bot,
    Organization,
}

/// An account as the serializers see it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Person {
    pub id: u64,
    pub login: String,
    pub kind: PersonKind,
    /// Commit identity for merge commits.
    pub name: String,
    pub email: String,
    pub site_admin: bool,
}

/// User lookups (the users domain is not a dependency of this crate).
pub trait People: Send + Sync {
    fn get(&self, id: u64) -> Option<Person>;
    /// Case-insensitive, as legacy `User.where(login:)`.
    fn by_login(&self, login: &str) -> Option<Person>;
}

/// What [`PullsBackend::review_policy`] knows about a base branch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReviewPolicyLookup {
    /// No rule requires reviews: the decision is `decision_without_policy`.
    NotRequired,
    /// The most restrictive policy of the rules that apply.
    Required(ReviewPolicy),
    /// The backend cannot tell. The review requirement counts as not
    /// fulfilled, so a branch whose protection requires reviews refuses
    /// the merge; a branch without such a rule ignores the decision.
    Unknown,
}

/// Everything the pull request endpoints need.
pub trait PullsBackend: BranchesBackend {
    type Pulls: PullStore + PullQueries;
    type Issues: IssueBacking;
    type Merger: MergeCommits;
    type Clock: Clock;
    type People: People;

    fn pulls(&self) -> &Self::Pulls;
    fn issues(&self) -> &Self::Issues;
    fn merger(&self) -> &Self::Merger;
    fn clock(&self) -> &Self::Clock;
    fn people(&self) -> &Self::People;

    /// `GitVault.url`, such as `https://gitvault.com`.
    fn web_base(&self) -> String {
        gitvault_api::shared::web_base_from_api(&self.config().api_base)
    }

    /// Avatar host, such as `https://avatars.gitvault.com`.
    fn avatars_base(&self) -> String {
        let api = &self.config().api_base;
        match api.split_once("://") {
            Some((scheme, rest)) => format!("{scheme}://avatars.{}", rest.strip_prefix("api.").unwrap_or(rest)),
            None => api.clone(),
        }
    }

    /// `repository_hash(repo)` for the `head.repo` / `base.repo` fields.
    /// `None` serializes as `null`.
    fn repo_json(&self, _repo: RepoId) -> Option<Box<RawValue>> {
        None
    }

    /// Repository merge settings (allowed methods, default messages).
    fn merge_settings(&self, _repo: RepoId) -> RepoMergeSettings {
        RepoMergeSettings::default()
    }

    /// The pull request review policy of the base branch (classic
    /// protection `required_pull_request_reviews` and ruleset
    /// `pull_request` rules, most restrictive).
    ///
    /// The default is [`ReviewPolicyLookup::Unknown`], which fails closed:
    /// a backend that cannot read the policy must not let a merge through a
    /// branch that requires reviews.
    fn review_policy(&self, _repo: RepoId, _base_ref: &str) -> ReviewPolicyLookup {
        ReviewPolicyLookup::Unknown
    }

    /// Legacy `pull.available_review_user_ids`: users a review can be
    /// requested from. Defaults to users with push access.
    fn can_review(&self, repo: RepoId, user: u64) -> bool {
        use gitvault_core::auth::{Authorizer, Decision, Principal, Action};
        self.authz().decide(&Principal::actor(user), Action::WriteRef, repo) == Decision::Allow
    }

    /// Comment counts and the backing issue's `updated_at` for the body.
    /// The default knows none of them (zeros, the pull request's own
    /// `updated_at`).
    fn pull_counts(&self, _pull: &PullRequest, _viewer: &Principal) -> PullCounts {
        PullCounts::default()
    }

    /// `author_association_symbol(current_user)` (pulls_dependency.rb:125,
    /// pull_request_reviews_dependency.rb). The default knows the owner by
    /// login and write access: OWNER, COLLABORATOR or NONE. A backend that
    /// knows organization members and contributions should override it.
    fn author_association(&self, repo: &RepoInfo, author: u64, _on: AssociationSubject, _viewer: &Principal) -> &'static str {
        serial::default_association(self, repo, author)
    }

    /// Adds the `comments` of pulls/create-review to a review as new
    /// threads (`build_review_comments`).
    ///
    /// # Parameters:
    /// - `viewer`: the review's author.
    /// - `pull`: the pull request.
    /// - `review`: the saved review; comments are pending while it is.
    /// - `comments`: the request's comment objects.
    ///
    /// # Returns
    /// Ok() and the number of comments added on success, Err() otherwise.
    ///
    /// # Errors
    /// The messages of the 422 when a comment is invalid (none is kept).
    /// The default refuses every comment as unsupported.
    fn add_review_comments<'a>(
        &'a self,
        _viewer: &'a Principal,
        _pull: &'a PullRequest,
        _review: &'a gitvault_pulls::reviews::Review,
        _comments: &'a [serde_json::Value],
    ) -> impl Future<Output = std::result::Result<usize, Vec<String>>> + Send + 'a {
        std::future::ready(Err(vec!["comments are not supported".to_owned()]))
    }

    /// Publishes a review's pending comments when it is submitted.
    ///
    /// # Parameters:
    /// - `pull`: the pull request.
    /// - `review`: the submitted review.
    ///
    /// # Note
    /// The default has none to publish.
    fn submit_review_comments<'a>(
        &'a self,
        _pull: &'a PullRequest,
        _review: &'a gitvault_pulls::reviews::Review,
    ) -> impl Future<Output = ()> + Send + 'a {
        std::future::ready(())
    }

    /// Legacy web committer for merge and squash commits.
    fn web_committer(&self) -> (String, String) {
        ("GitVault".into(), "noreply@gitvault.com".into())
    }
}

/// The routes, without state.
pub fn routes<B: PullsBackend>() -> Router<Arc<B>> {
    Router::new()
        // pulls/list (pulls.rb:17), pulls/create (pulls.rb:221)
        .route("/repositories/{id}/pulls", get(handlers::list::<B>).post(handlers::create::<B>))
        // pulls/get (pulls.rb:419), pulls/update (PATCH, POST; pulls.rb:497)
        .route(
            "/repositories/{id}/pulls/{number}",
            get(handlers::get_one::<B>).patch(handlers::update::<B>).post(handlers::update::<B>),
        )
        // pulls/check-if-merged (pulls.rb:636), pulls/merge (pulls.rb:652)
        .route(
            "/repositories/{id}/pulls/{number}/merge",
            get(handlers::check_merged::<B>).put(handlers::merge::<B>),
        )
        // pulls/update-branch (pulls.rb:910)
        .route("/repositories/{id}/pulls/{number}/update-branch", put(handlers::update_branch::<B>))
        // pulls/list-commits (pulls.rb:997)
        .route("/repositories/{id}/pulls/{number}/commits", get(handlers::commits::<B>))
        // pulls/list-files (pulls.rb:1017)
        .route("/repositories/{id}/pulls/{number}/files", get(handlers::files::<B>))
        // pulls/list-reviews (pull_request_reviews.rb:244), pulls/create-review (:29)
        .route(
            "/repositories/{id}/pulls/{number}/reviews",
            get(reviews::list::<B>).post(reviews::create::<B>),
        )
        // pulls/get-review (:279), pulls/update-review (:193), pulls/delete-pending-review (:115)
        .route(
            "/repositories/{id}/pulls/{number}/reviews/{review_id}",
            get(reviews::get_one::<B>).put(reviews::update::<B>).delete(reviews::delete::<B>),
        )
        // pulls/submit-review (pull_request_review_events.rb:24)
        .route(
            "/repositories/{id}/pulls/{number}/reviews/{review_id}/events",
            axum::routing::post(reviews::submit::<B>),
        )
        // pulls/dismiss-review (pull_request_review_events.rb:65)
        .route(
            "/repositories/{id}/pulls/{number}/reviews/{review_id}/dismissals",
            put(reviews::dismiss::<B>),
        )
        // pulls/list-requested-reviewers (pull_request_review_requests.rb:141),
        // pulls/request-reviewers (:19), pulls/remove-requested-reviewers (:100)
        .route(
            "/repositories/{id}/pulls/{number}/requested_reviewers",
            get(reviews::list_requested::<B>)
                .post(reviews::request::<B>)
                .delete(reviews::remove_requested::<B>),
        )
}
