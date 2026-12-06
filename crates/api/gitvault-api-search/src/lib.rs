//! Search endpoints over `gitvault-search`, ported from `app/api/search.rb`:
//! `GET /search/repositories`, `/search/issues` and `/search/users`.
//!
//! The query language, permission filter, the 1000-result window and the
//! response shape live in the domain crate; this crate adds the request
//! checks of the legacy `before` filter, the 422 bodies, the `Link` header
//! and the item hashes (through [`SearchApiBackend::render`]). Mount with
//! `.merge(gitvault_api_search::routes::<B>().with_state(backend))`.
//!
//! Not ported: the `search` rate-limit family (the platform applies one
//! family to every route), `text-match` highlights, semantic/hybrid issue
//! search, the archived pull request rewrite and code, commit, topic and
//! label search.

pub mod json;
pub mod memory;

/// The domain crate, re-exported so the assembled application can name
/// its stores and types.
pub use gitvault_search;

use std::sync::Arc;

use axum::extract::{RawQuery, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::Response;
use axum::routing::get;
use axum::Router;
use serde_json::value::RawValue;

use gitvault_api::platform::pagination::{LinkCollection, Paginator};
use gitvault_api::response::ApiError;
use gitvault_api::shared::request::{principal, Authed};
use gitvault_api::Backend;
use gitvault_core::auth::Principal;
use gitvault_search::query::sort_expression;
use gitvault_search::query::MAX_OFFSET;
use gitvault_search::{search, Document, Pagination, RepoAccess, ScopeOptions, SearchBackend, SearchError, SearchInput, SearchType, Viewer};

use crate::json::{extend_object, json, raw, raw_text, Obj};

/// Everything the search endpoints need.
pub trait SearchApiBackend: Send + Sync + 'static {
    /// Authentication (and the deployment config).
    type Api: Backend;
    type Engine: SearchBackend;
    type Directory: gitvault_search::Directory + Send + Sync;
    type Access: RepoAccess + Send + Sync;

    fn api(&self) -> &Self::Api;
    /// The index (the domain port).
    fn engine(&self) -> &Self::Engine;
    /// Login and language lookups for qualifiers.
    fn directory(&self) -> &Self::Directory;
    /// Repository lookups for the permission filter.
    fn access(&self) -> &Self::Access;
    /// The viewer for a principal; `None` searches public data only.
    /// `can_search_private` must reflect the credential (legacy
    /// `Api::AccessControl.scope?(current_user, "repo")`).
    fn viewer(&self, principal: &Principal) -> Option<Viewer>;
    /// The item hash for a hit: `repository_hash`, `issue_hash` or
    /// `search_user_hash` (serializer/search_dependency.rb:19-85), as a JSON
    /// object in legacy field order. `None` drops the hit.
    fn render(&self, search_type: SearchType, doc: &Document, viewer: Option<&Viewer>) -> Option<String>;
}

/// The routes. Legacy operation ids in comments.
pub fn routes<B: SearchApiBackend>() -> Router<Arc<B>> {
    Router::new()
        // search/repos (search.rb:238)
        .route("/search/repositories", get(repositories::<B>))
        // search/issues-and-pull-requests (search.rb:289)
        .route("/search/issues", get(issues::<B>))
        // search/users (search.rb:175)
        .route("/search/users", get(users::<B>))
}

async fn repositories<B: SearchApiBackend>(s: State<Arc<B>>, q: RawQuery, a: Authed, h: HeaderMap) -> Response {
    handle(SearchType::Repositories, s, q, a, h)
}

async fn issues<B: SearchApiBackend>(s: State<Arc<B>>, q: RawQuery, a: Authed, h: HeaderMap) -> Response {
    handle(SearchType::Issues, s, q, a, h)
}

async fn users<B: SearchApiBackend>(s: State<Arc<B>>, q: RawQuery, a: Authed, h: HeaderMap) -> Response {
    handle(SearchType::Users, s, q, a, h)
}

/// Rack form decoding to bytes, so invalid UTF-8 in `q` can be reported.
fn form_decode(s: &str) -> Vec<u8> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < b.len() => {
                let hex = |c: u8| (c as char).to_digit(16);
                match (hex(b[i + 1]), hex(b[i + 2])) {
                    (Some(h), Some(l)) => {
                        out.push((h * 16 + l) as u8);
                        i += 2;
                    }
                    _ => out.push(b'%'),
                }
            }
            c => out.push(c),
        }
        i += 1;
    }
    out
}

/// Query parameters as Rack sees them: the last value of a repeated key wins.
fn params(raw_query: Option<&str>) -> Vec<(String, Vec<u8>)> {
    let mut out: Vec<(String, Vec<u8>)> = Vec::new();
    for pair in raw_query.unwrap_or("").split('&').filter(|s| !s.is_empty()) {
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        let k = String::from_utf8_lossy(&form_decode(k)).into_owned();
        let v = form_decode(v);
        match out.iter_mut().find(|(ek, _)| *ek == k) {
            Some(e) => e.1 = v,
            None => out.push((k, v)),
        }
    }
    out
}

fn param<'a>(ps: &'a [(String, Vec<u8>)], key: &str) -> Option<&'a [u8]> {
    ps.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_slice())
}

fn param_str<'a>(ps: &'a [(String, Vec<u8>)], key: &str) -> Option<&'a str> {
    param(ps, key).and_then(|v| std::str::from_utf8(v).ok())
}

/// `deliver_error! 422, errors: [api_error(:Search, :q, code, ...)]`. Ruby
/// `api_error` merges `resource, field, code` into the options hash, so a
/// `message` option comes first (error_dependency.rb:37-39, 62-110).
fn q_error(docs_base: &str, code: &str, message: Option<&str>, doc: &str) -> Response {
    let mut err = Obj::new();
    if let Some(m) = message {
        err = err.set("message", m);
    }
    let err = err.set("resource", "Search").set("field", "q").set("code", code);
    let body = Obj::new()
        .set("message", "Validation Failed")
        .set_raw("errors", raw(&[err]))
        .set("documentation_url", &format!("{docs_base}{doc}"))
        .set("status", "422");
    json(StatusCode::UNPROCESSABLE_ENTITY, &body)
}

fn handle<B: SearchApiBackend>(
    search_type: SearchType,
    State(b): State<Arc<B>>,
    RawQuery(raw_query): RawQuery,
    authed: Authed,
    headers: HeaderMap,
) -> Response {
    let cfg = b.api().config().clone();
    let mut res = match run(&*b, search_type, raw_query.as_deref(), &authed, &headers) {
        Ok(r) => r,
        Err(e) => e.render(&cfg),
    };
    // `cache_control "no-cache"` (search.rb:154).
    res.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    res
}

fn run<B: SearchApiBackend>(
    b: &B,
    search_type: SearchType,
    raw_query: Option<&str>,
    authed: &Authed,
    headers: &HeaderMap,
) -> Result<Response, ApiError> {
    let cfg = b.api().config();
    let ps = params(raw_query);

    // `before` filter (search.rb:153-167).
    let q = match param(&ps, "q") {
        Some(v) => match std::str::from_utf8(v) {
            Ok(s) => Some(s),
            Err(_) => return Ok(q_error(&cfg.docs_base, "unprocessable", None, "/v3/search")),
        },
        None => None,
    };
    let Some(q) = q.filter(|s| !s.trim().is_empty()) else {
        return Ok(q_error(&cfg.docs_base, "missing", None, "/v3/search"));
    };

    // `control_access :public_site_information`: anyone may search.
    let p = principal(authed, b.api().authn(), headers)?;
    let viewer = b.viewer(&p);

    let pagination = Pagination::from_params(param_str(&ps, "page"), param_str(&ps, "per_page"));
    let input = SearchInput {
        phrase: q,
        viewer: viewer.as_ref(),
        sort: sort_expression(search_type, param_str(&ps, "sort"), param_str(&ps, "order")),
        pagination,
        directory: b.directory(),
        access: b.access(),
        scope: ScopeOptions::default(),
    };
    // `results_for` (search.rb:28-47).
    let result = search(b.engine(), search_type, &input, |doc| {
        b.render(search_type, doc, viewer.as_ref()).map(raw_text)
    });
    let response = match result {
        Ok(r) => r,
        Err(SearchError::Invalid(m)) => return Ok(q_error(&cfg.docs_base, "invalid", Some(&m), "/v3/search/")),
        Err(SearchError::MaxOffset(m)) => {
            let mut e = ApiError::new(422, m);
            e.documentation_path = Some("/v3/search/");
            return Err(e);
        }
        Err(SearchError::Pagination(m)) => return Err(ApiError::new(422, m)),
        Err(SearchError::Unavailable | SearchError::Backend(_)) => return Err(ApiError::status(500)),
    };

    // `search_result_hash` (search_dependency.rb:180-198): score is always 1.0.
    let items: Vec<Box<RawValue>> = response
        .items
        .iter()
        .map(|i| extend_object(&i.item, Obj::new().set("score", &1.0)))
        .collect();
    let body = Obj::new()
        .set("total_count", &response.total_count)
        .set("incomplete_results", &response.incomplete_results)
        .set_raw("items", raw(&items));
    let mut res = json(StatusCode::OK, &body);

    // `deliver` sizes the paginator from `Search::Results#total_entries`,
    // which is capped at `max_offset` (packages/search/app/models/search/results.rb:210-214;
    // delivery_dependency.rb:47-72).
    let mut pager = Paginator::new(param_str(&ps, "page"), param_str(&ps, "per_page"));
    pager.collection_size = Some(response.total_count.min(MAX_OFFSET as u64));
    let path = match search_type {
        SearchType::Repositories => "repositories",
        SearchType::Issues => "issues",
        SearchType::Users => "users",
    };
    let mut links = LinkCollection::new(format!("{}/search/{path}", cfg.api_base), raw_query);
    pager.add_links(&mut links, false);
    if let Some(v) = links.to_header() {
        res.headers_mut().insert(header::LINK, v);
    }
    Ok(res)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_params() {
        let ps = params(Some("q=a+b%20c&q=last&x=%FF"));
        assert_eq!(param_str(&ps, "q"), Some("last"));
        assert_eq!(param(&ps, "x"), Some(&[0xff][..]));
        assert_eq!(param_str(&ps, "x"), None);
    }
}
