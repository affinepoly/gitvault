//! Git write endpoints, ported from:
//!
//! - `app/api/repository_contents.rb`: create or update a file (PUT, `:126`)
//!   and delete a file (DELETE, `:259`);
//! - `app/api/git_blobs.rb:44`, `git_trees.rb:130`, `git_commits.rb:28`,
//!   `git_tags.rb:27`: create blob, tree, commit and tag objects;
//! - `app/api/repository_branches.rb:102`: merge a branch (`repos/merge`).
//!
//! Served, like the rest of `gitvault-api`, under the legacy internal paths
//! `/repositories/{id}/...` (the edge rewrites `/repos/{owner}/{repo}`).
//!
//! Objects are written through [`gitvault_git_write::ObjectWriter`]; every
//! ref move (contents commits, merges) goes through
//! `gitvault_core::service::UpdateRefService`, so protections, rulesets,
//! hooks, the workflow-file rule, compare-and-swap and the outbox all apply.

mod common;
mod contents;
mod git_data;
mod merges;

use std::sync::Arc;

use axum::routing::{post, put};
use axum::Router;

use gitvault_api::git_objects::ObjectsBackend;
use gitvault_api::{ApiConfig, Backend};
use gitvault_core::auth::Principal;
use gitvault_git_write::ObjectWriter;

/// A git identity without a time: `(name, email)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitIdentity {
    pub name: String,
    pub email: String,
}

/// What the write endpoints need beyond [`ObjectsBackend`].
pub trait ContentsBackend: ObjectsBackend {
    type Writer: ObjectWriter;

    fn writer(&self) -> &Self::Writer;

    /// `current_user.git_author_name` / `git_author_email`: the default
    /// author (and committer) of commits and taggers of tags. Users are not
    /// looked up yet, so the default is a placeholder per actor id.
    fn git_author(&self, principal: &Principal) -> GitIdentity {
        let id = principal.actor_id().unwrap_or(0);
        GitIdentity { name: format!("user-{id}"), email: format!("{id}+user@users.noreply.gitvault.com") }
    }

    /// `GitVault.web_committer_name` / `web_committer_email`: the committer
    /// of merge commits (`CommitsCollection#web_committer_signature`).
    fn web_committer(&self) -> GitIdentity {
        GitIdentity { name: "GitVault".into(), email: "noreply@gitvault.com".into() }
    }

    /// Seconds since the epoch, for default commit and tag times.
    fn now(&self) -> i64 {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
    }
}

/// The routes, without state. Mount with
/// `.merge(gitvault_api_contents::routes::<B>().with_state(backend))`.
pub fn routes<B: ContentsBackend>() -> Router<Arc<B>> {
    Router::new()
        // repos/create-or-update-file-contents, repos/delete-file
        .route("/repositories/{id}/contents/{*path}", put(contents::put_file::<B>).delete(contents::delete_file::<B>))
        // git/create-blob
        .route("/repositories/{id}/git/blobs", post(git_data::create_blob::<B>))
        // git/create-tree
        .route("/repositories/{id}/git/trees", post(git_data::create_tree::<B>))
        // git/create-commit
        .route("/repositories/{id}/git/commits", post(git_data::create_commit::<B>))
        // git/create-tag
        .route("/repositories/{id}/git/tags", post(git_data::create_tag::<B>))
        // repos/merge
        .route("/repositories/{id}/merges", post(merges::merge::<B>))
}

/// A [`ContentsBackend`] from an [`ObjectsBackend`] (such as
/// `gitvault_api::Deps` over `GitCli` with the in-memory stores) and an
/// object writer.
pub struct ContentsDeps<B, W> {
    pub base: B,
    pub writer: W,
}

impl<B: ObjectsBackend, W: ObjectWriter + 'static> Backend for ContentsDeps<B, W> {
    type Refs = B::Refs;
    type Tx = B::Tx;
    type Reconcile = B::Reconcile;
    type Authz = B::Authz;
    type Authn = B::Authn;
    type Dir = B::Dir;
    type Protections = B::Protections;
    type Hooks = B::Hooks;
    type Rulesets = B::Rulesets;

    fn refs(&self) -> &Self::Refs {
        self.base.refs()
    }
    fn tx(&self) -> &Self::Tx {
        self.base.tx()
    }
    fn reconcile(&self) -> &Self::Reconcile {
        self.base.reconcile()
    }
    fn authz(&self) -> &Self::Authz {
        self.base.authz()
    }
    fn authn(&self) -> &Self::Authn {
        self.base.authn()
    }
    fn directory(&self) -> &Self::Dir {
        self.base.directory()
    }
    fn protections(&self) -> &Self::Protections {
        self.base.protections()
    }
    fn hooks(&self) -> &Self::Hooks {
        self.base.hooks()
    }
    fn rulesets(&self) -> &Self::Rulesets {
        self.base.rulesets()
    }
    fn config(&self) -> &ApiConfig {
        self.base.config()
    }
}

impl<B: ObjectsBackend, W: ObjectWriter + 'static> ObjectsBackend for ContentsDeps<B, W> {
    type Objects = B::Objects;

    fn objects(&self) -> &Self::Objects {
        self.base.objects()
    }
    fn web_base(&self) -> String {
        self.base.web_base()
    }
    fn raw_base(&self) -> String {
        self.base.raw_base()
    }
}

impl<B: ObjectsBackend, W: ObjectWriter + 'static> ContentsBackend for ContentsDeps<B, W> {
    type Writer = W;

    fn writer(&self) -> &W {
        &self.writer
    }
}
