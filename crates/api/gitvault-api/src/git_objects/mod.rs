//! Git object read endpoints, ported from `app/api/git_commits.rb`,
//! `git_trees.rb`, `git_blobs.rb`, `git_tags.rb`, `repository_commits.rb`
//! (list and get) and `repository_contents.rb` (get contents).
//!
//! Like `refs.rs`, each handler keeps the legacy order of checks:
//! authenticate, find the repository and check access (404 when hidden),
//! `ensure_repo_content!` (409 for an empty repository), then the
//! endpoint's own validation.
//!
//! This module defines its own backend trait, [`ObjectsBackend`], instead of
//! extending `Backend`, and its routes are mounted with [`routes`].

mod handlers;
pub use handlers::get_commit;
pub mod serial;

use std::sync::Arc;

use axum::routing::get;
use axum::Router;

use gitvault_core::auth::{Authenticator, Authorizer};
use gitvault_core::ports::{
    PreReceiveHooks, ProtectionStore, ReconcileQueue, RefReader, RefStore, RepoDirectory, Transactional,
};
use gitvault_git::objects::ObjectReader;

use crate::{Backend, Deps};

/// What the object endpoints need beyond `Backend`.
pub trait ObjectsBackend: Backend {
    type Objects: ObjectReader + Send + Sync;

    fn objects(&self) -> &Self::Objects;

    /// `GitVault.url`, the web host used in `html_url`. Defaults to the API
    /// base with a leading `api.` host label removed.
    fn web_base(&self) -> String {
        crate::shared::web_base_from_api(&self.config().api_base)
    }

    /// Prefix of `download_url`. Legacy uses the raw host when configured,
    /// else `<web>/raw`; this default is the latter.
    fn raw_base(&self) -> String {
        format!("{}/raw", self.web_base())
    }
}

/// `Deps` serves objects from its ref store when that is also an
/// `ObjectReader` (as `GitCli` is).
impl<R, T, Q, Z, N, D, P, H> ObjectsBackend for Deps<R, T, Q, Z, N, D, P, H>
where
    R: RefStore + RefReader + ObjectReader + Send + Sync + 'static,
    T: Transactional + Send + Sync + 'static,
    Q: ReconcileQueue + Send + Sync + 'static,
    Z: Authorizer + 'static,
    N: Authenticator + 'static,
    D: RepoDirectory + Send + Sync + 'static,
    P: ProtectionStore + Send + Sync + 'static,
    H: PreReceiveHooks + Send + Sync + 'static,
{
    type Objects = R;
    fn objects(&self) -> &R {
        &self.refs
    }
}

/// The routes, without state. Mount with
/// `.merge(git_objects::routes::<B>().with_state(backend))`.
pub fn routes<B: ObjectsBackend>() -> Router<Arc<B>> {
    // repos/get-commit
    routes_without_get_commit::<B>().route("/repositories/{id}/commits/{*commit_ref}", get(handlers::get_commit::<B>))
}

/// [`routes`] without repos/get-commit, for an application that serves
/// `commits/*` through a dispatcher (the check endpoints share the splat).
pub fn routes_without_get_commit<B: ObjectsBackend>() -> Router<Arc<B>> {
    Router::new()
        // git/get-commit
        .route("/repositories/{id}/git/commits/{commit_id}", get(handlers::git_commit::<B>))
        // git/get-tree
        .route("/repositories/{id}/git/trees/{*tree_ref}", get(handlers::git_tree::<B>))
        // git/get-blob
        .route("/repositories/{id}/git/blobs/{sha}", get(handlers::git_blob::<B>))
        // git/get-tag
        .route("/repositories/{id}/git/tags/{tag_id}", get(handlers::git_tag::<B>))
        // repos/list-commits
        .route("/repositories/{id}/commits", get(handlers::list_commits::<B>))
        // repos/get-content
        .route("/repositories/{id}/contents", get(handlers::contents_root::<B>))
        .route("/repositories/{id}/contents/", get(handlers::contents_root::<B>))
        .route("/repositories/{id}/contents/{*path}", get(handlers::contents::<B>))
}
