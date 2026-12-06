//! REST discussion endpoints, ported from `app/api/discussions.rb` (the only
//! discussion endpoints legacy's REST API exposes; there are no team
//! discussion endpoints in `app/api`):
//!
//! | operation id | route |
//! |---|---|
//! | `discussions/list-for-repo` | `GET /repositories/{id}/discussions` |
//! | `discussions/get` | `GET /repositories/{id}/discussions/{number}` |
//! | `discussions/list-discussion-comments` | `GET /repositories/{id}/discussions/{number}/comments` |
//!
//! Bodies are `discussion_hash`, `discussion_category_hash` and
//! `discussion_comment_hash` (app/api/serializer/discussions_dependency.rb).
//! [`webhook`] builds the `discussion` and `discussion_comment` webhook
//! payload bodies (data only).
//!
//! Mount with `.merge(gitvault_api_discussions::routes::<B>().with_state(backend))`.

mod handlers;
pub mod memory;
pub mod serial;
pub mod webhook;

/// The domain crate, re-exported so the assembled application can name
/// its stores and types.
pub use gitvault_discussions;

use std::future::Future;
use std::sync::Arc;

use axum::routing::get;
use axum::Router;

use gitvault_api::ApiConfig;
use gitvault_core::auth::{Authenticator, Authorizer};
use gitvault_core::ids::RepoId;
use gitvault_discussions::ids::UserId;
use gitvault_discussions::DiscussionStore;
use gitvault_timeline::reaction::ReactionCounts;

pub use memory::MemBackend;

/// What the endpoints need to know about a repository.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscussionRepo {
    pub id: RepoId,
    /// `owner/name`, used in URLs.
    pub full_name: String,
    pub public: bool,
    /// `discussions_on?`; off answers 410.
    pub discussions_enabled: bool,
}

/// A user as `simple_user_hash` renders it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserView {
    pub id: u64,
    pub login: String,
    pub bot: bool,
}

/// Which object reactions are counted for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReactionTarget {
    Discussion(gitvault_discussions::DiscussionId),
    Comment(gitvault_discussions::CommentId),
}

/// URL bases that appear in bodies.
#[derive(Clone, Debug)]
pub struct DiscussionsConfig {
    pub api: ApiConfig,
    /// `GitVault.url`, for `html_url`.
    pub web_base: String,
    pub avatars_base: String,
}

pub trait DiscussionsBackend: Send + Sync + 'static {
    type Store: DiscussionStore;
    type Authn: Authenticator;
    type Authz: Authorizer;

    fn store(&self) -> &Self::Store;
    fn authn(&self) -> &Self::Authn;
    /// Read access to a private repository is `decide(.., Action::ReadRefs, ..)`;
    /// credentials narrow through the authorizer.
    fn authz(&self) -> &Self::Authz;
    fn config(&self) -> &DiscussionsConfig;

    fn repo(&self, id: RepoId) -> impl Future<Output = Option<DiscussionRepo>> + Send;
    fn user(&self, id: UserId) -> impl Future<Output = Option<UserView>> + Send;
    /// `author_association(current_user)`, such as `"OWNER"` or `"NONE"`.
    fn author_association(&self, repo: RepoId, author: Option<UserId>) -> impl Future<Output = &'static str> + Send;
    fn reactions(&self, target: ReactionTarget) -> impl Future<Output = ReactionCounts> + Send;
    /// Labels applied to a discussion, already rendered as `label_hash`.
    /// Discussion labels are not modelled in the domain crate yet.
    fn labels(&self, discussion: gitvault_discussions::DiscussionId) -> impl Future<Output = Vec<serde_json::Value>> + Send;
}

pub fn routes<B: DiscussionsBackend>() -> Router<Arc<B>> {
    Router::new()
        .route("/repositories/{id}/discussions", get(handlers::list::<B>))
        .route("/repositories/{id}/discussions/{number}", get(handlers::get_one::<B>))
        .route("/repositories/{id}/discussions/{number}/comments", get(handlers::comments::<B>))
}

#[cfg(test)]
mod tests;
