//! Avatars: every account's avatar is its legacy identicon ([`identicon`]);
//! uploaded avatars are not modelled.
//!
//! The API renders `avatar_url` as `{avatars_base}/u/{id}?v=4`
//! (`gitvault_api_accounts::avatar_url` and the other serializers), where
//! `avatars_base` is `GITVAULT_AVATARS_BASE`, by default the web base with
//! an `avatars.` host label, or `{web base}/avatars` when the web base is an
//! IP address or `localhost` (see `gitvault-server`'s `config.rs`). Served:
//!
//! | Form | Routes |
//! |---|---|
//! | Path (appliance without subdomain isolation, IP and localhost bases) | `GET /avatars/u/{id}`, `GET /avatars/{login}` on this server |
//! | Host (`https://avatars.example.com`) | `GET /u/{id}`, `GET /{login}` for requests whose `Host` is the avatars base's host ([`host_to_path`] maps them onto the path form) |
//!
//! A base with another path (`GITVAULT_AVATARS_BASE=https://cdn.example/x`)
//! needs a proxy that forwards `/x/*` here as `/avatars/*`.
//!
//! These routes sit outside the API middleware (authentication, write
//! guard, rate limits, media types, versioning), as alambic, legacy's
//! avatar service, is outside the API: anyone may fetch an avatar,
//! credentials are ignored, and an `<img>` request's `Accept` is fine.
//! [`crate::headers`] still adds the baseline security headers.
//!
//! Responses (`app/controllers/identicons_controller.rb`, and the alambic
//! proxy in `app/api/enterprise/avatars.rb`):
//!
//! - `?s=` (alambic's size parameter) or `?size=`: the edge in pixels,
//!   clamped to 1..=[`MAX_SIZE`]; absent or invalid is legacy's 420.
//! - `200 image/png`, `Cache-Control: public, max-age=3600` (the enterprise
//!   proxy's TTL, GHES's default `avatars_max_age`), a strong `ETag` of the
//!   seed and size (`If-None-Match` gives 304), `Content-Disposition:
//!   inline; filename="identicon.png"`, `X-Content-Type-Options: nosniff`,
//!   `Content-Security-Policy: default-src 'none'` and
//!   `Cross-Origin-Resource-Policy: cross-origin` (pages on the web host
//!   embed them).
//! - An unknown id or login is `404 text/plain`, as the identicons
//!   controller answers an unknown login.

pub mod identicon;

use std::collections::HashMap;
use std::sync::Arc;

use axum::extract::{Path, Query, Request, State};
use axum::http::header::{
    CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_SECURITY_POLICY, CONTENT_TYPE, ETAG, IF_NONE_MATCH, X_CONTENT_TYPE_OPTIONS,
};
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Router;

use gitvault_api::repos::ReposBackend;
use gitvault_repos::store::AccountLookup;

use crate::state::{Core, Full};

/// Largest served edge, in pixels (alambic's largest avatar size).
pub const MAX_SIZE: u32 = 460;
/// Edge when no size is asked for: legacy's identicon canvas.
pub const DEFAULT_SIZE: u32 = identicon::NATIVE_SIZE;
/// The path-form prefix.
pub const PATH_PREFIX: &str = "/avatars";

const CACHE: &str = "public, max-age=3600";
const CSP: &str = "default-src 'none'";
const CORP: HeaderName = HeaderName::from_static("cross-origin-resource-policy");

/// The path-form routes.
pub fn routes(full: Arc<Full>) -> Router {
    Router::new()
        .route("/avatars/u/{id}", get(by_id))
        .route("/avatars/{login}", get(by_login))
        .with_state(full)
}

/// The edge asked for by `s` or `size`.
pub fn size(query: &HashMap<String, String>) -> u32 {
    ["s", "size"]
        .iter()
        .find_map(|k| query.get(*k).and_then(|v| v.trim().parse::<u32>().ok()).filter(|n| *n > 0))
        .map_or(DEFAULT_SIZE, |n| n.min(MAX_SIZE))
}

async fn by_id(
    State(full): State<Arc<Full>>,
    Path(id): Path<String>,
    Query(query): Query<HashMap<String, String>>,
    headers: HeaderMap,
) -> Response {
    let account = id.parse::<u64>().ok().and_then(|id| full.core.accounts.by_id(id));
    respond(account.map(|a| a.id), &query, &headers)
}

async fn by_login(
    State(full): State<Arc<Full>>,
    Path(login): Path<String>,
    Query(query): Query<HashMap<String, String>>,
    headers: HeaderMap,
) -> Response {
    respond(full.core.accounts.by_login(&login).map(|a| a.id), &query, &headers)
}

fn respond(account: Option<u64>, query: &HashMap<String, String>, headers: &HeaderMap) -> Response {
    let Some(id) = account else { return not_found() };
    let seed = identicon::identicon_id(id);
    let size = size(query);
    let etag = format!("\"{seed}-{size}\"");
    let fresh = headers
        .get_all(IF_NONE_MATCH)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .map(|t| t.trim().trim_start_matches("W/"))
        .any(|t| t == etag || t == "*");
    let mut res = if fresh {
        StatusCode::NOT_MODIFIED.into_response()
    } else {
        let mut r = identicon::png(&seed, size).into_response();
        r.headers_mut().insert(CONTENT_TYPE, HeaderValue::from_static("image/png"));
        r.headers_mut().insert(CONTENT_DISPOSITION, HeaderValue::from_static("inline; filename=\"identicon.png\""));
        r
    };
    let h = res.headers_mut();
    h.insert(CACHE_CONTROL, HeaderValue::from_static(CACHE));
    h.insert(ETAG, HeaderValue::from_str(&etag).expect("hex and digits"));
    secure(h);
    res
}

fn secure(h: &mut HeaderMap) {
    h.insert(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    h.insert(CONTENT_SECURITY_POLICY, HeaderValue::from_static(CSP));
    h.insert(CORP, HeaderValue::from_static("cross-origin"));
}

fn not_found() -> Response {
    let mut res = (StatusCode::NOT_FOUND, "Not Found\n").into_response();
    let h = res.headers_mut();
    h.insert(CONTENT_TYPE, HeaderValue::from_static("text/plain; charset=utf-8"));
    h.insert(CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    secure(h);
    res
}

/// The authority of a `scheme://authority[/path]` base, and whether it has a path.
fn authority(base: &str) -> Option<(String, bool)> {
    let rest = base.split_once("://")?.1;
    let (auth, path) = rest.split_once('/').unwrap_or((rest, ""));
    (!auth.is_empty()).then(|| (auth.to_ascii_lowercase(), !path.trim_matches('/').is_empty()))
}

/// The host that serves avatars in the host form: the avatars base's
/// authority when the base has no path and is neither the API nor the web
/// host (a base on those hosts would take their paths).
pub fn avatars_host(avatars_base: &str, api_base: &str, web_base: &str) -> Option<String> {
    let (host, has_path) = authority(avatars_base)?;
    let taken = [api_base, web_base].iter().any(|b| authority(b).is_some_and(|(a, _)| a == host));
    (!has_path && !taken).then_some(host)
}

/// [`avatars_host`] for the application's configuration.
pub fn configured_host(full: &Full) -> Option<String> {
    let cfg = <Core as ReposBackend>::repos_config(&full.core);
    avatars_host(&cfg.avatars_base, &cfg.api_base, &cfg.web_base)
}

/// `axum::middleware::map_request_with_state` body: a request to the
/// avatars host (`Host`, or the HTTP/2 authority) has its path put under
/// [`PATH_PREFIX`], so `/u/1` there is `/avatars/u/1` here, and every other
/// path on that host is not found.
pub async fn host_to_path(State(host): State<Arc<Option<String>>>, mut req: Request) -> Request {
    let Some(host) = host.as_deref() else { return req };
    let asked = req
        .uri()
        .authority()
        .map(|a| a.as_str().to_owned())
        .or_else(|| req.headers().get(axum::http::header::HOST).and_then(|v| v.to_str().ok()).map(str::to_owned));
    if !asked.is_some_and(|a| a.eq_ignore_ascii_case(host)) {
        return req;
    }
    let pq = req.uri().path_and_query().map_or("/", |pq| pq.as_str());
    if let Ok(uri) = Uri::try_from(format!("{PATH_PREFIX}{pq}")) {
        *req.uri_mut() = uri;
    }
    req
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    #[test]
    fn sizes_are_clamped() {
        assert_eq!(size(&q(&[])), 420);
        assert_eq!(size(&q(&[("s", "40")])), 40);
        assert_eq!(size(&q(&[("size", "64")])), 64);
        assert_eq!(size(&q(&[("s", "40"), ("size", "64")])), 40);
        assert_eq!(size(&q(&[("s", "9999")])), MAX_SIZE);
        assert_eq!(size(&q(&[("s", "0")])), 420);
        assert_eq!(size(&q(&[("s", "-3"), ("size", "12")])), 12);
        assert_eq!(size(&q(&[("s", "big")])), 420);
    }

    #[test]
    fn host_form_only_for_a_separate_host() {
        let api = "https://api.gitvault.example";
        let web = "https://gitvault.example";
        assert_eq!(avatars_host("https://avatars.gitvault.example", api, web).as_deref(), Some("avatars.gitvault.example"));
        assert_eq!(avatars_host("https://Avatars.GitVault.example:8443", api, web).as_deref(), Some("avatars.gitvault.example:8443"));
        assert_eq!(avatars_host("http://127.0.0.1:8080/avatars", "http://127.0.0.1:8080", "http://127.0.0.1:8080"), None);
        assert_eq!(avatars_host("https://gitvault.example", api, web), None);
        assert_eq!(avatars_host("https://api.gitvault.example", api, web), None);
        assert_eq!(avatars_host("not a url", api, web), None);
    }
}
