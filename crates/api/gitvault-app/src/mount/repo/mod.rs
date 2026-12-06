//! Repository features: checks, contents, archives, release-assets,
//! repo-admin, wikis, pages, lfs, dependency-graph, packages, actions,
//! webhooks, migrations.
//!
//! Not mounted yet.

use std::collections::HashMap;
use std::sync::Arc;

use axum::http::{HeaderMap, Method};
use axum::response::Response;
use axum::Router;
use serde_json::Value;

use gitvault_api::releases::Release;
use gitvault_api::response::ApiError;
use gitvault_api::shared::request::Authed;
use gitvault_core::ports::RepoInfo;

use crate::state::{Core, Full};

// Crates of this group not mounted yet (remove each line when mounting).
use gitvault_api_checks as _;
use gitvault_api_contents as _;
use gitvault_api_archives as _;
use gitvault_api_release_assets as _;
use gitvault_api_repo_admin as _;
use gitvault_api_wikis as _;
use gitvault_api_pages as _;
use gitvault_api_dependency_graph as _;
use gitvault_api_packages as _;
use gitvault_api_actions as _;
use gitvault_api_webhooks as _;
use gitvault_api_migrations as _;
use gitvault_lfs as _;

pub struct Stores {}

impl Stores {
    pub fn new(_core: &Arc<Core>) -> Self {
        Stores {}
    }
}

pub fn routes() -> Router<Arc<Full>> {
    Router::new()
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
    _id: String,
    _rest: String,
    _query: HashMap<String, String>,
    _raw_query: Option<String>,
    _authed: Authed,
    _headers: HeaderMap,
) -> Response {
    ApiError::not_found().render(full.api_config())
}

/// `release_hash`'s `assets` for a release.
pub async fn release_assets_json(_full: &Full, _repo: &RepoInfo, _release: &Release) -> Vec<Value> {
    Vec::new()
}

/// Deletes what depends on a release before its row goes.
pub async fn release_deleting(_full: &Full, _repo: &RepoInfo, _release: &Release) -> Result<(), String> {
    Ok(())
}
