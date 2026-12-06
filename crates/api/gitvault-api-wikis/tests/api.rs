use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt;

use gitvault_api_wikis::hmac::request_hmac;
use gitvault_api_wikis::memory::MemWikis;
use gitvault_api_wikis::routes;
use gitvault_core::ids::RepoId;
use gitvault_wikis::ports::WikiStore;

const NOW: i64 = 1_700_000_000;

async fn setup() -> Router {
    let b = Arc::new(MemWikis::new(&["secret"]));
    b.store.add_repo(1, true);
    b.store.add_repo(2, false);
    b.store.add_repo(3, true);
    b.store.create(RepoId::new(1).unwrap()).await.unwrap();
    b.store.create(RepoId::new(2).unwrap()).await.unwrap();
    routes::<MemWikis>().with_state(b)
}

async fn post(app: &Router, hmac: Option<String>, body: &str) -> (StatusCode, String) {
    let mut req = Request::builder().method("POST").uri("/internal/wikis/audits");
    if let Some(h) = hmac {
        req = req.header("Request-HMAC", h);
    }
    let res = app.clone().oneshot(req.body(Body::from(body.to_owned())).unwrap()).await.unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (status, String::from_utf8(bytes.to_vec()).unwrap())
}

fn good() -> Option<String> {
    Some(request_hmac(NOW, "secret"))
}

fn msg(body: &str) -> Value {
    serde_json::from_str::<Value>(body).unwrap()["message"].clone()
}

#[tokio::test]
async fn audits_wikis() {
    let app = setup().await;
    let (s, body) = post(&app, good(), r#"{"repository_ids":[9,3,2,1,9]}"#).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        body,
        r#"{"results":[{"repository_id":1,"result":"active"},{"repository_id":2,"result":"inactive"},{"repository_id":3,"result":"not_found"},{"repository_id":9,"result":"not_found"}]}"#
    );
}

#[tokio::test]
async fn requires_request_hmac() {
    let app = setup().await;
    let (s, body) = post(&app, None, r#"{"repository_ids":[1]}"#).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    assert_eq!(body, r#"{"message":"Request-HMAC is not valid.","documentation_url":"https://docs.test/rest","status":"403"}"#);
    let (s, _) = post(&app, Some(request_hmac(NOW, "wrong")), r#"{"repository_ids":[1]}"#).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, _) = post(&app, Some(request_hmac(NOW - 3600, "secret")), r#"{"repository_ids":[1]}"#).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn validates_input() {
    let app = setup().await;
    let (s, body) = post(&app, good(), "{}").await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(msg(&body), "Invalid request.\n\n\"repository_ids\" wasn't supplied.");
    let (s, body) = post(&app, good(), r#"{"repository_ids":"1"}"#).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(msg(&body), "Invalid request.\n\nFor 'properties/repository_ids', \"1\" is not an array.");
    let (s, body) = post(&app, good(), r#"{"repository_ids":[1,"x"]}"#).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(msg(&body), "Invalid request.\n\nFor 'definitions/repository_ids/items', \"x\" is not an integer.");
    let (s, body) = post(&app, good(), "{").await;
    assert_eq!((s, msg(&body)), (StatusCode::BAD_REQUEST, json!("Problems parsing JSON")));

    let ids: Vec<u64> = (1..=5001).collect();
    let (s, body) = post(&app, good(), &json!({ "repository_ids": ids }).to_string()).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(msg(&body), "Too many ids, at most 5000 ids can be audited in one request.");
}
