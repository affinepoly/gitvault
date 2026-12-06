//! Baseline security headers on every response, as legacy's
//! `secure_headers` sends them on API responses: the default configuration
//! (`config/initializers/security_headers.rb:4-80`) with the `:api`
//! override (`:198-203`) that `app/api/app.rb:218` selects for every API
//! request.
//!
//! | Header | Value |
//! |---|---|
//! | `Strict-Transport-Security` | `max-age=31536000; includeSubdomains; preload`, only when the API base is `https` (the gem sends it on SSL requests only) |
//! | `X-Content-Type-Options` | `nosniff` |
//! | `X-Frame-Options` | `deny` |
//! | `X-XSS-Protection` | `0` |
//! | `Referrer-Policy` | `origin-when-cross-origin, strict-origin-when-cross-origin` |
//! | `Content-Security-Policy` | `default-src 'none'` (the `:api` override) |
//!
//! A header a handler already set is kept (downloads may carry their own).
//! Enterprise drops `; preload` from HSTS (`security_headers.rb:39`);
//! deployment modes are not modelled here, so it is always sent.

use axum::extract::State;
use axum::http::header::{
    CONTENT_SECURITY_POLICY, REFERRER_POLICY, STRICT_TRANSPORT_SECURITY, X_CONTENT_TYPE_OPTIONS, X_FRAME_OPTIONS,
    X_XSS_PROTECTION,
};
use axum::http::{HeaderName, HeaderValue};
use axum::response::Response;

/// `365.days` in seconds.
pub const HSTS: &str = "max-age=31536000; includeSubdomains; preload";
pub const REFERRER: &str = "origin-when-cross-origin, strict-origin-when-cross-origin";
pub const CSP: &str = "default-src 'none'";

/// Whether to send HSTS: the API is served over TLS.
#[derive(Clone, Copy)]
pub struct Tls(pub bool);

impl Tls {
    pub fn for_api_base(api_base: &str) -> Self {
        Tls(api_base.starts_with("https://"))
    }
}

/// `axum::middleware::map_response_with_state` body.
pub async fn add(State(tls): State<Tls>, mut res: Response) -> Response {
    let h = res.headers_mut();
    let mut set = |name: HeaderName, value: &'static str| {
        h.entry(name).or_insert(HeaderValue::from_static(value));
    };
    if tls.0 {
        set(STRICT_TRANSPORT_SECURITY, HSTS);
    }
    set(X_CONTENT_TYPE_OPTIONS, "nosniff");
    set(X_FRAME_OPTIONS, "deny");
    set(X_XSS_PROTECTION, "0");
    set(REFERRER_POLICY, REFERRER);
    set(CONTENT_SECURITY_POLICY, CSP);
    res
}
