//! The repository group (`mount::repo`): one request per mounted crate
//! through the public `/repos/{owner}/{repo}/...` URLs, and the cross-crate
//! wiring (release assets, protection on contents writes).

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt;

use common::*;

/// A request with a raw body and extra headers, as octo.
async fn send_raw(w: &World, method: &str, uri: &str, headers: &[(&str, &str)], body: Vec<u8>) -> Res {
    let mut req = Request::builder()
        .method(method)
        .uri(uri)
        .header("x-client-ip", "10.0.0.1")
        .header("authorization", format!("token {}", w.token))
        .header("content-length", body.len().to_string());
    for (k, v) in headers {
        req = req.header(*k, *v);
    }
    let res = w.app.clone().oneshot(req.body(Body::from(body)).unwrap()).await.unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let raw = String::from_utf8_lossy(&bytes).into_owned();
    let body = serde_json::from_str(&raw).unwrap_or(Value::Null);
    Res { status, body, raw }
}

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

/// Uploaded assets show in the release JSON; deleting the release deletes
/// them (rows and blobs).
#[tokio::test]
async fn release_assets_follow_their_release() {
    let w = world();
    let r = w
        .send("POST", "/repos/octo/hello/releases", Some(json!({"tag_name": "v1", "target_commitish": "main"})))
        .await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
    let release = r.body["id"].as_u64().unwrap();
    assert_eq!(r.body["assets"], json!([]));

    let r = send_raw(
        &w,
        "POST",
        &format!("/repos/octo/hello/releases/{release}/assets?name=notes.txt"),
        &[("content-type", "text/plain")],
        b"release notes\n".to_vec(),
    )
    .await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
    let asset = r.body["id"].as_u64().unwrap();
    assert_eq!(r.body["state"], "uploaded");
    assert_eq!(w.full.repo.release_assets.blobs.len(), 1);

    let r = w.send("GET", &format!("/repos/octo/hello/releases/{release}"), None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    let assets = r.body["assets"].as_array().unwrap();
    assert_eq!(assets.len(), 1, "{}", r.raw);
    assert_eq!(assets[0]["id"], asset);
    assert_eq!(assets[0]["name"], "notes.txt");
    assert_eq!(assets[0]["size"], 14);
    let r = w.send("GET", &format!("/repos/octo/hello/releases/assets/{asset}"), None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);

    let r = w.send("DELETE", &format!("/repos/octo/hello/releases/{release}"), None).await;
    assert_eq!(r.status, StatusCode::NO_CONTENT, "{}", r.raw);
    let r = w.send("GET", &format!("/repos/octo/hello/releases/assets/{asset}"), None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND, "{}", r.raw);
    assert!(w.full.repo.release_assets.blobs.is_empty());
}
