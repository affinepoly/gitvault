//! Endpoint tests over the in-memory backend, with `oneshot`.

use std::sync::Arc;

use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use jsonwebtoken::EncodingKey;
use serde_json::{json, Value};
use tower::ServiceExt;

use gitvault_api::auth::AuthOutcome;
use gitvault_api_apps::memory::MemAppsBackend;
use gitvault_api_apps::{is_jwt_route, routes, AppDetails};
use gitvault_apps::authz::installation_principal;
use gitvault_apps::jwt::encode_app_jwt;
use gitvault_apps::ports::RepoInfo;
use gitvault_apps::token::installation_grant;
use gitvault_apps::{
    Account, AppState, Installation, InstallationId, Integration, IntegrationId, IntegrationVersion, Level,
    RepositorySelection, Visibility,
};
use gitvault_auth::{TokenInfo, TokenKind};
use gitvault_core::auth::{Action, CredentialGrant, CredentialKind, Grant, Principal, RepoFacts};
use gitvault_core::RepoId;

const PRIV: &str = include_str!("../../../domain/gitvault-apps/tests/fixtures/app_key.pem");
const PUB: &str = include_str!("../../../domain/gitvault-apps/tests/fixtures/app_key.pub.pem");
const OTHER_PRIV: &str = include_str!("../../../domain/gitvault-apps/tests/fixtures/other_key.pem");
const NOW: i64 = 1_700_000_000;
const ORG: u64 = 50;
const USER: u64 = 7;

fn rid(n: u64) -> RepoId {
    RepoId::new(n).unwrap()
}

fn app(id: u64, slug: &str, visibility: Visibility) -> Integration {
    Integration {
        id: IntegrationId(id),
        client_id: format!("Iv1.{id:016x}"),
        name: slug.to_uppercase(),
        slug: slug.into(),
        owner: Account::org(ORG),
        visibility,
        state: AppState::Active,
        gitvault_owned: false,
        connect_app: false,
        attribution_only: false,
        latest_version: 1,
    }
}

fn version(app: u64, number: u32) -> IntegrationVersion {
    IntegrationVersion {
        integration_id: IntegrationId(app),
        number,
        permissions: [("contents".to_string(), Level::Write), ("metadata".to_string(), Level::Read)].into(),
        events: vec!["push".into()],
    }
}

/// App 1 ("my-app", private) installed on org 50 (installation 10, all
/// repositories) and user 7 (installation 11, repository 3 only). App 2
/// ("other", public) installed on org 50 (installation 20).
fn backend() -> Arc<MemAppsBackend> {
    let b = MemAppsBackend::new(NOW);
    let details = AppDetails {
        description: Some("does things".into()),
        external_url: "https://my-app.example".into(),
        created_at: NOW - 1000,
        updated_at: NOW - 500,
    };
    b.put_app(app(1, "my-app", Visibility::Private), details.clone(), PUB, version(1, 1));
    b.put_app(app(2, "other", Visibility::Public), details, PUB, version(2, 1));
    b.put_account(Account::org(ORG), "acme");
    b.put_account(Account::user(USER), "octo");
    b.put_repo(RepoInfo { id: rid(1), owner: Account::org(ORG), name: "one".into(), public: false });
    b.put_repo(RepoInfo { id: rid(2), owner: Account::org(ORG), name: "two".into(), public: true });
    b.put_repo(RepoInfo { id: rid(3), owner: Account::user(USER), name: "mine".into(), public: false });
    let v = version(1, 1);
    b.put_installation(&Installation::new(InstallationId(10), Account::org(ORG), RepositorySelection::All, &v), NOW - 300);
    b.put_installation(
        &Installation::new(InstallationId(11), Account::user(USER), RepositorySelection::Selected([rid(3)].into()), &v),
        NOW - 200,
    );
    b.put_installation(&Installation::new(InstallationId(20), Account::org(ORG), RepositorySelection::All, &version(2, 1)), NOW - 100);
    Arc::new(b)
}

fn router(b: &Arc<MemAppsBackend>) -> Router {
    routes::<MemAppsBackend>().with_state(b.clone())
}

fn jwt(iss: &str, pem: &str) -> String {
    encode_app_jwt(iss, &EncodingKey::from_rsa_pem(pem.as_bytes()).unwrap(), NOW, 600).unwrap()
}

fn app1() -> String {
    format!("Bearer {}", jwt("1", PRIV))
}

async fn send(b: &Arc<MemAppsBackend>, req: Request<Body>) -> (StatusCode, axum::http::HeaderMap, Value) {
    let res = router(b).oneshot(req).await.unwrap();
    let status = res.status();
    let headers = res.headers().clone();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let v = if bytes.is_empty() { Value::Null } else { serde_json::from_slice(&bytes).unwrap() };
    (status, headers, v)
}

fn req(method: &str, uri: &str, auth: Option<&str>, body: &str) -> Request<Body> {
    let mut r = Request::builder().method(method).uri(uri);
    if let Some(a) = auth {
        r = r.header(header::AUTHORIZATION, a);
    }
    r.body(Body::from(body.to_owned())).unwrap()
}

fn as_principal(mut r: Request<Body>, principal: Principal, token: Option<TokenInfo>) -> Request<Body> {
    r.extensions_mut().insert(AuthOutcome { principal, token });
    r
}

#[derive(Debug)]
struct AnyGrant(CredentialKind);
impl CredentialGrant for AnyGrant {
    fn kind(&self) -> CredentialKind {
        self.0
    }
    fn permits(&self, _: Action, _: &RepoFacts) -> bool {
        true
    }
}

fn token_user(token_id: u64, kind: TokenKind, scopes: Option<Vec<&str>>) -> (Principal, Option<TokenInfo>) {
    let ck = if kind == TokenKind::UserToServer { CredentialKind::App } else { CredentialKind::PersonalAccessToken };
    let grant = Grant::new(AnyGrant(ck));
    let info = TokenInfo {
        token_id,
        actor_id: USER,
        kind,
        scopes: scopes.map(|s| s.into_iter().map(String::from).collect()),
        fine_grained: None,
        expires_at: None,
        grant: grant.clone(),
    };
    (Principal::Actor { id: USER, credential: gitvault_core::auth::Credential::Grant(grant) }, Some(info))
}

// ------------------------------------------------------------------ JWT

#[tokio::test]
async fn get_app_as_itself() {
    let b = backend();
    let (s, _, v) = send(&b, req("GET", "/app", Some(&app1()), "")).await;
    assert_eq!(s, StatusCode::OK);
    let keys: Vec<&str> = v.as_object().unwrap().keys().map(String::as_str).collect();
    assert!(keys.contains(&"installations_count"));
    assert_eq!(v["id"], 1);
    assert_eq!(v["client_id"], "Iv1.0000000000000001");
    assert_eq!(v["slug"], "my-app");
    assert_eq!(v["owner"]["login"], "acme");
    assert_eq!(v["description"], "does things");
    assert_eq!(v["external_url"], "https://my-app.example");
    assert_eq!(v["html_url"], "https://example.com/apps/my-app");
    assert_eq!(v["created_at"], "2023-11-14T21:56:40Z");
    assert_eq!(v["permissions"], json!({"contents": "write", "metadata": "read"}));
    assert_eq!(v["events"], json!(["push"]));
    assert_eq!(v["installations_count"], 2);
    assert!(v["node_id"].as_str().unwrap().starts_with("A_"));
}

#[tokio::test]
async fn get_app_key_order() {
    let b = backend();
    let res = router(&b).oneshot(req("GET", "/app", Some(&app1()), "")).await.unwrap();
    let body = String::from_utf8(res.into_body().collect().await.unwrap().to_bytes().to_vec()).unwrap();
    let order = ["\"id\"", "\"client_id\"", "\"slug\"", "\"node_id\"", "\"owner\"", "\"name\"", "\"description\"",
        "\"external_url\"", "\"html_url\"", "\"created_at\"", "\"updated_at\"", "\"permissions\"", "\"events\"",
        "\"installations_count\""];
    let pos: Vec<usize> = order.iter().map(|k| body.find(k).unwrap()).collect();
    assert!(pos.windows(2).all(|w| w[0] < w[1]), "{body}");
}

#[tokio::test]
async fn jwt_failures() {
    let b = backend();
    // No header: the assertion cannot be decoded.
    let (s, _, v) = send(&b, req("GET", "/app", None, "")).await;
    assert_eq!((s, v["message"].as_str().unwrap()), (StatusCode::UNAUTHORIZED, "A JSON web token could not be decoded"));
    assert_eq!(v["status"], "401");
    // A token scheme is not a bearer assertion.
    let (s, _, _) = send(&b, req("GET", "/app", Some(&format!("token {}", jwt("1", PRIV))), "")).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    // Wrong key.
    let (s, _, v) = send(&b, req("GET", "/app", Some(&format!("Bearer {}", jwt("1", OTHER_PRIV))), "")).await;
    assert_eq!((s, v["message"].as_str().unwrap()), (StatusCode::UNAUTHORIZED, "A JSON web token could not be decoded"));
    // Unknown app: 404 with the assertion message.
    let (s, _, v) = send(&b, req("GET", "/app", Some(&format!("Bearer {}", jwt("99", PRIV))), "")).await;
    assert_eq!((s, v["message"].as_str().unwrap()), (StatusCode::NOT_FOUND, "Integration not found"));
    // A user token is not accepted here.
    let (s, _, _) = send(&b, req("GET", "/app/installations", Some("Bearer ghp_abc"), "")).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn list_installations_paginated_newest_first() {
    let b = backend();
    let (s, h, v) = send(&b, req("GET", "/app/installations?per_page=1", Some(&app1()), "")).await;
    assert_eq!(s, StatusCode::OK);
    let arr = v.as_array().unwrap();
    assert_eq!(arr.len(), 1);
    assert_eq!(arr[0]["id"], 11);
    assert_eq!(
        h[header::LINK],
        "<https://api.example.com/app/installations?per_page=1&page=2>; rel=\"next\", <https://api.example.com/app/installations?per_page=1&page=2>; rel=\"last\""
    );
    let (_, _, v) = send(&b, req("GET", "/app/installations?per_page=1&page=2", Some(&app1()), "")).await;
    assert_eq!(v[0]["id"], 10);
    // since: created_at >= since.
    let (_, _, v) = send(&b, req("GET", "/app/installations?since=2023-11-14T22:10:00Z", Some(&app1()), "")).await;
    assert_eq!(v.as_array().unwrap().iter().map(|i| i["id"].as_u64().unwrap()).collect::<Vec<_>>(), vec![11]);
    let (s, _, v) = send(&b, req("GET", "/app/installations?since=yesterday", Some(&app1()), "")).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(v["message"], "The since parameter needs to be in ISO 8601 format: YYYY-MM-DDTHH:MM:SSZ");
    // outdated: none until a newer version exists.
    let (_, _, v) = send(&b, req("GET", "/app/installations?outdated=1", Some(&app1()), "")).await;
    assert_eq!(v, json!([]));
}

#[tokio::test]
async fn get_installation_body() {
    let b = backend();
    let (s, _, v) = send(&b, req("GET", "/app/installations/10", Some(&app1()), "")).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["id"], 10);
    assert_eq!(v["account"]["login"], "acme");
    assert_eq!(v["repository_selection"], "all");
    assert_eq!(v["access_tokens_url"], "https://api.example.com/app/installations/10/access_tokens");
    assert_eq!(v["repositories_url"], "https://api.example.com/installation/repositories");
    assert_eq!(v["html_url"], "https://example.com/organizations/acme/settings/installations/10");
    assert_eq!(v["app_id"], 1);
    assert_eq!(v["app_slug"], "my-app");
    assert_eq!(v["target_id"], ORG);
    assert_eq!(v["target_type"], "Organization");
    assert_eq!(v["suspended_by"], Value::Null);
    assert_eq!(v["suspended_at"], Value::Null);
    assert_eq!(v["single_file_name"], Value::Null);
    // Another app's installation is hidden.
    let (s, _, _) = send(&b, req("GET", "/app/installations/20", Some(&app1()), "")).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _, _) = send(&b, req("GET", "/app/installations/abc", Some(&app1()), "")).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn suspend_unsuspend_delete() {
    let b = backend();
    let (s, _, _) = send(&b, req("PUT", "/app/installations/10/suspended", Some(&app1()), "")).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (_, _, v) = send(&b, req("GET", "/app/installations/10", Some(&app1()), "")).await;
    assert_eq!(v["suspended_by"]["login"], "my-app[bot]");
    assert_eq!(v["suspended_at"], "2023-11-14T22:13:20Z");
    // A suspended installation cannot get tokens.
    let (s, _, v) = send(&b, req("POST", "/app/installations/10/access_tokens", Some(&app1()), "")).await;
    assert_eq!((s, v["message"].as_str().unwrap()), (StatusCode::FORBIDDEN, "This installation has been suspended"));
    let (s, _, _) = send(&b, req("DELETE", "/app/installations/10/suspended", Some(&app1()), "")).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (_, _, v) = send(&b, req("GET", "/app/installations/10", Some(&app1()), "")).await;
    assert_eq!(v["suspended_by"], Value::Null);
    let (s, _, _) = send(&b, req("DELETE", "/app/installations/10", Some(&app1()), "")).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, _, _) = send(&b, req("GET", "/app/installations/10", Some(&app1()), "")).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _, _) = send(&b, req("DELETE", "/app/installations/20", Some(&app1()), "")).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn create_token_full_and_narrowed() {
    let b = backend();
    let (s, _, v) = send(&b, req("POST", "/app/installations/10/access_tokens", Some(&app1()), "")).await;
    assert_eq!(s, StatusCode::CREATED);
    assert!(v["token"].as_str().unwrap().starts_with("ghs_"));
    assert_eq!(v["expires_at"], "2023-11-14T23:13:20Z");
    assert_eq!(v["permissions"], json!({"contents": "write", "metadata": "read"}));
    assert_eq!(v["repository_selection"], "all");
    assert!(v.get("repositories").is_none());

    let body = r#"{"repositories":["ONE"],"permissions":{"contents":"read"}}"#;
    let (s, _, v) = send(&b, req("POST", "/app/installations/10/access_tokens", Some(&app1()), body)).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    assert_eq!(v["permissions"], json!({"contents": "read"}));
    assert_eq!(v["repository_selection"], "selected");
    assert_eq!(v["repositories"], json!([{"id": 1, "name": "one", "full_name": "acme/one"}]));

    let (s, _, v) =
        send(&b, req("POST", "/app/installations/10/access_tokens", Some(&app1()), r#"{"repository_ids":[2]}"#)).await;
    assert_eq!(s, StatusCode::CREATED);
    assert_eq!(v["repositories"][0]["id"], 2);
}

#[tokio::test]
async fn create_token_errors() {
    let b = backend();
    let post = |body: &'static str, id: u64| req("POST", &format!("/app/installations/{id}/access_tokens"), Some(&app1()), body).map(|x| x);
    let cases: Vec<(&str, u64, StatusCode, &str)> = vec![
        (r#"{"permissions":"all"}"#, 10, StatusCode::UNPROCESSABLE_ENTITY, "Invalid permissions format"),
        (r#"{"permissions":{"contents":"delete"}}"#, 10, StatusCode::UNPROCESSABLE_ENTITY,
            "There is at least one permission action that is not supported. It should be one of: \"read\", \"write\" or \"admin\"."),
        // Payload validation runs before the installation lookup.
        (r#"{"permissions":{"contents":true}}"#, 999, StatusCode::UNPROCESSABLE_ENTITY,
            "There is at least one permission action that is not supported. It should be one of: \"read\", \"write\" or \"admin\"."),
        (r#"{"permissions":{"issues":"read"}}"#, 10, StatusCode::UNPROCESSABLE_ENTITY,
            "The permissions requested are not granted to this installation."),
        (r#"{"permissions":{"contents":"admin"}}"#, 10, StatusCode::UNPROCESSABLE_ENTITY,
            "The level of access for permissions requested are not granted to this installation."),
        (r#"{"repositories":["nope"]}"#, 10, StatusCode::UNPROCESSABLE_ENTITY,
            "There is at least one repository that does not exist or is not accessible to the parent installation."),
        (r#"{"repository_ids":[3]}"#, 10, StatusCode::UNPROCESSABLE_ENTITY,
            "There is at least one repository that does not exist or is not accessible to the parent installation."),
        ("{", 10, StatusCode::BAD_REQUEST, "Problems parsing JSON"),
        ("", 999, StatusCode::NOT_FOUND, "Not Found"),
        ("", 20, StatusCode::NOT_FOUND, "Not Found"),
    ];
    for (body, id, status, message) in cases {
        let (s, _, v) = send(&b, post(body, id)).await;
        assert_eq!((s, v["message"].as_str().unwrap()), (status, message), "{body}");
        assert_eq!(
            v["documentation_url"],
            "https://docs.example.com/rest/reference/apps#create-an-installation-access-token-for-an-app"
        );
        assert!(v.get("token").is_none());
    }
}

#[tokio::test]
async fn installation_for_repo_org_user() {
    let b = backend();
    let (s, _, v) = send(&b, req("GET", "/repositories/2/installation", Some(&app1()), "")).await;
    assert_eq!((s, v["id"].as_u64()), (StatusCode::OK, Some(10)));
    let (s, _, v) = send(&b, req("GET", "/repositories/3/installation", Some(&app1()), "")).await;
    assert_eq!((s, v["id"].as_u64()), (StatusCode::OK, Some(11)));
    let (s, _, _) = send(&b, req("GET", "/repositories/0/installation", Some(&app1()), "")).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _, v) = send(&b, req("GET", "/organizations/50/installation", Some(&app1()), "")).await;
    assert_eq!((s, v["id"].as_u64()), (StatusCode::OK, Some(10)));
    // A user is not an organization.
    let (s, _, _) = send(&b, req("GET", "/organizations/7/installation", Some(&app1()), "")).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _, v) = send(&b, req("GET", "/user/7/installation", Some(&app1()), "")).await;
    assert_eq!((s, v["id"].as_u64()), (StatusCode::OK, Some(11)));
    assert_eq!(v["html_url"], "https://example.com/settings/installations/11");
    let (s, _, _) = send(&b, req("GET", "/user/0/installation", Some(&app1()), "")).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    // App 2 is not installed on user 7.
    let other = format!("Bearer {}", jwt("2", PRIV));
    let (s, _, _) = send(&b, req("GET", "/user/7/installation", Some(&other), "")).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    // JWT first.
    let (s, _, _) = send(&b, req("GET", "/organizations/50/installation", None, "")).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
}

// ---------------------------------------------------------------- tokens

#[tokio::test]
async fn app_by_id_visibility() {
    let b = backend();
    // Public: anyone.
    let (s, _, v) = send(&b, req("GET", "/app/2", None, "")).await;
    assert_eq!(s, StatusCode::OK);
    assert!(v.get("installations_count").is_none());
    // Private: hidden from anonymous and strangers.
    let (s, _, _) = send(&b, req("GET", "/app/1", None, "")).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let r = as_principal(req("GET", "/app/1", None, ""), Principal::actor(USER), None);
    assert_eq!(send(&b, r).await.0, StatusCode::NOT_FOUND);
    // Org member: needs read:org on a classic token.
    b.add_member(USER, ORG);
    let r = as_principal(req("GET", "/app/1", None, ""), Principal::actor(USER), None);
    assert_eq!(send(&b, r).await.0, StatusCode::OK);
    let (p, t) = token_user(1, TokenKind::ClassicPat, Some(vec!["repo"]));
    assert_eq!(send(&b, as_principal(req("GET", "/app/1", None, ""), p, t)).await.0, StatusCode::NOT_FOUND);
    let (p, t) = token_user(1, TokenKind::ClassicPat, Some(vec!["read:org"]));
    assert_eq!(send(&b, as_principal(req("GET", "/app/1", None, ""), p, t)).await.0, StatusCode::OK);
    // Its own installation may read it.
    let i = gitvault_apps::Installation::new(InstallationId(10), Account::org(ORG), RepositorySelection::All, &version(1, 1));
    let grant = installation_grant(&i);
    b.put_installation_grant(grant.clone());
    let r = as_principal(req("GET", "/app/1", None, ""), installation_principal(grant, 900), None);
    assert_eq!(send(&b, r).await.0, StatusCode::OK);
    let (s, _, _) = send(&b, req("GET", "/app/0", None, "")).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn installation_repositories() {
    let b = backend();
    let (s, _, v) = send(&b, req("GET", "/installation/repositories", None, "")).await;
    assert_eq!((s, v["message"].as_str().unwrap()), (StatusCode::UNAUTHORIZED, "Requires authentication"));
    let r = as_principal(req("GET", "/installation/repositories", None, ""), Principal::actor(USER), None);
    let (s, _, v) = send(&b, r).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    assert_eq!(
        v["message"],
        "You must authenticate with an installation access token in order to list repositories for an installation."
    );
    let i = gitvault_apps::Installation::new(InstallationId(10), Account::org(ORG), RepositorySelection::All, &version(1, 1));
    let grant = installation_grant(&i);
    b.put_installation_grant(grant.clone());
    let r = as_principal(req("GET", "/installation/repositories?per_page=1", None, ""), installation_principal(grant, 900), None);
    let (s, h, v) = send(&b, r).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["total_count"], 2);
    assert_eq!(v["repository_selection"], "all");
    assert_eq!(v["repositories"], json!([{"id": 1, "name": "one", "full_name": "acme/one"}]));
    assert!(h[header::LINK].to_str().unwrap().contains("page=2>; rel=\"next\""));
}

#[tokio::test]
async fn user_installations() {
    let b = backend();
    b.grant_installation_access(USER, InstallationId(10));
    b.grant_installation_access(USER, InstallationId(11));
    b.put_user_token_app(5, IntegrationId(1));
    let (s, _, _) = send(&b, req("GET", "/user/installations", None, "")).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    let (p, t) = token_user(4, TokenKind::ClassicPat, Some(vec!["repo"]));
    let (s, _, v) = send(&b, as_principal(req("GET", "/user/installations", None, ""), p, t)).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    assert_eq!(
        v["message"],
        "You must authenticate with an access token authorized to a GitVault App in order to list installations"
    );
    let (p, t) = token_user(5, TokenKind::UserToServer, None);
    let (s, h, v) = send(&b, as_principal(req("GET", "/user/installations?per_page=1", None, ""), p, t)).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["total_count"], 2);
    assert_eq!(v["installations"].as_array().unwrap().len(), 1);
    assert_eq!(v["installations"][0]["id"], 10);
    assert!(h.contains_key(header::LINK));
}

#[tokio::test]
async fn user_installation_repositories() {
    let b = backend();
    b.grant_installation_access(USER, InstallationId(10));
    b.grant_repo_read(USER, rid(2));
    let uri = "/user/installations/10/repositories";
    // Anonymous and inaccessible installations are 404.
    assert_eq!(send(&b, req("GET", uri, None, "")).await.0, StatusCode::NOT_FOUND);
    let r = as_principal(req("GET", "/user/installations/11/repositories", None, ""), Principal::actor(USER), None);
    assert_eq!(send(&b, r).await.0, StatusCode::NOT_FOUND);
    // Basic auth: the repositories the user can read.
    let (s, _, v) = send(&b, as_principal(req("GET", uri, None, ""), Principal::actor(USER), None)).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v, json!({"total_count": 1, "repositories": [{"id": 2, "name": "two", "full_name": "acme/two"}]}));
    // A classic token needs read:org for an org installation.
    let (p, t) = token_user(4, TokenKind::ClassicPat, Some(vec!["repo"]));
    let (s, _, v) = send(&b, as_principal(req("GET", uri, None, ""), p, t)).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    assert_eq!(
        v["message"],
        "You must authenticate with an access token authorized to a GitVault App, a personal access token, or basic auth in order to list repositories for an installation."
    );
    let (p, t) = token_user(4, TokenKind::ClassicPat, Some(vec!["read:org"]));
    assert_eq!(send(&b, as_principal(req("GET", uri, None, ""), p, t)).await.0, StatusCode::OK);
}

#[test]
fn jwt_routes() {
    assert!(is_jwt_route("/app"));
    assert!(is_jwt_route("/app/installations/1/access_tokens"));
    assert!(is_jwt_route("/repositories/1/installation"));
    assert!(is_jwt_route("/organizations/1/installation"));
    assert!(is_jwt_route("/user/1/installation"));
    assert!(!is_jwt_route("/app/1"));
    assert!(!is_jwt_route("/user/installations/1"));
    assert!(!is_jwt_route("/installation/repositories"));
    assert!(!is_jwt_route("/user/installations"));
}
