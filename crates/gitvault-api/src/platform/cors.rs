//! `app/api/middleware/cors.rb`: every response allows any origin and exposes
//! the platform headers; `OPTIONS` is a 204 preflight.

use axum::extract::Request;
use axum::http::{HeaderValue, Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

/// `CORS["Access-Control-Expose-Headers"]`.
pub const EXPOSE_HEADERS: &str = "ETag, Link, Location, Retry-After, X-GitVault-OTP, X-RateLimit-Limit, X-RateLimit-Remaining, X-RateLimit-Used, X-RateLimit-Resource, X-RateLimit-Reset, X-OAuth-Scopes, X-Accepted-OAuth-Scopes, X-Poll-Interval, X-GitVault-Media-Type, X-GitVault-SSO, X-GitVault-Request-Id, Deprecation, Sunset, Warning";

/// `PREFLIGHT_CORS["Access-Control-Allow-Headers"]`.
pub const ALLOW_HEADERS: &str = "Authorization, Content-Type, Copilot-Integration-Id, If-Match, If-Modified-Since, If-None-Match, If-Unmodified-Since, Accept-Encoding, X-GitVault-OTP, X-Requested-With, User-Agent, GraphQL-Features, X-Gitvault-Next-Global-ID, X-GitVault-Api-Version, X-Spec-Version, X-Fetch-Nonce, X-GitVault-UI-Service, DD-CLIENT-TOKEN";

pub async fn cors(req: Request, next: Next) -> Response {
    if req.method() == Method::OPTIONS {
        let mut res = StatusCode::NO_CONTENT.into_response();
        let h = res.headers_mut();
        h.insert(
            "access-control-expose-headers",
            HeaderValue::from_static(EXPOSE_HEADERS),
        );
        h.insert("access-control-max-age", HeaderValue::from_static("86400"));
        h.insert(
            "access-control-allow-headers",
            HeaderValue::from_static(ALLOW_HEADERS),
        );
        h.insert(
            "access-control-allow-methods",
            HeaderValue::from_static("GET, HEAD, POST, PATCH, PUT, DELETE"),
        );
        h.insert("access-control-allow-origin", HeaderValue::from_static("*"));
        return res;
    }
    let mut res = next.run(req).await;
    let h = res.headers_mut();
    // `headers[key] ||= value`: an endpoint's own value wins.
    for (k, v) in [
        ("access-control-expose-headers", EXPOSE_HEADERS),
        ("access-control-allow-origin", "*"),
    ] {
        if !h.contains_key(k) {
            h.insert(k, HeaderValue::from_static(v));
        }
    }
    res
}
