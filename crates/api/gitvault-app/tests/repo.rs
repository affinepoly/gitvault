//! The repository group (`mount::repo`): one request per mounted crate
//! through the public `/repos/{owner}/{repo}/...` URLs, and the cross-crate
//! wiring (release assets, protection on contents writes).

mod common;

use axum::http::StatusCode;
use serde_json::json;

use common::*;

#[tokio::test]
async fn checks_statuses_and_commit_suffixes() {
    let w = world();
    let r = w
        .send(
            "POST",
            &format!("/repos/octo/hello/statuses/{}", w.main_sha),
            Some(json!({"state": "success", "context": "ci"})),
        )
        .await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
    let r = w.send("GET", "/repos/octo/hello/commits/main/status", None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(r.body["state"], "success");
    // The commit splat hands these suffixes to the checks crate.
    let r = w.send("GET", "/repos/octo/hello/commits/main/check-runs", None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(r.body["total_count"], 0);
    let r = w.send("GET", "/repos/octo/hello/commits/main/check-suites", None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    // Check runs are app-only.
    let r = w
        .send("POST", "/repos/octo/hello/check-runs", Some(json!({"name": "x", "head_sha": w.main_sha})))
        .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "{}", r.raw);
}

#[tokio::test]
async fn archives_redirect_and_readme() {
    let w = world();
    let r = w.send("GET", "/repos/octo/hello/tarball/main", None).await;
    assert_eq!(r.status, StatusCode::FOUND, "{}", r.raw);
    let r = w.send("GET", "/repos/octo/hello/readme", None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(r.body["name"], "README");
    let r = w.send("GET", "/repos/octo/hello/license", None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND, "{}", r.raw);
}
