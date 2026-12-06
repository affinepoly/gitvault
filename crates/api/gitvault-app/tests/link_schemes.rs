//! User-supplied URLs that are rendered as links (the web UI fuzzer:
//! `PATCH /repos/{o}/{r}` stored `homepage: "javascript:..."` with 200).
//! Script schemes are refused with legacy's 422 validation shape; every
//! other value is stored as legacy stores it.

mod common;

use axum::http::StatusCode;
use serde_json::json;

use common::*;

#[tokio::test]
async fn repository_homepage_refuses_script_schemes() {
    let w = world();
    for bad in ["javascript:alert(document.cookie)", " JaVaScRiPt:alert(1)", "java\tscript:alert(1)", "vbscript:x", "data:text/html,<b>x</b>"] {
        let r = w.send("PATCH", "/repos/octo/hello", Some(json!({"homepage": bad}))).await;
        assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{bad:?}: {}", r.raw);
        assert_eq!(r.body["message"], "Validation Failed", "{}", r.raw);
        assert_eq!(r.body["errors"][0]["field"], "homepage", "{}", r.raw);
        assert_eq!(r.body["errors"][0]["resource"], "Repository", "{}", r.raw);
        let r = w.send("POST", "/user/repos", Some(json!({"name": "x", "homepage": bad}))).await;
        assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{bad:?}: {}", r.raw);
    }
    let r = w.send("GET", "/repos/octo/hello", None).await;
    assert!(r.body["homepage"].is_null(), "nothing was stored: {}", r.raw);
    let r = w.send("GET", "/repos/octo/x", None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND, "{}", r.raw);

    // Values legacy stores are still accepted.
    for good in ["https://example.com", "example.com", "http://localhost:3000/a:b", ""] {
        let r = w.send("PATCH", "/repos/octo/hello", Some(json!({"homepage": good}))).await;
        assert_eq!(r.status, StatusCode::OK, "{good:?}: {}", r.raw);
    }
    let r = w.send("PATCH", "/repos/octo/hello", Some(json!({"homepage": "https://example.com"}))).await;
    assert_eq!(r.body["homepage"], "https://example.com");
}
