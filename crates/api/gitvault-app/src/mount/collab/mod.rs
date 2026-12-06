//! Issues, pull requests, discussions and what hangs off them: issues,
//! pulls, discussions, timeline, review-comments, commit-comments, notify,
//! activity, search, projects.
//!
//! Not mounted yet.

use std::sync::Arc;

use axum::body::Bytes;
use axum::http::{HeaderMap, Method};
use axum::response::Response;
use axum::Router;

use gitvault_api::response::ApiError;
use gitvault_api::shared::request::Authed;

use crate::state::{Core, Full};

// Crates of this group not mounted yet (remove each line when mounting).
use gitvault_api_issues as _;
use gitvault_api_pulls as _;
use gitvault_api_discussions as _;
use gitvault_api_timeline as _;
use gitvault_api_review_comments as _;
use gitvault_api_commit_comments as _;
use gitvault_api_notify as _;
use gitvault_api_activity as _;
use gitvault_api_search as _;
use gitvault_api_projects as _;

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

/// `GET /repositories/{id}/commits/{rev}/comments`; `rev` is the splat
/// without the `/comments` suffix.
pub async fn commit_comments_list(
    full: Arc<Full>,
    _authed: Authed,
    _headers: HeaderMap,
    _id: String,
    _rev: String,
    _raw_query: Option<String>,
) -> Response {
    ApiError::not_found().render(full.api_config())
}

/// `POST /repositories/{id}/commits/{*rest}`; `rest` is the whole splat.
pub async fn commit_comments_create(
    full: Arc<Full>,
    _authed: Authed,
    _headers: HeaderMap,
    _id: String,
    _rest: String,
    _body: Bytes,
) -> Response {
    ApiError::not_found().render(full.api_config())
}
