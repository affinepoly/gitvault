//! Conditional requests.
//!
//! * [`reject_unsafe_conditionals`] ports `app/api/middleware/conditional_request_header.rb`.
//! * [`etag`] ports `Api::App::CachingHelpers::CacheHeaderSetter#apply`
//!   (`app/api/app/caching_helpers.rb:63-90`, `etag_with` at 152) as called
//!   from `deliver` (`delivery_dependency.rb:167`) for every JSON body, plus
//!   Sinatra's `etag` helper for the 304/412 decision.

use axum::body::{to_bytes, Body};
use axum::extract::Request;
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use sha2::{Digest, Sha256};

use super::Actor;
use crate::response::json_response;

/// `CacheHeaderSetter::DEFAULTS[:max_age]`.
pub const DEFAULT_MAX_AGE: u32 = 60;
/// `DEFAULTS[:vary_headers]`.
const VARY: &[&str] = &["Accept"];
/// `AUTHENTICATED_VARY_HEADERS`.
const AUTHENTICATED_VARY: &[&str] = &["Authorization", "Cookie", "X-GitVault-OTP"];

#[derive(Serialize)]
struct BadRequest {
    message: &'static str,
    documentation_url: &'static str,
    errors: [&'static str; 1],
    status: &'static str,
}

fn is_safe(m: &Method) -> bool {
    matches!(m.as_str(), "GET" | "HEAD" | "OPTIONS" | "TRACE")
}

/// 400 for `If-Match` / `If-Unmodified-Since` on unsafe methods.
pub async fn reject_unsafe_conditionals(req: Request, next: Next) -> Response {
    let h = req.headers();
    if !is_safe(req.method())
        && (h.contains_key(header::IF_MATCH) || h.contains_key(header::IF_UNMODIFIED_SINCE))
    {
        let mut res = json_response(
            StatusCode::BAD_REQUEST,
            &BadRequest {
                message: "Bad Request",
                documentation_url: "https://docs.gitvault.com/en/rest/using-the-rest-api/best-practices-for-using-the-rest-api#use-conditional-requests-if-appropriate",
                errors: ["Conditional request headers are not allowed in unsafe requests unless supported by the endpoint"],
                status: "400",
            },
        );
        // The legacy middleware sends a bare `application/json`.
        res.headers_mut().insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/json"),
        );
        return res;
    }
    next.run(req).await
}

fn header_joined(h: &HeaderMap, name: &str) -> Option<String> {
    let vals: Vec<&str> = h
        .get_all(name)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .collect();
    (!vals.is_empty()).then(|| vals.join(", "))
}

/// `etag_with(fingerprint)`: SHA-256 of the sorted Vary request header
/// values and the body, joined with `:`.
pub fn etag_for(request_headers: &HeaderMap, vary: &[&str], body: &[u8]) -> String {
    let mut keys = vary.to_vec();
    keys.sort_unstable();
    let mut parts: Vec<Vec<u8>> = keys
        .iter()
        .filter_map(|k| header_joined(request_headers, k).map(String::into_bytes))
        .collect();
    parts.push(body.to_vec());
    let hash = Sha256::digest(parts.join(&b':'));
    hash.iter().map(|b| format!("{b:02x}")).collect()
}

/// Sinatra `etag_matches?`.
fn etag_matches(list: &str, value: &str, new_resource: bool) -> bool {
    if list == "*" {
        return !new_resource;
    }
    list.split(',').map(str::trim).any(|e| e == value)
}

/// Adds `ETag`, `Vary` and `Cache-Control` to 200/201 JSON responses that do
/// not set their own, then answers `If-None-Match` with 304 (412 on unsafe
/// methods) and a failed `If-Match` with 412.
pub async fn etag(req: Request, next: Next) -> Response {
    let method = req.method().clone();
    let req_headers = req.headers().clone();
    let authenticated = req
        .extensions()
        .get::<Actor>()
        .is_some_and(|a| a.authenticated);

    let res = next.run(req).await;
    let status = res.status();
    let h = res.headers();
    let is_json = h
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|c| c.contains("json"));
    let no_cache = h
        .get(header::CACHE_CONTROL)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|c| c.contains("no-cache"));
    if !(status == StatusCode::OK || status == StatusCode::CREATED)
        || !is_json
        || no_cache
        || h.contains_key(header::ETAG)
        || h.contains_key(header::LAST_MODIFIED)
    {
        return res;
    }

    let (mut parts, body) = res.into_parts();
    let Ok(bytes) = to_bytes(body, usize::MAX).await else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let mut vary: Vec<&str> = VARY.to_vec();
    if authenticated {
        vary.extend_from_slice(AUTHENTICATED_VARY);
    }
    let tag = format!("\"{}\"", etag_for(&req_headers, &vary, &bytes));
    let cache_control = format!(
        "{}, max-age={DEFAULT_MAX_AGE}, s-maxage={DEFAULT_MAX_AGE}",
        if authenticated { "private" } else { "public" }
    );
    let hs = &mut parts.headers;
    for (k, v) in [
        (header::CACHE_CONTROL, cache_control),
        (header::VARY, vary.join(", ")),
        (header::ETAG, tag.clone()),
    ] {
        if let Ok(v) = HeaderValue::from_str(&v) {
            hs.insert(k, v);
        }
    }

    let new_resource = method == Method::POST;
    let safe = is_safe(&method);
    if let Some(inm) = header_joined(&req_headers, "if-none-match") {
        let inm = inm.strip_prefix("W/").unwrap_or(&inm);
        if etag_matches(inm, &tag, new_resource) {
            parts.status = if safe {
                StatusCode::NOT_MODIFIED
            } else {
                StatusCode::PRECONDITION_FAILED
            };
            parts.headers.remove(header::CONTENT_LENGTH);
            return Response::from_parts(parts, Body::empty());
        }
    }
    if let Some(im) = header_joined(&req_headers, "if-match") {
        if !etag_matches(&im, &tag, new_resource) {
            parts.status = StatusCode::PRECONDITION_FAILED;
            parts.headers.remove(header::CONTENT_LENGTH);
            return Response::from_parts(parts, Body::empty());
        }
    }
    Response::from_parts(parts, Body::from(bytes))
}
