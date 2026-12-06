//! Repository features: one submodule per mounted crate (its stores, its
//! backend impl for [`Full`], and where needed its route subset).
//!
//! Mounted: [`checks`] (plus the commit splat hook [`commit_checks`]),
//! [`archives`] (API routes; codeload is another host), [`contents`]
//! (object writes and ref moves through the core), [`release_assets`]
//! (plus the release hooks), [`repo_admin`] (without create-fork and
//! transfer), [`dependency_graph`], [`packages`], [`migrations`] (exports
//! only).
//!
//! Not mounted:
//! - `gitvault-api-wikis`: its one route, `POST /internal/wikis/audits`,
//!   is authenticated only by the timestamp-only `Request-HMAC`.
//! - `gitvault-api-pages`: reads and writes are authorized as `ReadRefs` /
//!   `WriteRef` (contents) where legacy needs `pages: read/write`
//!   (`roles.rb:728-756`), CNAME commits need the object writer, and the
//!   build, deploy and OIDC ports have only in-memory fakes.
//! - `gitvault-api-actions`: workflows/runs/jobs/artifacts are
//!   `ReadRefs`/`WriteRef` where legacy needs `actions: read/write`, and
//!   secrets/variables are `WriteRef` where legacy needs the
//!   `secrets`/`variables` permissions or classic `repo` (a `public_repo`
//!   token passes `WriteRef` on a public repository); its secret-key, token
//!   signer, runner and dispatch ports are fakes (a fixed public key,
//!   unsigned `user:scope:expiry` runner tokens).
//! - `gitvault-api-webhooks`: repository hooks are `AdminRepo`, which a
//!   classic `public_repo`/`repo` token passes, where legacy needs the
//!   `read/write/admin:repo_hook` scopes (`roles.rb:1030-1052`); the
//!   organization hooks would conflict with `/organizations/{organization_id}`
//!   (they take `{id}`) and accept sessions only.
//! - `gitvault-lfs`: served on the git host (`/{owner}/{repo}.git/info/lfs`,
//!   its hrefs point there); `gitvault_api::rewrite` has no rule for that
//!   form, so the API host cannot reach it.

use std::collections::HashMap;
use std::sync::Arc;

use axum::extract::{Path, Query, RawQuery, State};
use axum::http::{HeaderMap, Method};
use axum::response::Response;
use axum::Router;
use serde_json::Value;

use gitvault_api::releases::Release;
use gitvault_api::shared::request::Authed;
use gitvault_core::ports::RepoInfo;

use crate::state::{Core, Full};

pub mod archives;
pub mod checks;
pub mod contents;
pub mod dependency_graph;
pub mod migrations;
pub mod packages;
pub mod release_assets;
pub mod repo_admin;

// Crates of this group not mounted yet (remove each line when mounting).
use gitvault_api_wikis as _;
use gitvault_api_pages as _;
use gitvault_api_actions as _;
use gitvault_api_webhooks as _;
use gitvault_lfs as _;

pub struct Stores {
    pub checks: checks::Stores,
    pub contents: contents::Stores,
    pub archives: archives::Stores,
    pub release_assets: release_assets::Stores,
    pub repo_admin: repo_admin::Stores,
    pub dependency_graph: dependency_graph::Stores,
    pub packages: packages::Stores,
    pub migrations: migrations::Stores,
}

impl Stores {
    pub fn new(core: &Arc<Core>) -> Self {
        Stores {
            checks: checks::Stores::default(),
            contents: contents::Stores::new(core),
            archives: archives::Stores::new(core),
            release_assets: release_assets::Stores::default(),
            repo_admin: repo_admin::Stores::new(core),
            dependency_graph: dependency_graph::Stores::new(core),
            packages: packages::Stores::new(core),
            migrations: migrations::Stores::new(core),
        }
    }
}

pub fn routes() -> Router<Arc<Full>> {
    Router::new()
        .merge(gitvault_api_checks::routes::<Full>())
        .merge(gitvault_api_contents::routes::<Full>())
        .merge(gitvault_api_archives::routes::<Full>())
        .merge(gitvault_api_release_assets::routes::<Full>())
        .merge(repo_admin::routes())
        .merge(gitvault_api_dependency_graph::routes::<Full>())
        .merge(gitvault_api_packages::routes::<Full>())
        // Exports only: the source import routes are held back.
        .merge(gitvault_api_migrations::export_routes::<Full>())
}

/// Polls a future once. The in-memory stores answer without waiting; a
/// store that would wait gives `None`.
fn ready_now<F: std::future::Future>(f: F) -> Option<F::Output> {
    use std::task::{Context, Poll, Waker};
    let mut f = std::pin::pin!(f);
    match f.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(v) => Some(v),
        Poll::Pending => None,
    }
}

/// The active repository row, when the store answers at once.
pub(crate) fn repo_row(full: &Full, id: gitvault_core::ids::RepoId) -> Option<gitvault_repos::model::Repository> {
    use gitvault_repos::store::RepoStore;
    match ready_now(full.core.repos.get(id)) {
        Some(Ok(Some(r))) if r.active => Some(r),
        _ => None,
    }
}

/// `repo.public?` for an active repository; anything unreadable is private.
pub(crate) fn repo_is_public(full: &Full, id: gitvault_core::ids::RepoId) -> bool {
    repo_row(full, id).is_some_and(|r| r.visibility == gitvault_repos::model::Visibility::Public)
}

/// `simple_repository_hash` for an active repository. `repository_hash`
/// stands in for it (a superset of its fields).
pub(crate) fn simple_repository_json(full: &Full, id: gitvault_core::ids::RepoId) -> Option<String> {
    use gitvault_api::repos::body::{repository_hash, HashOptions};
    use gitvault_api::repos::ReposBackend;
    let row = repo_row(full, id)?;
    serde_json::to_string(&repository_hash(full.repos_config(), &row, HashOptions::default())).ok()
}

/// A random version-4 UUID (`SimpleUUID::UUID.new.to_guid`), from the
/// standard library's randomly keyed hasher.
pub(crate) fn new_uuid(full: &Full) -> String {
    use std::hash::{BuildHasher, Hasher};
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let word = |salt: u64| {
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u64(salt);
        h.write_i64(full.now());
        h.write_u64(COUNTER.fetch_add(1, Ordering::Relaxed));
        h.finish()
    };
    let (a, b) = (word(1), word(2));
    format!(
        "{:08x}-{:04x}-4{:03x}-{:04x}-{:012x}",
        a >> 32,
        (a >> 16) & 0xffff,
        a & 0x0fff,
        ((b >> 48) & 0x3fff) | 0x8000,
        b & 0xffff_ffff_ffff
    )
}

/// Unix seconds.
pub(crate) fn unix_now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// Paths whose handlers authenticate on their own (the auth middleware
/// lets them through).
pub fn skip_auth(_path: &str) -> bool {
    false
}

/// Mutating-verb paths that change no state (allowed when ephemeral writes
/// are off).
pub fn write_exempt(_method: &Method, _path: &str) -> bool {
    false
}

/// `GET /repositories/{id}/commits/{*rest}` where `rest` ends in
/// `/check-runs` or `/check-suites` (after a non-empty ref).
pub async fn commit_checks(
    full: Arc<Full>,
    id: String,
    rest: String,
    query: HashMap<String, String>,
    raw_query: Option<String>,
    authed: Authed,
    headers: HeaderMap,
) -> Response {
    gitvault_api_checks::commit_suffix::<Full>(
        State(full),
        Path((id, rest)),
        Query(query),
        RawQuery(raw_query),
        authed,
        headers,
    )
    .await
}

/// `release_hash`'s `assets` for a release.
pub async fn release_assets_json(full: &Full, repo: &RepoInfo, release: &Release) -> Vec<Value> {
    release_assets::assets_json(full, repo, release).await
}

/// Deletes what depends on a release before its row goes.
pub async fn release_deleting(full: &Full, repo: &RepoInfo, release: &Release) -> Result<(), String> {
    release_assets::release_deleting(full, repo, release).await
}
