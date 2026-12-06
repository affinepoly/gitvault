//! Commit comment and commit comment reaction endpoints.
//!
//! Ported from `app/api/repository_commit_comments.rb` (cited `C`) and
//! `app/api/repository_commit_comment_reactions.rb` (cited `R`). Access rules
//! from `config/access_control/commit_comments_access.rb` and
//! `reactions_access.rb`. JSON from `commit_comment_hash`
//! (`app/api/serializer/repositories_dependency.rb:748-773`) and
//! `reaction_hash` (`app/api/serializer/reactions_dependency.rb:47-58`). The
//! model and its validation are `gitvault_commit_comments`.
//!
//! Paths are the legacy internal ones (`/repositories/{id}/...`). Mount with
//! `.merge(gitvault_api_commit_comments::routes::<B>().with_state(backend))`.
//!
//! The per-commit routes are legacy splats (`commits/*/comments`, C:54,96),
//! so a ref may contain `/`. They are served by a
//! `/repositories/{id}/commits/{*commit_ref}` catch-all that answers only paths
//! ending in `/comments`. `gitvault_api::git_objects` registers the same
//! catch-all for GET (repos/get-commit), and the router refuses two GET
//! handlers on one pattern, so:
//!
//! - [`routes`] serves GET and POST on the catch-all (standalone use);
//! - [`routes_beside_git_objects`] serves only POST on it, for merging with
//!   `git_objects::routes`. That module's get-commit handler already steps
//!   aside for the `/comments` suffix (`shared::routes::COMMIT_SUFFIXES`);
//!   it must call [`list_for_commit`] there instead of answering 404.

mod handlers;
mod json;
pub mod memory;
mod serial;

/// The domain crate, re-exported so the assembled application can name
/// its stores and types.
pub use gitvault_commit_comments;

use std::future::Future;
use std::sync::Arc;

use axum::routing::{delete, get, post};
use axum::Router;

use gitvault_api::Backend;
use gitvault_commit_comments::model::WriteFacts;
use gitvault_commit_comments::ports::{CommitCommentReactionStore, CommitCommentStore};
use gitvault_core::error::StorageError;
use gitvault_core::ports::RepoInfo;
use gitvault_timeline::association::AuthorAssociation;
use gitvault_timeline::ids::UserId;

pub use handlers::{create_for_commit, list_for_commit};

/// `find_commit!` (`app/api/app/finders_dependency.rb:111-128`).
pub trait CommitResolver: Send + Sync {
    /// `repo.ref_to_sha(rev)` then the commit lookup: the full commit oid,
    /// or `None` when there is no such commit.
    fn resolve<'a>(&'a self, repo: &'a RepoInfo, rev: &'a str)
        -> impl Future<Output = Result<Option<String>, StorageError>> + Send + 'a;
}

/// What a write is, for [`CommentLookups::write_facts`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WriteKind {
    Create,
    Update,
}

/// Facts from other domains (users, blocks, interaction limits, commit
/// locks) and the nested user hashes.
pub trait CommentLookups: Send + Sync {
    /// `user_hash(user, content_options)` as JSON text; `None` is `null`.
    fn user_hash(&self, user: Option<UserId>) -> impl Future<Output = Option<String>> + Send + '_;
    /// `simple_user_hash(user, content_options)` as JSON text.
    fn simple_user_hash(&self, user: UserId) -> impl Future<Output = Option<String>> + Send + '_;
    /// `comment.author_association(current_user)`
    /// (`gitvault_timeline::association::author_association` with
    /// `Associable::Comment`).
    fn author_association<'a>(
        &'a self,
        repo: &'a RepoInfo,
        author: Option<UserId>,
        viewer: Option<UserId>,
    ) -> impl Future<Output = AuthorAssociation> + Send + 'a;
    /// `actor.must_verify_email?` (content authorization).
    fn must_verify_email(&self, user: UserId) -> impl Future<Output = bool> + Send + '_;
    /// `user.spammy?`, stored as `user_hidden` on new comments and reactions.
    fn is_spammy(&self, user: UserId) -> impl Future<Output = bool> + Send + '_;
    /// The model validation facts for `actor` writing on `commit_id`
    /// (`WriteFacts::content` is filled in by the caller).
    fn write_facts<'a>(
        &'a self,
        repo: &'a RepoInfo,
        actor: UserId,
        commit_id: &'a str,
        kind: WriteKind,
    ) -> impl Future<Output = WriteFacts> + Send + 'a;
}

/// Deployment settings and feature flags.
#[derive(Clone, Debug)]
pub struct CommitCommentSettings {
    /// `GitVault.url`, for `html_url`. `None` derives it from the API base.
    pub web_base: Option<String>,
    /// `GitVault.help_url`, for the email verification error.
    pub help_url: String,
    /// `GitVault.spamminess_check_enabled?`: spammy users' reactions are
    /// left out of the rollup counts.
    pub spamminess_check: bool,
    /// The `restrict_pr_comment_editing_to_authors` feature flag
    /// (`app/api/app/comment_edit_restriction_dependency.rb:17-25`).
    pub restrict_editing_to_authors: bool,
}

impl Default for CommitCommentSettings {
    fn default() -> Self {
        Self {
            web_base: None,
            help_url: "https://docs.gitvault.com".into(),
            spamminess_check: true,
            restrict_editing_to_authors: false,
        }
    }
}

/// What the handlers need.
pub trait CommitCommentsBackend: Send + Sync + 'static {
    type Api: Backend;
    type Comments: CommitCommentStore + CommitCommentReactionStore;
    type Commits: CommitResolver;
    type Lookups: CommentLookups;

    fn api(&self) -> &Self::Api;
    fn comments(&self) -> &Self::Comments;
    fn commits(&self) -> &Self::Commits;
    fn lookups(&self) -> &Self::Lookups;
    fn settings(&self) -> &CommitCommentSettings;
    /// Unix seconds.
    fn now(&self) -> i64;
}

/// Every route, including GET on the per-commit catch-all.
pub fn routes<B: CommitCommentsBackend>() -> Router<Arc<B>> {
    use handlers::*;
    // repos/list-comments-for-commit (C:54), repos/create-commit-comment (C:96)
    common::<B>().route(
        "/repositories/{id}/commits/{*commit_ref}",
        get(commit_splat_list::<B>).post(commit_splat_create::<B>),
    )
}

/// The routes for merging with `gitvault_api::git_objects::routes`: the
/// per-commit list is left to that module's catch-all (see the crate docs).
pub fn routes_beside_git_objects<B: CommitCommentsBackend>() -> Router<Arc<B>> {
    // repos/create-commit-comment (C:96)
    common::<B>().route("/repositories/{id}/commits/{*commit_ref}", post(handlers::commit_splat_create::<B>))
}

/// The routes without the per-commit catch-all, for an application whose
/// own `commits/{*rest}` dispatcher calls [`list_for_commit`] and
/// [`create_for_commit`]. Legacy operation ids in comments.
pub fn common<B: CommitCommentsBackend>() -> Router<Arc<B>> {
    use handlers::*;
    Router::new()
        // repos/list-commit-comments-for-repo (C:10), deprecated create (C:74)
        .route("/repositories/{id}/comments", get(list_for_repo::<B>).post(create_deprecated::<B>))
        // repos/get-commit-comment (C:123), repos/update-commit-comment
        // (PATCH, POST; C:137), repos/delete-commit-comment (C:166)
        .route(
            "/repositories/{id}/comments/{comment_id}",
            get(get_comment::<B>).patch(update_comment::<B>).post(update_comment::<B>).delete(delete_comment::<B>),
        )
        // reactions/list-for-commit-comment (R:8), reactions/create-for-commit-comment (R:32)
        .route(
            "/repositories/{id}/comments/{comment_id}/reactions",
            get(list_reactions::<B>).post(create_reaction::<B>),
        )
        // reactions/delete-for-commit-comment (R:64)
        .route("/repositories/{id}/comments/{comment_id}/reactions/{reaction_id}", delete(delete_reaction::<B>))
}
