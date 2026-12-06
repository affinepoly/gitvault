//! The platform layers against a dummy router. Expected values come from the
//! legacy sources cited in `src/platform/*`.

use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::response::Response;
use axum::routing::get;
use axum::{Json, Router};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt;

use gitvault_api::platform::clock::ManualClock;
use gitvault_api::platform::{
    self, Actor, ApiVersions, InMemoryRateLimiter, LinkCollection, Paginator, Platform,
};
use gitvault_api::ApiConfig;

const DOCS: &str = "https://docs.gitvault.test";
// 2026-12-06T00:00:00Z
const NOW: u64 = 1_796_515_200;

fn platform(clock: Arc<ManualClock>, unauth_limit: u64) -> Arc<Platform> {
    let cfg = ApiConfig {
        api_base: "https://api.gitvault.test".into(),
        docs_base: DOCS.into(),
    };
    let mut p = Platform::new(
        cfg,
        ApiVersions::default(),
        Arc::new(InMemoryRateLimiter::new()),
    );
    p.clock = clock;
    p.rate_limits.family.unauthenticated_limit = unauth_limit;
    Arc::new(p)
}

fn app(p: Arc<Platform>) -> Router {
    let inner = Router::new().route(
        "/thing",
        get(|| async { Json(json!({"a": 1})) }).post(|| async { "ok" }),
    );
    platform::apply(inner, p)
}

async fn send(app: &Router, req: Request<Body>) -> (Response, Value) {
    let res = app.clone().oneshot(req).await.unwrap();
    let (parts, body) = res.into_parts();
    let bytes = body.collect().await.unwrap().to_bytes();
    let v = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (Response::from_parts(parts, Body::empty()), v)
}

fn get_req(path: &str) -> axum::http::request::Builder {
    Request::get(path).header("x-client-ip", "10.0.0.1")
}

fn h<'a>(res: &'a Response, k: &str) -> &'a str {
    res.headers()
        .get(k)
        .map(|v| v.to_str().unwrap())
        .unwrap_or("")
}

#[tokio::test]
async fn standard_headers_on_success() {
    let app = app(platform(Arc::new(ManualClock::new(NOW)), 60));
    let (res, body) = send(
        &app,
        get_req("/thing")
            .header("x-gitvault-request-id", "AB12:CD")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(body, json!({"a": 1}));
    assert_eq!(h(&res, "x-gitvault-media-type"), "gitvault.v3; format=json");
    assert_eq!(h(&res, "x-gitvault-request-id"), "AB12:CD");
    assert_eq!(h(&res, "x-gitvault-api-version-selected"), "2022-11-28");
    assert_eq!(h(&res, "x-ratelimit-limit"), "60");
    assert_eq!(h(&res, "x-ratelimit-remaining"), "59");
    assert_eq!(h(&res, "x-ratelimit-used"), "1");
    assert_eq!(h(&res, "x-ratelimit-resource"), "core");
    assert_eq!(h(&res, "x-ratelimit-reset"), (NOW + 3600).to_string());
    assert_eq!(h(&res, "access-control-allow-origin"), "*");
    assert_eq!(h(&res, "vary"), "Accept");
    assert_eq!(h(&res, "cache-control"), "public, max-age=60, s-maxage=60");
    assert_eq!(h(&res, "etag").len(), 66);
}

#[tokio::test]
async fn generates_request_id() {
    let app = app(platform(Arc::new(ManualClock::new(NOW)), 60));
    let (res, _) = send(&app, get_req("/thing").body(Body::empty()).unwrap()).await;
    assert!(!h(&res, "x-gitvault-request-id").is_empty());
}

#[tokio::test]
async fn rate_limit_exceeded_is_403_with_legacy_message() {
    let clock = Arc::new(ManualClock::new(NOW));
    let app = app(platform(clock.clone(), 2));
    for _ in 0..2 {
        let (res, _) = send(&app, get_req("/thing").body(Body::empty()).unwrap()).await;
        assert_eq!(res.status(), StatusCode::OK);
    }
    let (res, body) = send(
        &app,
        get_req("/thing")
            .header("x-gitvault-request-id", "RID")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
    assert_eq!(
        body,
        json!({
            "message": "API rate limit exceeded for 10.0.0.1. (But here's the good news: Authenticated requests get a higher rate limit. Check out the documentation for more details.) If you reach out to GitVault Support for help, please include the request ID RID and timestamp 2026-12-06 00:00:00 UTC. For more on scraping GitVault and how it may affect your rights, please review our Terms of Service (https://docs.gitvault.com/en/site-policy/gitvault-terms/gitvault-terms-of-service)",
            "documentation_url": format!("{DOCS}/rest/overview/rate-limits-for-the-rest-api"),
            "status": "403",
        })
    );
    assert_eq!(h(&res, "x-ratelimit-remaining"), "0");
    assert_eq!(h(&res, "x-ratelimit-used"), "2");

    // Another IP has its own budget; the window resets after an hour.
    let (res, _) = send(
        &app,
        Request::get("/thing")
            .header("x-client-ip", "10.0.0.2")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    clock.advance(3600);
    let (res, _) = send(&app, get_req("/thing").body(Body::empty()).unwrap()).await;
    assert_eq!(res.status(), StatusCode::OK);
}

#[tokio::test]
async fn authenticated_actor_gets_core_limit_and_private_caching() {
    // A future auth layer runs outside the platform and inserts `Actor`.
    let app = app(platform(Arc::new(ManualClock::new(NOW)), 60)).layer(axum::middleware::from_fn(
        |mut req: axum::extract::Request, next: axum::middleware::Next| async move {
            req.extensions_mut().insert(Actor {
                rate_limit_key: "user-7".into(),
                authenticated: true,
            });
            next.run(req).await
        },
    ));
    let (res, _) = send(&app, get_req("/thing").body(Body::empty()).unwrap()).await;
    assert_eq!(h(&res, "x-ratelimit-limit"), "5000");
    assert_eq!(
        h(&res, "vary"),
        "Accept, Authorization, Cookie, X-GitVault-OTP"
    );
    assert_eq!(h(&res, "cache-control"), "private, max-age=60, s-maxage=60");
    let msg = gitvault_api::platform::rate_limit::exceeded_message("user-7", true, None, NOW);
    assert!(msg.starts_with("API rate limit exceeded for user ID 7. For more"));
}

#[tokio::test]
async fn if_none_match_gives_304_without_charging() {
    let app = app(platform(Arc::new(ManualClock::new(NOW)), 60));
    let (res, _) = send(&app, get_req("/thing").body(Body::empty()).unwrap()).await;
    let tag = h(&res, "etag").to_owned();
    let (res, body) = send(
        &app,
        get_req("/thing")
            .header("if-none-match", format!("W/{tag}"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(res.status(), StatusCode::NOT_MODIFIED);
    assert_eq!(body, Value::Null);
    assert_eq!(h(&res, "etag"), tag);
    assert_eq!(h(&res, "x-ratelimit-used"), "1");
}

#[tokio::test]
async fn unsafe_conditional_headers_are_rejected() {
    let app = app(platform(Arc::new(ManualClock::new(NOW)), 60));
    let (res, body) = send(
        &app,
        Request::post("/thing")
            .header("if-match", "\"x\"")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    assert_eq!(body["errors"][0], "Conditional request headers are not allowed in unsafe requests unless supported by the endpoint");
    assert_eq!(body["status"], "400");
}

#[tokio::test]
async fn unacceptable_accept_is_415() {
    let app = app(platform(Arc::new(ManualClock::new(NOW)), 60));
    let (res, body) = send(
        &app,
        get_req("/thing")
            .header("accept", "text/html, image/png")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(res.status(), StatusCode::UNSUPPORTED_MEDIA_TYPE);
    assert_eq!(
        body,
        json!({
            "message": "Unsupported 'Accept' header: 'text/html, image/png'. Must accept 'application/json'.",
            "documentation_url": format!("{DOCS}/v3/media"),
            "status": "415",
        })
    );
}

#[tokio::test]
async fn vendor_accept_is_reported() {
    let app = app(platform(Arc::new(ManualClock::new(NOW)), 60));
    let (res, _) = send(
        &app,
        get_req("/thing")
            .header("accept", "application/vnd.gitvault.raw+json")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(
        h(&res, "x-gitvault-media-type"),
        "gitvault.v3; param=raw; format=json"
    );
}

#[tokio::test]
async fn api_version_errors() {
    let app = app(platform(Arc::new(ManualClock::new(NOW)), 60));
    let (res, body) = send(
        &app,
        get_req("/thing")
            .header("x-gitvault-api-version", "1999-01-01")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        body,
        json!({
            "message": "Bad Request",
            "errors": "The version you specified in the \"X-GitVault-API-Version\" request header, \"1999-01-01\", is not a supported version. The following versions are currently supported: \"2026-03-10\" (most recent) and \"2022-11-28\".",
            "documentation_url": format!("{DOCS}/rest"),
            "status": "400",
        })
    );

    let (res, _) = send(
        &app,
        get_req("/thing")
            .header("x-gitvault-api-version", "2026-03-10")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(h(&res, "x-gitvault-api-version-selected"), "2026-03-10");

    // After retirement: 410.
    let late = app_at(1_801_440_000); // 2027-02-01
    let (res, body) = send(
        &late,
        get_req("/thing")
            .header("x-gitvault-api-version", "2022-11-28")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(res.status(), StatusCode::GONE);
    assert_eq!(body["message"], "The version you specified in the \"X-GitVault-API-Version\" request header, \"2022-11-28\", is no longer supported. Please upgrade to a supported REST API version; the latest supported version is \"2026-03-10\". See the API Versions documentation for migration guidance.");
    assert_eq!(
        body["documentation_url"],
        format!("{DOCS}/rest/overview/api-versions")
    );
}

fn app_at(now: u64) -> Router {
    app(platform(Arc::new(ManualClock::new(now)), 60))
}

#[tokio::test]
async fn cors_preflight() {
    let app = app(platform(Arc::new(ManualClock::new(NOW)), 60));
    let (res, _) = send(
        &app,
        Request::options("/thing").body(Body::empty()).unwrap(),
    )
    .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    assert_eq!(h(&res, "access-control-max-age"), "86400");
    assert_eq!(
        h(&res, "access-control-allow-methods"),
        "GET, HEAD, POST, PATCH, PUT, DELETE"
    );
}

#[test]
fn link_helper() {
    let mut p = Paginator::new(Some("1"), Some("2"));
    p.collection_size = Some(5);
    let mut l = LinkCollection::new(
        "https://api.gitvault.test/repositories/1/git/refs",
        Some("per_page=2"),
    );
    p.add_links(&mut l, false);
    assert_eq!(
        l.to_header().unwrap(),
        "<https://api.gitvault.test/repositories/1/git/refs?per_page=2&page=2>; rel=\"next\", \
         <https://api.gitvault.test/repositories/1/git/refs?per_page=2&page=3>; rel=\"last\""
    );
}
