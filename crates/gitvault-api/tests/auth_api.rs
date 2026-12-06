//! Authentication, auth headers and credential revocation over HTTP.
//! Expected behaviour comes from `app/api/request_credentials.rb`,
//! `app/api/app/user_login_dependency.rb`, `app/api/app/delivery_dependency.rb`
//! and `app/api/token_revocation.rb`.

use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::response::IntoResponse;
use axum::routing::get;
use axum::{Extension, Router};
use base64::Engine;
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt;

use gitvault_api::auth::{self, AcceptedScopes, AuthBackend, AuthOutcome};
use gitvault_api::ApiConfig;
use gitvault_auth::format::{generate_fine_grained, generate_oauth};
use gitvault_auth::{
    FineGrantedAccess, FixedClock, MemTokenStore, StoredToken, TokenAccess, TokenAuthenticator,
    TokenKind, TokenStore,
};
use gitvault_core::auth::Principal;

const NOW: u64 = 1_700_000_000;
const ACTOR: u64 = 7;

struct TestBackend {
    authn: TokenAuthenticator<MemTokenStore, FixedClock>,
    config: ApiConfig,
    enterprise: bool,
}

impl AuthBackend for TestBackend {
    type Tokens = MemTokenStore;
    type Clock = FixedClock;
    fn authenticator(&self) -> &TokenAuthenticator<MemTokenStore, FixedClock> {
        &self.authn
    }
    fn config(&self) -> &ApiConfig {
        &self.config
    }
    fn api_password_auth_supported(&self) -> bool {
        self.enterprise
    }
    fn enterprise(&self) -> bool {
        self.enterprise
    }
    fn verify_password(&self, login: &str, password: &str) -> Option<u64> {
        (login == "octo" && password == "hunter2").then_some(ACTOR)
    }
}

fn backend(enterprise: bool) -> Arc<TestBackend> {
    Arc::new(TestBackend {
        authn: TokenAuthenticator::with_clock(MemTokenStore::new(), FixedClock::at(NOW)),
        config: ApiConfig {
            api_base: "https://api.gitvault.test".into(),
            docs_base: "https://docs.gitvault.test".into(),
        },
        enterprise,
    })
}

fn add(b: &TestBackend, id: u64, kind: TokenKind, access: TokenAccess, exp: Option<u64>) -> String {
    let t = if kind == TokenKind::FineGrained { generate_fine_grained() } else { generate_oauth(kind) };
    b.authn
        .store()
        .insert(StoredToken {
            id,
            actor_id: ACTOR,
            kind,
            hashed_token: t.hashed.clone(),
            token_last_eight: t.last_eight.clone(),
            access,
            expires_at: exp,
            accessed_at: None,
            created_at: NOW - 10,
            app_token_expiration_enabled: false,
        })
        .unwrap();
    t.raw
}

fn scopes(xs: &[&str]) -> TokenAccess {
    TokenAccess::Scopes(xs.iter().map(|s| s.to_string()).collect())
}

/// A protected app: `/whoami` echoes the principal; `/hooks` declares its
/// accepted scopes.
fn app(b: Arc<TestBackend>) -> Router {
    Router::new()
        .route(
            "/whoami",
            get(|Extension(o): Extension<AuthOutcome>| async move {
                let id = match o.principal {
                    Principal::Anonymous => Value::Null,
                    Principal::Actor { id } => json!(id),
                };
                axum::Json(json!({ "id": id }))
            }),
        )
        .route(
            "/hooks",
            get(|| async {
                let mut r = "ok".into_response();
                r.extensions_mut()
                    .insert(AcceptedScopes(vec!["admin:repo_hook", "repo", "read:repo_hook", "user:assets"]));
                r
            }),
        )
        .layer(axum::middleware::from_fn_with_state(b.clone(), auth::middleware::<TestBackend>))
        .merge(auth::routes(b))
}

async fn send(app: &Router, req: Request<Body>) -> (StatusCode, axum::http::HeaderMap, Value) {
    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let headers = resp.headers().clone();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, headers, body)
}

fn get_with(path: &str, auth: Option<String>) -> Request<Body> {
    let mut r = Request::get(path);
    if let Some(a) = auth {
        r = r.header("authorization", a);
    }
    r.body(Body::empty()).unwrap()
}

fn basic(user: &str, pass: &str) -> String {
    format!("Basic {}", base64::engine::general_purpose::STANDARD.encode(format!("{user}:{pass}")))
}

#[tokio::test]
async fn token_schemes_authenticate_and_set_scope_headers() {
    let b = backend(false);
    let raw = add(&b, 1, TokenKind::ClassicPat, scopes(&["repo", "gist", "offline_access"]), Some(NOW + 86_400));
    let app = app(b);
    for scheme in ["token", "Bearer", "OAUTH2"] {
        let (s, h, body) = send(&app, get_with("/whoami", Some(format!("{scheme} {raw}")))).await;
        assert_eq!(s, StatusCode::OK, "{scheme}");
        assert_eq!(body, json!({ "id": ACTOR }));
        assert_eq!(h["x-oauth-scopes"], "repo, gist");
        assert_eq!(h["x-accepted-oauth-scopes"], "repo");
        assert_eq!(h["gitvault-authentication-token-expiration"], "2023-11-15 22:13:20 UTC");
    }
    // Endpoint-declared accepted scopes: public ones only, sorted.
    let (_, h, _) = send(&app, get_with("/hooks", Some(format!("token {raw}")))).await;
    assert_eq!(h["x-accepted-oauth-scopes"], "admin:repo_hook, read:repo_hook, repo");
}

#[tokio::test]
async fn anonymous_has_no_auth_headers() {
    let app = app(backend(false));
    let (s, h, body) = send(&app, get_with("/whoami", None)).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(body, json!({ "id": null }));
    assert!(h.get("x-oauth-scopes").is_none());
}

#[tokio::test]
async fn bad_expired_and_revoked_tokens_are_401() {
    let b = backend(false);
    let expired = add(&b, 1, TokenKind::ClassicPat, scopes(&["repo"]), Some(NOW));
    let app = app(b.clone());
    let unknown = generate_oauth(TokenKind::ClassicPat).raw;
    for t in [expired.as_str(), unknown.as_str(), "garbage"] {
        let (s, _, body) = send(&app, get_with("/whoami", Some(format!("token {t}")))).await;
        assert_eq!(s, StatusCode::UNAUTHORIZED);
        assert_eq!(body["message"], "Bad credentials");
    }
}

#[tokio::test]
async fn non_refreshable_oauth_token_never_expires() {
    let b = backend(false);
    // Not refreshable: legacy never treats it as expired.
    let raw = add(&b, 1, TokenKind::OAuth, scopes(&["read:org"]), Some(NOW - 5));
    let app = app(b);
    let (s, h, _) = send(&app, get_with("/whoami", Some(format!("token {raw}")))).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(h["x-oauth-scopes"], "read:org");
    // The header reflects expires_at whenever it is set (delivery_dependency.rb:92).
    assert!(h.get("gitvault-authentication-token-expiration").is_some());
}

#[tokio::test]
async fn fine_grained_token_sends_only_expiration() {
    let b = backend(false);
    let raw = add(&b, 1, TokenKind::FineGrained, TokenAccess::FineGrained(FineGrantedAccess::default()), Some(NOW + 60));
    let app = app(b);
    let (s, h, body) = send(&app, get_with("/whoami", Some(format!("Bearer {raw}")))).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(body, json!({ "id": ACTOR }));
    assert!(h.get("x-oauth-scopes").is_none());
    assert!(h.get("x-accepted-oauth-scopes").is_none());
    assert!(h.get("gitvault-authentication-token-expiration").is_some());
}

#[tokio::test]
async fn basic_auth_with_token_in_login_or_password() {
    let b = backend(false);
    let raw = add(&b, 1, TokenKind::ClassicPat, scopes(&["repo"]), None);
    let app = app(b);
    for header in [basic(&raw, ""), basic(&raw, "x-oauth-basic"), basic("octo", &raw)] {
        let (s, _, body) = send(&app, get_with("/whoami", Some(header))).await;
        assert_eq!(s, StatusCode::OK);
        assert_eq!(body, json!({ "id": ACTOR }));
    }
}

#[tokio::test]
async fn basic_password_is_ignored_on_dotcom_and_checked_on_enterprise() {
    // gitvault.com: password auth is blocked, so the password is ignored and
    // the request is anonymous (Attempt#login_password_present_and_supported?).
    let app_com = app(backend(false));
    let (s, _, body) = send(&app_com, get_with("/whoami", Some(basic("octo", "hunter2")))).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(body, json!({ "id": null }));

    let app_ent = app(backend(true));
    let (s, _, body) = send(&app_ent, get_with("/whoami", Some(basic("octo", "hunter2")))).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(body, json!({ "id": ACTOR }));
    let (s, _, body) = send(&app_ent, get_with("/whoami", Some(basic("octo", "wrong")))).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    assert_eq!(body["message"], "Bad credentials");
}

#[tokio::test]
async fn token_in_query_params_is_400() {
    let b = backend(false);
    let raw = add(&b, 1, TokenKind::ClassicPat, scopes(&["repo"]), None);
    let app = app(b);
    let (s, _, body) = send(&app, get_with(&format!("/whoami?access_token={raw}"), None)).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(body["message"].as_str().unwrap().starts_with("Must specify access token via Authorization header."));
    assert_eq!(body["documentation_url"], "https://docs.gitvault.test/v3/#oauth2-token-sent-in-a-header");
}

fn revoke_req(body: Value, auth: Option<String>) -> Request<Body> {
    let mut r = Request::post("/credentials/revoke").header("content-type", "application/json");
    if let Some(a) = auth {
        r = r.header("authorization", a);
    }
    r.body(Body::from(body.to_string())).unwrap()
}

#[tokio::test]
async fn revoke_credentials() {
    let b = backend(false);
    let pat = add(&b, 1, TokenKind::ClassicPat, scopes(&["repo"]), None);
    let oauth = add(&b, 2, TokenKind::OAuth, scopes(&["repo"]), None);
    let fg = add(&b, 3, TokenKind::FineGrained, TokenAccess::FineGrained(FineGrantedAccess::default()), None);
    let keep = add(&b, 4, TokenKind::ClassicPat, scopes(&["repo"]), None);
    let app = app(b.clone());

    let (s, _, _) = send(
        &app,
        revoke_req(json!({ "credentials": [format!(" {pat} "), pat.clone(), oauth, fg, "junk"] }), None),
    )
    .await;
    assert_eq!(s, StatusCode::ACCEPTED);
    // Classic PAT is kept with expires_at = now; others are destroyed.
    assert_eq!(b.authn.store().get(1).unwrap().expires_at, Some(NOW));
    assert!(b.authn.store().get(2).is_none());
    assert!(b.authn.store().get(3).is_none());
    let (s, _, _) = send(&app, get_with("/whoami", Some(format!("token {pat}")))).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);

    // Authenticated callers are refused on gitvault.com.
    let (s, _, body) = send(&app, revoke_req(json!({ "credentials": ["x"] }), Some(format!("token {keep}")))).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    assert_eq!(body["message"], "This API endpoint can only be accessed anonymously.");

    // Validation.
    let (s, _, _) = send(&app, revoke_req(json!({ "credentials": [] }), None)).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let many: Vec<String> = (0..1001).map(|i| i.to_string()).collect();
    let (s, _, _) = send(&app, revoke_req(json!({ "credentials": many }), None)).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let r = Request::post("/credentials/revoke").body(Body::from("{nope")).unwrap();
    let (s, _, body) = send(&app, r).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert_eq!(body["message"], "Problems parsing JSON");
}

#[tokio::test]
async fn revoke_allows_authenticated_on_enterprise() {
    let b = backend(true);
    let keep = add(&b, 4, TokenKind::ClassicPat, scopes(&["repo"]), None);
    let app = app(b);
    let (s, _, _) = send(&app, revoke_req(json!({ "credentials": ["x"] }), Some(format!("token {keep}")))).await;
    assert_eq!(s, StatusCode::ACCEPTED);
}
