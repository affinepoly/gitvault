//! Baseline security headers (legacy `secure_headers` with the `:api`
//! override) on every response: handler successes and errors, and responses
//! the middleware makes itself.

mod common;

use axum::http::StatusCode;
use serde_json::json;

use common::*;
use gitvault_app::headers::{Tls, CSP, HSTS, REFERRER};

fn assert_baseline(r: &Res) {
    let h = |k: &str| r.headers.get(k).map(|v| v.to_str().unwrap().to_owned());
    assert_eq!(h("strict-transport-security").as_deref(), Some(HSTS), "{:?}", r.headers);
    assert_eq!(h("x-content-type-options").as_deref(), Some("nosniff"));
    assert_eq!(h("x-frame-options").as_deref(), Some("deny"));
    assert_eq!(h("x-xss-protection").as_deref(), Some("0"));
    assert_eq!(h("referrer-policy").as_deref(), Some(REFERRER));
    assert_eq!(h("content-security-policy").as_deref(), Some(CSP));
}

#[tokio::test]
async fn every_response_carries_the_baseline_headers() {
    let w = world();
    // A handler's success.
    let r = w.send("GET", "/repos/octo/hello", None).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_baseline(&r);
    // A route-level 404.
    let r = w.send("GET", "/nope", None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    assert_baseline(&r);
    // The authentication middleware's 401.
    let r = w.send_as("GET", "/user/repos", Some("ghp_notavalidtoken000000000000000000000000"), None).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED, "{}", r.raw);
    assert_baseline(&r);
    // A validation error from a write.
    let r = w.send("POST", "/repos/octo/hello/git/refs", Some(json!({}))).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.raw);
    assert_baseline(&r);
}

/// HSTS only over TLS, as the gem sends it on SSL requests only.
#[test]
fn hsts_only_for_an_https_api() {
    assert!(Tls::for_api_base("https://api.gitvault.test").0);
    assert!(!Tls::for_api_base("http://localhost:8080").0);
}
