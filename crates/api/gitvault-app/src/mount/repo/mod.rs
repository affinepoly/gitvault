//! Repository features: one submodule per mounted crate (its stores, its
//! backend impl for [`Full`], and where needed its route subset).
//!
//! Mounted: [`checks`] (plus the commit splat hook [`commit_checks`]),
//! [`archives`] (API routes; codeload is another host), [`contents`]
//! (object writes and ref moves through the core), [`release_assets`]
//! (plus the release hooks), [`repo_admin`] (create-fork included;
//! transfers to another user are refused), [`dependency_graph`],
//! [`packages`], [`pages`] (sites, builds, deployment statuses; the health
//! check and deployment creation are held back; the build engine is
//! [`pages_engine`]), [`migrations`] (exports only), [`actions`]
//! (every route, over the run engine; the runner's own endpoints are
//! dispatched in front of the API by [`actions::RunnerEndpoints`]),
//! [`environments`] (deployment environments; their secrets
//! and variables are Actions routes), [`webhooks`] (repository and
//! organization hooks), [`code_scanning`] (the code scanning routes of
//! `gitvault-api-security`: SARIF uploads, alerts, analyses).
//!
//! Not mounted:
//! - `gitvault-api-wikis`: its one route, `POST /internal/wikis/audits`,
//!   is authenticated only by the timestamp-only `Request-HMAC`.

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

pub mod actions;
pub mod archives;
pub mod checks;
pub mod code_scanning;
pub mod contents;
pub mod dependency_graph;
pub mod environments;
pub mod migrations;
pub mod packages;
pub mod pages;
pub mod pages_engine;
pub mod release_assets;
pub mod repo_admin;
pub mod webhooks;

// Crates of this group not mounted yet (remove each line when mounting).
use gitvault_api_wikis as _;

pub struct Stores {
    pub checks: checks::Stores,
    pub code_scanning: code_scanning::Stores,
    pub contents: contents::Stores,
    pub archives: archives::Stores,
    pub release_assets: release_assets::Stores,
    pub repo_admin: repo_admin::Stores,
    pub dependency_graph: dependency_graph::Stores,
    pub packages: packages::Stores,
    pub pages: pages::Stores,
    pub migrations: migrations::Stores,
    pub actions: actions::Stores,
    pub environments: environments::Stores,
    pub webhooks: webhooks::Stores,
}

impl Stores {
    pub fn new(core: &Arc<Core>) -> Self {
        Stores {
            checks: checks::Stores::default(),
            code_scanning: code_scanning::Stores::default(),
            contents: contents::Stores::new(core),
            archives: archives::Stores::new(core),
            release_assets: release_assets::Stores::default(),
            repo_admin: repo_admin::Stores::new(core),
            dependency_graph: dependency_graph::Stores::new(core),
            packages: packages::Stores::new(core),
            pages: pages::Stores::new(core),
            migrations: migrations::Stores::new(core),
            actions: actions::Stores::new(&core.config.web_base, actions::ActionsConfig::default()),
            environments: environments::Stores::default(),
            webhooks: webhooks::Stores::default(),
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
        .merge(pages::routes())
        // Exports only: the source import routes are held back.
        .merge(gitvault_api_migrations::export_routes::<Full>())
        // Every route, over the run engine (see `actions`).
        .merge(gitvault_api_actions::routes::<Full>())
        .merge(gitvault_api_environments::EnvironmentsApi::routes::<Full>())
        .merge(gitvault_api_webhooks::routes::<Full>())
        // Code scanning only: see `code_scanning` for what is held back.
        .merge(gitvault_api_security::code_scanning_routes::<Full>())
}

/// A store call from synchronous code (`gitvault_api::stores::wait_now`):
/// in-memory stores answer at once, MySQL stores are waited for.
fn ready_now<F: std::future::Future>(f: F) -> Option<F::Output> {
    gitvault_api::stores::wait_now(f)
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
