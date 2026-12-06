//! Pull request review comment endpoints.
//!
//! Ported from `app/api/pull_comments.rb` and `app/api/pull_comment_reactions.rb`;
//! JSON from `pull_request_review_comment_hash`
//! (`app/api/serializer/pull_request_reviews_dependency.rb:148`). The model,
//! diff positioning and validations are `gitvault_review_comments`; pull
//! requests and reviews are `gitvault_pulls`'.
//!
//! Paths are the legacy internal ones (`/repositories/{id}/pulls/...`).
//! Mount with `.merge(gitvault_api_review_comments::routes::<B>().with_state(backend))`.
//!
//! Review threads are resolved and unresolved only through GraphQL in
//! legacy (`resolveReviewThread`); there is no REST endpoint to port.

mod body;
pub mod git;
mod handlers;
pub mod memory;
pub mod serial;

pub use handlers::{request as placement_request, ThreadTimeline};

use std::sync::Arc;

use axum::routing::{delete, get, post};
use axum::Router;

use gitvault_core::ids::RepoId;
use gitvault_issues::ids::UserId;
use gitvault_pulls::model::PullRequest;
use gitvault_pulls::ports::PullStore;
use gitvault_review_comments::ports::{CommentStore, DiffSource};

/// Facts other domains own, read synchronously while rendering or
/// validating.
pub trait ReviewCommentLookups: Send + Sync {
    /// `user_hash` / `simple_user_hash` for the user, or `None` for a
    /// deleted account (rendered as `null`).
    fn user(&self, id: UserId) -> Option<serde_json::Value>;
    /// `author_association_symbol(viewer).to_s.upcase` (`OWNER`, `MEMBER`,
    /// `CONTRIBUTOR`, `NONE`, ...); see `gitvault_timeline::association`.
    fn author_association(&self, repo: RepoId, author: UserId, viewer: Option<UserId>) -> String;
    /// The backing issue is locked (`issue.locked?`).
    fn conversation_locked(&self, pull: &PullRequest) -> bool;
    /// `pull_request.blocked_from_reviewing?(user)`.
    fn blocked(&self, pull: &PullRequest, user: UserId) -> bool;
}

/// What the handlers need: the API backend (repositories, authz,
/// authentication, config), pull requests, review comment storage, git
/// reads and lookups.
pub trait ReviewCommentsBackend: Send + Sync + 'static {
    type Api: gitvault_api::Backend;
    type Pulls: PullStore;
    type Comments: CommentStore;
    type Diffs: DiffSource;
    type Lookups: ReviewCommentLookups;

    fn api(&self) -> &Self::Api;
    fn pulls(&self) -> &Self::Pulls;
    fn comments(&self) -> &Self::Comments;
    fn diffs(&self) -> &Self::Diffs;
    fn lookups(&self) -> &Self::Lookups;
    /// Unix seconds.
    fn now(&self) -> i64;

    /// `GitVault.url`, the web host of `html_url`.
    fn web_base(&self) -> String {
        gitvault_api::shared::web_base_from_api(&gitvault_api::Backend::config(self.api()).api_base)
    }
}

/// The routes. Legacy operation ids in comments.
pub fn routes<B: ReviewCommentsBackend>() -> Router<Arc<B>> {
    use handlers::*;
    Router::new()
        // pulls/list-review-comments-for-repo
        .route("/repositories/{id}/pulls/comments", get(list_for_repo::<B>))
        // pulls/get-review-comment, pulls/update-review-comment (PATCH, POST),
        // pulls/delete-review-comment
        .route(
            "/repositories/{id}/pulls/comments/{comment_id}",
            get(get_comment::<B>).patch(update::<B>).post(update::<B>).delete(delete_comment::<B>),
        )
        // reactions/list-for-pull-request-review-comment,
        // reactions/create-for-pull-request-review-comment
        .route(
            "/repositories/{id}/pulls/comments/{comment_id}/reactions",
            get(list_reactions::<B>).post(create_reaction::<B>),
        )
        // reactions/delete-for-pull-request-comment
        .route(
            "/repositories/{id}/pulls/comments/{comment_id}/reactions/{reaction_id}",
            delete(delete_reaction::<B>),
        )
        // pulls/list-review-comments, pulls/create-review-comment
        .route("/repositories/{id}/pulls/{pull_number}/comments", get(list_for_pull::<B>).post(create::<B>))
        // pulls/create-reply-for-review-comment
        .route("/repositories/{id}/pulls/{pull_number}/comments/{in_reply_to_id}/replies", post(reply::<B>))
        // pulls/list-comments-for-review (pull_request_reviews.rb:303)
        .route("/repositories/{id}/pulls/{pull_number}/reviews/{review_id}/comments", get(list_for_review::<B>))
}
