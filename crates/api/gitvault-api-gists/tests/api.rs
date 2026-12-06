use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt;

use gitvault_api_gists::memory::MemGistsBackend;
use gitvault_api_gists::routes;
use gitvault_core::auth::{Action, CredentialGrant, CredentialKind, Principal, RepoFacts};

fn backend() -> Arc<MemGistsBackend> {
    let b = MemGistsBackend::new(1_700_000_000);
    b.service.users.add(1, "octo");
    b.service.users.add(2, "hubot");
    b.tokens.insert("t1", 1);
    b.tokens.insert("t2", 2);
    Arc::new(b)
}

async fn call(b: &Arc<MemGistsBackend>, method: &str, uri: &str, token: Option<&str>, body: Option<Value>) -> (StatusCode, Value, axum::http::HeaderMap) {
    let mut req = Request::builder().method(method).uri(uri);
    if let Some(t) = token {
        req = req.header("authorization", format!("token {t}"));
    }
    let body = body.map_or(Body::empty(), |v| Body::from(v.to_string()));
    let res = routes::<MemGistsBackend>().with_state(b.clone()).oneshot(req.body(body).unwrap()).await.unwrap();
    let status = res.status();
    let headers = res.headers().clone();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let v = if bytes.is_empty() { Value::Null } else { serde_json::from_slice(&bytes).unwrap() };
    (status, v, headers)
}

async fn create(b: &Arc<MemGistsBackend>, token: &str, public: bool) -> String {
    let (s, v, _) = call(
        b,
        "POST",
        "/gists",
        Some(token),
        Some(json!({"description": "d", "public": public, "files": {"hello.rb": {"content": "puts 1"}}})),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    v["id"].as_str().unwrap().to_string()
}

#[tokio::test]
async fn create_and_get_full_body() {
    let b = backend();
    let (s, v, _) = call(
        &b,
        "POST",
        "/gists",
        Some("t1"),
        Some(json!({"public": true, "files": {"b.txt": {"content": "x"}, "a.rb": {"content": "puts 1"}}})),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED);
    let keys: Vec<&str> = v.as_object().unwrap().keys().map(String::as_str).collect();
    // serde_json sorts keys here; check the set and the raw order separately
    assert!(keys.contains(&"history") && keys.contains(&"forks") && keys.contains(&"owner"));
    let id = v["id"].as_str().unwrap();
    assert_eq!(v["files"]["a.rb"]["content"], "puts 1");
    assert_eq!(v["files"]["a.rb"]["language"], "Ruby");
    assert_eq!(v["files"]["a.rb"]["truncated"], false);
    assert_eq!(v["files"]["a.rb"]["encoding"], "utf-8");
    assert_eq!(v["owner"]["login"], "octo");
    assert_eq!(v["user"], Value::Null);
    assert_eq!(v["history"].as_array().unwrap().len(), 1);
    assert_eq!(v["git_pull_url"], format!("https://gist.gitvault.test/{id}.git"));
    assert_eq!(v["truncated"], false);

    // key order of the raw body
    let req = Request::get(format!("/gists/{id}")).body(Body::empty()).unwrap();
    let res = routes::<MemGistsBackend>().with_state(b.clone()).oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let raw = String::from_utf8(res.into_body().collect().await.unwrap().to_bytes().to_vec()).unwrap();
    let order = ["\"url\"", "\"forks_url\"", "\"commits_url\"", "\"id\"", "\"node_id\"", "\"git_pull_url\"", "\"html_url\"", "\"files\"", "\"public\"", "\"created_at\"", "\"description\"", "\"comments\"", "\"user\"", "\"comments_enabled\"", "\"comments_url\"", "\"owner\"", "\"forks\"", "\"history\"", "\"truncated\""];
    let mut last = 0;
    for k in order {
        let at = raw[last..].find(k).unwrap_or_else(|| panic!("{k} out of order in {raw}")) + last;
        last = at;
    }
    assert!(raw.find("\"a.rb\"").unwrap() < raw.find("\"b.txt\"").unwrap());
}

#[tokio::test]
async fn create_validation_errors() {
    let b = backend();
    let (s, v, _) = call(&b, "POST", "/gists", Some("t1"), Some(json!({"files": {}}))).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        v,
        json!({
            "message": "Validation Failed",
            "errors": [{"resource": "Gist", "code": "missing_field", "field": "files"}],
            "documentation_url": "https://docs.gitvault.test/v3/gists/#create-a-gist",
            "status": "422"
        })
    );
    let (s, v, _) = call(&b, "POST", "/gists", Some("t1"), Some(json!({"files": {"a/b": {"content": "x"}, ".git": {"content": "y"}}}))).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(v["errors"][0], json!({"resource": "Gist", "code": "invalid", "field": "files"}));
    assert_eq!(
        v["errors"][1],
        json!({"resource": "Gist", "code": "custom", "field": "Whoops,", "message": "Whoops, files can't contain malformed path components."})
    );
    let (s, _, _) = call(&b, "POST", "/gists", Some("t1"), None).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let req = Request::post("/gists").header("authorization", "token t1").body(Body::from("{nope")).unwrap();
    let res = routes::<MemGistsBackend>().with_state(b.clone()).oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn auth_errors() {
    let b = backend();
    let (s, v, _) = call(&b, "POST", "/gists", None, Some(json!({"files": {"a": {"content": "b"}}}))).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    assert_eq!(v["message"], "Requires authentication");
    let (s, v, _) = call(&b, "GET", "/gists", Some("bad"), None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    assert_eq!(v["message"], "Bad credentials");
    let (s, _, _) = call(&b, "GET", "/gists/starred", None, None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    let (s, v, _) = call(&b, "GET", "/gists/nope", None, None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    assert_eq!(v, json!({"message": "Not Found", "documentation_url": "https://docs.gitvault.test/rest", "status": "404"}));

    // installations are refused
    #[derive(Debug)]
    struct All;
    impl CredentialGrant for All {
        fn kind(&self) -> CredentialKind {
            CredentialKind::App
        }
        fn permits(&self, _: Action, _: &RepoFacts) -> bool {
            true
        }
    }
    b.tokens.insert_principal(
        "inst",
        Principal::Installation { installation_id: 1, bot_id: 9, grant: gitvault_core::auth::Grant::new(All) },
    );
    let (s, v, _) = call(&b, "GET", "/gists", Some("inst"), None).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    assert_eq!(v["message"], "Resource not accessible by integration");
}

#[tokio::test]
async fn update_delete_and_forbidden_edits() {
    let b = backend();
    let id = create(&b, "t1", true).await;
    let uri = format!("/gists/{id}");
    let (s, _, _) = call(&b, "PATCH", &uri, Some("t2"), Some(json!({"description": "x"}))).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, v, _) = call(
        &b,
        "PATCH",
        &uri,
        Some("t1"),
        Some(json!({"description": "new", "files": {"hello.rb": {"filename": "bye.rb"}, "extra.txt": {"content": "e"}}})),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["description"], "new");
    assert_eq!(v["files"]["bye.rb"]["content"], "puts 1");
    assert!(v["files"].get("hello.rb").is_none());
    assert_eq!(v["history"].as_array().unwrap().len(), 2);
    // POST is an update too (`verbs :patch, :post`)
    let (s, v, _) = call(&b, "POST", &uri, Some("t1"), Some(json!({"files": {"extra.txt": null}}))).await;
    assert_eq!(s, StatusCode::OK);
    assert!(v["files"].get("extra.txt").is_none());
    // deleting the last file
    let (s, v, _) = call(&b, "PATCH", &uri, Some("t1"), Some(json!({"files": {"bye.rb": null}}))).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(v["errors"][0]["field"], "files");

    let (s, _, _) = call(&b, "DELETE", &uri, Some("t2"), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, v, _) = call(&b, "DELETE", &uri, Some("t1"), None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    assert_eq!(v, Value::Null);
    let (s, _, _) = call(&b, "GET", &uri, Some("t1"), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn revisions_and_commits() {
    let b = backend();
    let id = create(&b, "t1", true).await;
    call(&b, "PATCH", &format!("/gists/{id}"), Some("t1"), Some(json!({"files": {"hello.rb": {"content": "puts 2"}}}))).await;
    let (s, v, h) = call(&b, "GET", &format!("/gists/{id}/commits?per_page=1"), None, None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v.as_array().unwrap().len(), 1);
    assert_eq!(v[0]["user"]["login"], "octo");
    assert_eq!(v[0]["change_status"], json!({"total": 2, "additions": 1, "deletions": 1}));
    assert!(h["link"].to_str().unwrap().contains("rel=\"next\""));
    let first = {
        let (_, v, h) = call(&b, "GET", &format!("/gists/{id}/commits?per_page=1&page=2"), None, None).await;
        assert!(h["link"].to_str().unwrap().contains("rel=\"prev\""));
        v[0]["version"].as_str().unwrap().to_string()
    };
    let (s, v, _) = call(&b, "GET", &format!("/gists/{id}/{first}"), None, None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["files"]["hello.rb"]["content"], "puts 1");
    assert_eq!(v["url"], format!("https://api.gitvault.test/gists/{id}/{first}"));
    let (s, v, _) = call(&b, "GET", &format!("/gists/{id}/deadbeef"), None, None).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(v["message"], "No commit found for SHA: deadbeef");
}

#[tokio::test]
async fn lists_and_pagination() {
    let b = backend();
    for _ in 0..3 {
        create(&b, "t1", true).await;
    }
    create(&b, "t1", false).await;
    let (s, v, h) = call(&b, "GET", "/gists?per_page=2", Some("t1"), None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v.as_array().unwrap().len(), 2);
    assert_eq!(v[0]["public"], false); // newest first
    assert!(v[0]["files"]["hello.rb"].get("content").is_none());
    assert_eq!(v[0]["truncated"], false);
    let link = h["link"].to_str().unwrap();
    assert!(link.contains("page=2>; rel=\"next\"") && link.contains("rel=\"last\""), "{link}");

    let (_, v, _) = call(&b, "GET", "/user/1/gists", Some("t2"), None).await;
    assert_eq!(v.as_array().unwrap().len(), 3);
    let (_, v, _) = call(&b, "GET", "/user/1/gists", Some("t1"), None).await;
    assert_eq!(v.as_array().unwrap().len(), 4);
    let (s, _, _) = call(&b, "GET", "/user/99/gists", None, None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    let (_, v, h) = call(&b, "GET", "/gists/public?per_page=1", None, None).await;
    assert_eq!(v.as_array().unwrap().len(), 1);
    assert!(!h["link"].to_str().unwrap().contains("rel=\"last\""));
    let (s, v, _) = call(&b, "GET", "/gists/public?per_page=100&page=31", None, None).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(v["documentation_url"], "https://docs.gitvault.test/v3/#pagination");

    let (_, v, _) = call(&b, "GET", "/gists?since=2030-01-01T00:00:00Z", Some("t1"), None).await;
    assert_eq!(v.as_array().unwrap().len(), 0);
    let (s, v, _) = call(&b, "GET", "/gists?since=yesterday", Some("t1"), None).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(v["message"], "Invalid since parameter: 'yesterday'. Must be an ISO 8601 timestamp.");
}

#[tokio::test]
async fn forks_and_stars() {
    let b = backend();
    let id = create(&b, "t1", true).await;
    let (s, v, _) = call(&b, "POST", &format!("/gists/{id}/forks"), Some("t1"), None).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(v["message"], "You cannot fork your own gist.");
    assert_eq!(v["errors"], json!([{"resource": "Gist", "field": "forks", "code": "unprocessable"}]));
    let (s, v, _) = call(&b, "POST", &format!("/gists/{id}/forks"), Some("t2"), None).await;
    assert_eq!(s, StatusCode::CREATED);
    assert_eq!(v["owner"]["login"], "hubot");
    assert_eq!(v["files"]["hello.rb"]["size"], 6);
    let fork_id = v["id"].as_str().unwrap().to_string();
    let (_, v, _) = call(&b, "GET", &format!("/gists/{id}/forks"), None, None).await;
    assert_eq!(v[0]["id"], fork_id);
    assert_eq!(v[0]["files"], json!({}));
    let (_, v, _) = call(&b, "GET", &format!("/gists/{fork_id}"), None, None).await;
    assert_eq!(v["fork_of"]["id"], id);
    let (_, v, _) = call(&b, "GET", &format!("/gists/{id}"), None, None).await;
    assert_eq!(v["forks"][0]["user"]["login"], "hubot");

    let star = format!("/gists/{id}/star");
    let (s, _, _) = call(&b, "GET", &star, None, None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    let (s, v, _) = call(&b, "GET", &star, Some("t2"), None).await;
    assert_eq!((s, v), (StatusCode::NOT_FOUND, Value::Null));
    let (s, _, _) = call(&b, "PUT", &star, Some("t2"), None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, _, _) = call(&b, "GET", &star, Some("t2"), None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (_, v, _) = call(&b, "GET", "/gists/starred", Some("t2"), None).await;
    assert_eq!(v[0]["id"], id);
    let (s, _, _) = call(&b, "DELETE", &star, Some("t2"), None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, _, _) = call(&b, "GET", &star, Some("t2"), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

#[derive(Debug)]
struct Token;
impl CredentialGrant for Token {
    fn kind(&self) -> CredentialKind {
        CredentialKind::FineGrainedToken
    }
    fn permits(&self, _: Action, _: &RepoFacts) -> bool {
        true
    }
}

#[tokio::test]
async fn credentials_narrow() {
    let b = backend();
    b.tokens.insert_principal("pat", Principal::with_grant(2, Arc::new(Token)));
    let id = create(&b, "t1", true).await;
    let (s, _, _) = call(&b, "PUT", &format!("/gists/{id}/star"), Some("pat"), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    b.service.creds.allow(2);
    let (s, _, _) = call(&b, "PUT", &format!("/gists/{id}/star"), Some("pat"), None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn comments_crud() {
    let b = backend();
    let id = create(&b, "t1", true).await;
    let base = format!("/gists/{id}/comments");
    let (s, v, _) = call(&b, "POST", &base, Some("t2"), Some(json!({"body": "hi"}))).await;
    assert_eq!(s, StatusCode::CREATED);
    assert_eq!(v["body"], "hi");
    assert_eq!(v["author_association"], "NONE");
    assert_eq!(v["user"]["login"], "hubot");
    let cid = v["id"].as_u64().unwrap();
    assert_eq!(v["url"], format!("https://api.gitvault.test/gists/{id}/comments/{cid}"));

    let (s, v, _) = call(&b, "POST", &base, Some("t2"), Some(json!({"body": ""}))).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(v["errors"], json!([{"resource": "GistComment", "code": "missing_field", "field": "body"}]));
    let (s, _, _) = call(&b, "POST", &base, None, Some(json!({"body": "x"}))).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);

    for _ in 0..2 {
        call(&b, "POST", &base, Some("t1"), Some(json!({"body": "more"}))).await;
    }
    let (_, v, h) = call(&b, "GET", &format!("{base}?per_page=2"), None, None).await;
    assert_eq!(v.as_array().unwrap().len(), 2);
    assert_eq!(v[0]["id"], cid);
    assert_eq!(v[1]["author_association"], "OWNER");
    assert!(h["link"].to_str().unwrap().contains("rel=\"next\""));
    let (_, v, _) = call(&b, "GET", &format!("/gists/{id}"), None, None).await;
    assert_eq!(v["comments"], 3);

    let one = format!("{base}/{cid}");
    let (s, v, _) = call(&b, "GET", &one, None, None).await;
    assert_eq!((s, v["body"].clone()), (StatusCode::OK, json!("hi")));
    let (s, _, _) = call(&b, "PATCH", &one, Some("t1"), Some(json!({"body": "x"}))).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, v, _) = call(&b, "PATCH", &one, Some("t2"), Some(json!({"body": "edited"}))).await;
    assert_eq!((s, v["body"].clone()), (StatusCode::OK, json!("edited")));
    let (s, _, _) = call(&b, "DELETE", &one, Some("t1"), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _, _) = call(&b, "DELETE", &one, Some("t2"), None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, _, _) = call(&b, "GET", &one, None, None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _, _) = call(&b, "GET", &format!("{base}/abc"), None, None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    b.service.users.block(1, 2);
    let (s, v, _) = call(&b, "POST", &base, Some("t2"), Some(json!({"body": "hi"}))).await;
    assert_eq!((s, v["message"].clone()), (StatusCode::FORBIDDEN, json!("Blocked")));
}

#[tokio::test]
async fn disabled_gists_are_forbidden() {
    let mut b = MemGistsBackend::new(0);
    b.enabled = false;
    let b = Arc::new(b);
    let (s, _, _) = call(&b, "GET", "/gists/public", None, None).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
}
