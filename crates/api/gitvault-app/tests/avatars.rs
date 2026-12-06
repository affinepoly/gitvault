//! Avatars through the assembled application: the path form, the host
//! form, and the URLs the API renders for `avatar_url`.

mod common;

use std::sync::Arc;

use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode};
use http_body_util::BodyExt;
use tower::ServiceExt;

use common::*;
use gitvault_api::app::{AppConfig, AppState};
use gitvault_app::{AnyHooks, Full};
use gitvault_git::{FlatLocator, GitCli};
use gitvault_repos::model::Account;

struct Got {
    status: StatusCode,
    headers: HeaderMap,
    body: Vec<u8>,
}

async fn fetch(app: &axum::Router, uri: &str, extra: &[(&str, &str)]) -> Got {
    let mut req = Request::builder().uri(uri).header("x-client-ip", "10.0.0.9");
    for (k, v) in extra {
        req = req.header(*k, *v);
    }
    let res = app.clone().oneshot(req.body(Body::empty()).unwrap()).await.unwrap();
    let status = res.status();
    let headers = res.headers().clone();
    let body = res.into_body().collect().await.unwrap().to_bytes().to_vec();
    Got { status, headers, body }
}

fn header<'a>(g: &'a Got, name: &str) -> &'a str {
    g.headers.get(name).map_or("", |v| v.to_str().unwrap())
}

/// The PNG's width and height (IHDR).
fn dimensions(png: &[u8]) -> (u32, u32) {
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n", "not a PNG");
    (u32::from_be_bytes(png[16..20].try_into().unwrap()), u32::from_be_bytes(png[20..24].try_into().unwrap()))
}

#[tokio::test]
async fn path_form_serves_identicons_anonymously() {
    let w = world_with(|full| full.core.accounts.insert(Account::org(2, "acme")));
    let g = fetch(&w.app, "/avatars/u/1?v=4", &[]).await;
    assert_eq!(g.status, StatusCode::OK);
    assert_eq!(header(&g, "content-type"), "image/png");
    assert_eq!(header(&g, "x-content-type-options"), "nosniff");
    assert_eq!(header(&g, "content-security-policy"), "default-src 'none'");
    assert_eq!(header(&g, "cache-control"), "public, max-age=3600");
    assert_eq!(header(&g, "cross-origin-resource-policy"), "cross-origin");
    assert_eq!(header(&g, "content-disposition"), "inline; filename=\"identicon.png\"");
    // Seed: md5("1"); legacy's 420-pixel canvas by default.
    assert_eq!(header(&g, "etag"), "\"c4ca4238a0b923820dcc509a6f75849b-420\"");
    assert_eq!(dimensions(&g.body), (420, 420));
    // Outside the API stack: no rate-limit or API version headers.
    assert!(g.headers.get("x-ratelimit-limit").is_none(), "{:?}", g.headers);

    // Credentials are ignored, even bad ones; any Accept is fine.
    let bad = fetch(&w.app, "/avatars/u/1?v=4", &[("authorization", "token nope"), ("accept", "image/avif,image/*")]).await;
    assert_eq!(bad.status, StatusCode::OK);
    assert_eq!(bad.body, g.body);

    // By login, case-insensitive, for users and organizations.
    let by_login = fetch(&w.app, "/avatars/OCTO", &[]).await;
    assert_eq!((by_login.status, &by_login.body), (StatusCode::OK, &g.body));
    let org = fetch(&w.app, "/avatars/u/2", &[]).await;
    assert_eq!(org.status, StatusCode::OK);
    assert_ne!(org.body, g.body);
    assert_eq!(fetch(&w.app, "/avatars/acme", &[]).await.body, org.body);

    // HEAD.
    let req = Request::head("/avatars/u/1").body(Body::empty()).unwrap();
    let res = w.app.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(res.headers()["content-type"], "image/png");
}

#[tokio::test]
async fn sizes_validation_and_revalidation() {
    let w = world();
    let small = fetch(&w.app, "/avatars/u/1?s=40", &[]).await;
    assert_eq!(dimensions(&small.body), (40, 40));
    assert_eq!(header(&small, "etag"), "\"c4ca4238a0b923820dcc509a6f75849b-40\"");
    assert_eq!(dimensions(&fetch(&w.app, "/avatars/octo?size=64", &[]).await.body), (64, 64));
    assert_eq!(dimensions(&fetch(&w.app, "/avatars/u/1?s=100000", &[]).await.body), (460, 460));
    assert_eq!(dimensions(&fetch(&w.app, "/avatars/u/1?s=abc", &[]).await.body), (420, 420));

    let etag = header(&small, "etag").to_owned();
    let again = fetch(&w.app, "/avatars/u/1?s=40", &[("if-none-match", &etag)]).await;
    assert_eq!(again.status, StatusCode::NOT_MODIFIED);
    assert!(again.body.is_empty());
    assert_eq!(header(&again, "etag"), etag);
    let other = fetch(&w.app, "/avatars/u/1?s=41", &[("if-none-match", &etag)]).await;
    assert_eq!(other.status, StatusCode::OK);

    for uri in ["/avatars/u/999", "/avatars/u/abc", "/avatars/u/-1", "/avatars/ghost"] {
        let g = fetch(&w.app, uri, &[]).await;
        assert_eq!(g.status, StatusCode::NOT_FOUND, "{uri}");
        assert_eq!(header(&g, "content-type"), "text/plain; charset=utf-8", "{uri}");
        assert_eq!(header(&g, "x-content-type-options"), "nosniff", "{uri}");
    }
}

/// `https://avatars.gitvault.test/u/1?v=4` (what the API renders with the
/// test configuration) is served to requests for that host.
#[tokio::test]
async fn host_form_serves_the_rendered_avatar_url() {
    let w = world();
    let r = w.send("GET", "/users/octo", None).await;
    assert_eq!(r.body["avatar_url"], "https://avatars.gitvault.test/u/1?v=4");
    let on_host = fetch(&w.app, "/u/1?v=4", &[("host", "avatars.gitvault.test")]).await;
    assert_eq!(on_host.status, StatusCode::OK);
    assert_eq!(on_host.body, fetch(&w.app, "/avatars/u/1", &[]).await.body);
    assert_eq!(fetch(&w.app, "/octo", &[("host", "AVATARS.gitvault.test")]).await.status, StatusCode::OK);
    // Only avatars on that host; and the API host has no `/u/{id}`.
    assert_eq!(fetch(&w.app, "/repos/octo/hello", &[("host", "avatars.gitvault.test")]).await.status, StatusCode::NOT_FOUND);
    assert_eq!(fetch(&w.app, "/u/1", &[("host", "api.gitvault.test")]).await.status, StatusCode::NOT_FOUND);
    // The API itself is unchanged on its host.
    let api = fetch(&w.app, "/repos/octo/hello", &[("host", "api.gitvault.test")]).await;
    assert_eq!(api.status, StatusCode::OK, "{}", String::from_utf8_lossy(&api.body));
}

/// On an IP base (`gitvault-server` derives `{web}/avatars`), the rendered
/// URL's path is the served path form.
#[tokio::test]
async fn ip_base_renders_the_served_path_form() {
    let tmp = tempfile::tempdir().unwrap();
    let core = AppState::new(
        GitCli::new(FlatLocator::new(tmp.path())),
        AnyHooks::default(),
        AppConfig {
            api_base: "http://127.0.0.1:8137".into(),
            docs_base: DOCS.into(),
            web_base: "http://127.0.0.1:8137".into(),
            avatars_base: "http://127.0.0.1:8137/avatars".into(),
        },
    );
    core.accounts.insert(Account::user(5, "eve"));
    let app = gitvault_app::app(Arc::new(Full::new(core)));
    let g = fetch(&app, "/users/eve", &[]).await;
    let user: serde_json::Value = serde_json::from_slice(&g.body).unwrap();
    let url = user["avatar_url"].as_str().unwrap();
    assert_eq!(url, "http://127.0.0.1:8137/avatars/u/5?v=4");
    let path = url.strip_prefix("http://127.0.0.1:8137").unwrap();
    let avatar = fetch(&app, path, &[("host", "127.0.0.1:8137")]).await;
    assert_eq!(avatar.status, StatusCode::OK);
    assert_eq!(header(&avatar, "content-type"), "image/png");
}
