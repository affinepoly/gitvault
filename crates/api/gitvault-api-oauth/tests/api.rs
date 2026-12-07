//! Endpoint tests over the in-memory backend, with `oneshot`.

use std::collections::HashMap;
use std::sync::Arc;

use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use base64::Engine;
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt;

use gitvault_api_oauth::memory::{MemOAuthBackend, SESSION_HEADER};
use gitvault_api_oauth::{is_oauth_route, routes};
use gitvault_auth::TokenStore;
use gitvault_oauth::{CallbackUrl, ClientKind, ClientRef, DeviceCheck, OAuthClient, OAuthStore};

const T0: u64 = 1_700_000_000;
const OAPP: &str = "0123456789abcdef0123";
const GHAPP: &str = "Iv1.0123456789abcdef";

struct World {
    b: Arc<MemOAuthBackend>,
    secret: String,
    gh_secret: String,
}

fn client(kind: ClientKind, id: u64, client_id: &str) -> OAuthClient {
    OAuthClient {
        client: ClientRef { kind, id },
        client_id: client_id.into(),
        name: "App".into(),
        url: "https://app.example".into(),
        owner_id: 1,
        callback_urls: CallbackUrl::with_legacy_defaults(&["https://app.example/cb"]),
        secrets: vec![],
        suspended: false,
        spammy: false,
        device_flow_enabled: true,
        user_token_expiration_enabled: false,
        gitvault_owned: false,
        auto_approve: false,
        registered_scopes: vec![],
        fragment_exempt: false,
        domain: None,
    }
}

fn world() -> World {
    let mut b = MemOAuthBackend::new(T0, &[(7, "octocat"), (50, "acme")]);
    b.repositories.insert((50, "rails".into()), 77);
    let mut c = client(ClientKind::OAuthApp, 1, OAPP);
    let secret = c.generate_secret(1, 1, T0).unwrap().plaintext;
    b.service.store.save_client(c).unwrap();
    let mut g = client(ClientKind::GitVaultApp, 2, GHAPP);
    g.user_token_expiration_enabled = true;
    let gh_secret = g.generate_secret(2, 1, T0).unwrap().plaintext;
    b.service.store.save_client(g).unwrap();
    World { b: Arc::new(b), secret, gh_secret }
}

struct Res {
    status: StatusCode,
    headers: axum::http::HeaderMap,
    text: String,
}

impl Res {
    fn json(&self) -> Value {
        serde_json::from_str(&self.text).unwrap_or(Value::Null)
    }
    fn form(&self) -> HashMap<String, String> {
        form_parse(&self.text)
    }
}

fn form_parse(s: &str) -> HashMap<String, String> {
    s.split('&')
        .filter(|p| !p.is_empty())
        .map(|p| {
            let (k, v) = p.split_once('=').unwrap_or((p, ""));
            let dec = |x: &str| {
                let x = x.replace('+', " ");
                let b = x.as_bytes();
                let mut out = Vec::new();
                let mut i = 0;
                while i < b.len() {
                    if b[i] == b'%' && i + 2 < b.len() {
                        out.push(u8::from_str_radix(&x[i + 1..i + 3], 16).unwrap());
                        i += 3;
                    } else {
                        out.push(b[i]);
                        i += 1;
                    }
                }
                String::from_utf8(out).unwrap()
            };
            (dec(k), dec(v))
        })
        .collect()
}

async fn send(w: &World, req: Request<Body>) -> Res {
    let res = routes::<MemOAuthBackend>().with_state(w.b.clone()).oneshot(req).await.unwrap();
    let status = res.status();
    let headers = res.headers().clone();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    Res { status, headers, text: String::from_utf8(bytes.to_vec()).unwrap() }
}

fn form_post(uri: &str, body: &str) -> Request<Body> {
    Request::post(uri).header(header::CONTENT_TYPE, "application/x-www-form-urlencoded").body(Body::from(body.to_owned())).unwrap()
}

fn basic(id: &str, secret: &str) -> String {
    format!("Basic {}", base64::engine::general_purpose::STANDARD.encode(format!("{id}:{secret}")))
}

async fn authorize_code(w: &World, client_id: &str, extra: &str) -> String {
    let req = Request::post("/login/oauth/authorize")
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .header(SESSION_HEADER, "7")
        .body(Body::from(format!("client_id={client_id}&scope=repo&state=st&authorize=1{extra}")))
        .unwrap();
    let r = send(w, req).await;
    assert_eq!(r.status, StatusCode::FOUND, "{}", r.text);
    let loc = r.headers[header::LOCATION].to_str().unwrap().to_owned();
    assert!(loc.starts_with("https://app.example/cb?code="), "{loc}");
    assert!(loc.ends_with("&state=st"));
    form_parse(loc.split_once('?').unwrap().1)["code"].clone()
}

#[tokio::test]
async fn authorize_endpoint_decisions() {
    let w = world();
    // Not signed in: to the login page with return_to.
    let r = send(&w, Request::get("/login/oauth/authorize?client_id=0123456789abcdef0123&scope=repo").body(Body::empty()).unwrap()).await;
    assert_eq!(r.status, StatusCode::FOUND);
    assert_eq!(
        r.headers[header::LOCATION],
        "/login?client_id=0123456789abcdef0123&return_to=%2Flogin%2Foauth%2Fauthorize%3Fclient_id%3D0123456789abcdef0123%26scope%3Drepo"
    );
    let get = |q: &str| Request::get(format!("/login/oauth/authorize?{q}")).header(SESSION_HEADER, "7").body(Body::empty()).unwrap();
    let r = send(&w, get("client_id=ffffffffffffffffffff")).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    let r = send(&w, get("client_id=0123456789abcdef0123&scope=repo%20user&state=s")).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(
        r.json(),
        json!({"decision": "consent", "client_id": OAPP, "app_name": "App", "github_app": false, "scopes": ["repo", "user"],
               "authorized_scopes": null, "redirect_uri": "https://app.example/cb", "redirect_uri_specified": false,
               "state": "s", "rate_limited": false, "app_url": "https://app.example", "owner_login": null,
               "user_login": "octocat"})
    );
    let r = send(&w, get("client_id=0123456789abcdef0123&redirect_uri=https%3A%2F%2Fevil.example%2F")).await;
    assert_eq!(r.json(), json!({"decision": "invalid_redirect_uri", "rejection_reason": null}));
    let r = send(&w, get("client_id=0123456789abcdef0123&code_challenge=abc")).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    assert!(r.text.starts_with("When utilizing PKCE (RFC 7636)"));
    // Approve, then the already-authorized shortcut.
    authorize_code(&w, OAPP, "").await;
    let r = send(&w, get("client_id=0123456789abcdef0123&scope=public_repo&state=s")).await;
    assert_eq!(r.status, StatusCode::FOUND);
    assert!(r.headers[header::LOCATION].to_str().unwrap().contains("code="));
    // GitVault App without a callback URL.
    let mut g = w.b.service.store.client_by_client_id(GHAPP).unwrap().unwrap();
    g.callback_urls.clear();
    w.b.service.store.save_client(g).unwrap();
    let r = send(&w, get("client_id=Iv1.0123456789abcdef")).await;
    assert_eq!((r.status, r.text.as_str()), (StatusCode::FORBIDDEN, "This GitVault App must be configured with a callback URL"));
}

#[tokio::test]
async fn code_flow_over_http() {
    let w = world();
    let code = authorize_code(&w, OAPP, "").await;
    // Form request, default (form) response.
    let r = send(&w, form_post("/login/oauth/access_token", &format!("client_id={OAPP}&client_secret={}&code={code}", w.secret))).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.headers[header::CONTENT_TYPE], "application/x-www-form-urlencoded");
    let f = r.form();
    assert!(f["access_token"].starts_with("gho_"));
    assert_eq!((f["scope"].as_str(), f["token_type"].as_str()), ("repo", "bearer"));
    assert!(r.text.starts_with("access_token="));
    // The token authenticates.
    assert!(w.b.service.tokens.find_by_hash(&gitvault_auth::hash_token(&f["access_token"])).unwrap().is_some());

    // Replay, JSON body and JSON response.
    let req = Request::post("/login/oauth/access_token")
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::ACCEPT, "application/json")
        .body(Body::from(json!({"client_id": OAPP, "client_secret": w.secret, "code": code}).to_string()))
        .unwrap();
    let r = send(&w, req).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(
        r.text,
        "{\"error\":\"bad_verification_code\",\"error_description\":\"The code passed is incorrect or expired.\",\"error_uri\":\"https://docs.gitvault.com/apps/managing-oauth-apps/troubleshooting-oauth-app-access-token-request-errors/#bad-verification-code\"}"
    );

    // Wrong secret through Basic auth.
    let code = authorize_code(&w, OAPP, "").await;
    let req = Request::post("/login/oauth/access_token")
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .header(header::ACCEPT, "application/json")
        .header(header::AUTHORIZATION, basic(OAPP, "nope"))
        .body(Body::from(format!("code={code}")))
        .unwrap();
    assert_eq!(send(&w, req).await.json()["error"], "incorrect_client_credentials");

    // XML.
    let req = Request::post(format!("/login/oauth/access_token?client_id={OAPP}&client_secret={}&code=x&refresh_token=1", w.secret))
        .header(header::ACCEPT, "application/xml")
        .body(Body::empty())
        .unwrap();
    let r = send(&w, req).await;
    assert!(r.text.starts_with("<OAuth>\n  <error>unsupported_grant_type</error>\n"), "{}", r.text);

    // Invalid JSON is a bare 400; an unknown client 404.
    let req = Request::post("/login/oauth/access_token").header(header::CONTENT_TYPE, "application/json").body(Body::from("{")).unwrap();
    assert_eq!(send(&w, req).await.status, StatusCode::BAD_REQUEST);
    let r = send(&w, form_post("/login/oauth/access_token", "client_id=ffffffffffffffffffff&code=x")).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn pkce_mismatch_over_http() {
    let w = world();
    let extra = "&code_challenge=E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM&code_challenge_method=S256";
    let code = authorize_code(&w, OAPP, extra).await;
    let req = Request::post("/login/oauth/access_token")
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .header(header::ACCEPT, "application/json")
        .body(Body::from(format!("client_id={OAPP}&client_secret={}&code={code}&code_verifier={}", w.secret, "x".repeat(43))))
        .unwrap();
    let r = send(&w, req).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    assert_eq!(r.json()["error"], "invalid_grant");
    let code = authorize_code(&w, OAPP, extra).await;
    let r = send(
        &w,
        form_post(
            "/login/oauth/access_token",
            &format!("client_id={OAPP}&client_secret={}&code={code}&code_verifier=dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk", w.secret),
        ),
    )
    .await;
    assert!(r.form()["access_token"].starts_with("gho_"));
}

#[tokio::test]
async fn device_flow_over_http() {
    let w = world();
    let r = send(&w, form_post("/login/device/code", &format!("client_id={GHAPP}"))).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.headers[header::CONTENT_TYPE], "application/x-www-form-urlencoded");
    let f = r.form();
    assert_eq!(f["verification_uri"], "https://gitvault.com/login/device");
    assert_eq!((f["expires_in"].as_str(), f["interval"].as_str()), ("900", "5"));
    let device = f["device_code"].clone();
    let poll = || {
        Request::post("/login/oauth/access_token")
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .header(header::ACCEPT, "application/json")
            .body(Body::from(format!("client_id={GHAPP}&device_code={device}&grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Adevice_code")))
            .unwrap()
    };
    assert_eq!(send(&w, poll()).await.json()["error"], "authorization_pending");
    let r = send(&w, poll()).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(
        r.json(),
        json!({"error": "slow_down", "error_description": "Too many requests have been made in the same timeframe.",
               "error_uri": "https://docs.gitvault.com", "interval": 10})
    );
    assert_eq!(w.b.service.device_decide(&f["user_code"], 7, true).unwrap(), DeviceCheck::Success);
    w.b.service.clock.set(T0 + 60);
    let r = send(&w, poll()).await.json();
    assert!(r["access_token"].as_str().unwrap().starts_with("ghu_"));
    assert_eq!(r["expires_in"], 28800);
    assert!(r["refresh_token"].as_str().unwrap().starts_with("ghr_"));

    // A device-flow refresh token works without a client secret.
    let req = Request::post("/login/oauth/access_token")
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .header(header::ACCEPT, "application/json")
        .body(Body::from(format!("client_id={GHAPP}&grant_type=refresh_token&refresh_token={}", r["refresh_token"].as_str().unwrap())))
        .unwrap();
    let r2 = send(&w, req).await.json();
    assert!(r2["access_token"].as_str().unwrap().starts_with("ghu_"), "{r2}");

    // Errors are 400 at the device code endpoint.
    let r = send(&w, form_post("/login/device/code", &format!("client_id={OAPP}&scope=repo%20bogus"))).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    assert_eq!(r.form()["error"], "invalid_scope");
}

fn app_req(method: &str, uri: &str, auth: Option<String>, body: Value) -> Request<Body> {
    let mut b = Request::builder().method(method).uri(uri).header(header::CONTENT_TYPE, "application/json");
    if let Some(a) = auth {
        b = b.header(header::AUTHORIZATION, a);
    }
    b.body(Body::from(body.to_string())).unwrap()
}

async fn oauth_token(w: &World) -> String {
    let code = authorize_code(w, OAPP, "").await;
    send(w, form_post("/login/oauth/access_token", &format!("client_id={OAPP}&client_secret={}&code={code}", w.secret))).await.form()["access_token"].clone()
}

#[tokio::test]
async fn application_token_api() {
    let w = world();
    let token = oauth_token(&w).await;
    let auth = Some(basic(OAPP, &w.secret));
    let uri = format!("/applications/{OAPP}/token");

    // Authentication.
    assert_eq!(send(&w, app_req("POST", &uri, None, json!({"access_token": token}))).await.status, StatusCode::NOT_FOUND);
    let r = send(&w, app_req("POST", &uri, Some(basic(OAPP, "bad")), json!({"access_token": token}))).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    assert_eq!(r.json()["message"], "Bad credentials");
    // Schema.
    let r = send(&w, app_req("POST", &uri, auth.clone(), json!({}))).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(r.json()["message"], "Invalid request.\n\n\"access_token\" wasn't supplied.");
    // Path client id must be the authenticated client.
    let r = send(&w, app_req("POST", &format!("/applications/{GHAPP}/token"), auth.clone(), json!({"access_token": token}))).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    // Unknown token.
    let r = send(&w, app_req("POST", &uri, auth.clone(), json!({"access_token": "gho_nope"}))).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);

    // Check.
    let r = send(&w, app_req("POST", &uri, auth.clone(), json!({"access_token": token}))).await;
    assert_eq!(r.status, StatusCode::OK);
    let v = r.json();
    assert_eq!(v["token"], token.as_str());
    assert_eq!(v["token_last_eight"], &token[32..]);
    assert_eq!(v["app"], json!({"name": "App", "url": "https://app.example", "client_id": OAPP}));
    assert_eq!(v["scopes"], json!(["repo"]));
    assert_eq!(v["user"], json!({"login": "octocat", "id": 7}));
    assert_eq!(v["hashed_token"].as_str().unwrap().len(), 64);
    assert!(r.text.starts_with("{\"id\":"));

    // Reset.
    let r = send(&w, app_req("PATCH", &uri, auth.clone(), json!({"access_token": token}))).await;
    let new_token = r.json()["token"].as_str().unwrap().to_owned();
    assert_ne!(new_token, token);
    assert_eq!(send(&w, app_req("POST", &uri, auth.clone(), json!({"access_token": token}))).await.status, StatusCode::NOT_FOUND);

    // Delete token.
    let r = send(&w, app_req("DELETE", &uri, auth.clone(), json!({"access_token": new_token}))).await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
    assert_eq!(send(&w, app_req("POST", &uri, auth.clone(), json!({"access_token": new_token}))).await.status, StatusCode::NOT_FOUND);

    // Delete grant: every token of the authorization goes.
    let t1 = oauth_token(&w).await;
    let t2 = oauth_token(&w).await;
    let r = send(&w, app_req("DELETE", &format!("/applications/{OAPP}/grant"), auth.clone(), json!({"access_token": t1}))).await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
    assert_eq!(send(&w, app_req("POST", &uri, auth.clone(), json!({"access_token": t2}))).await.status, StatusCode::NOT_FOUND);

    // Deprecated and removed endpoints.
    let r = send(&w, app_req("DELETE", &format!("/applications/{OAPP}/tokens"), auth.clone(), json!({}))).await;
    assert_eq!(r.status, StatusCode::GONE);
    assert_eq!(r.json()["message"], "Gone via the API. You can still revoke all tokens via the settings page for this application.");
    let r = send(&w, app_req("GET", &format!("/applications/{OAPP}/tokens/{t2}"), auth.clone(), json!({}))).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);

    // Scoped tokens are for GitVault Apps only.
    let r = send(&w, app_req("POST", &format!("/applications/{OAPP}/token/scoped"), auth, json!({"access_token": t2}))).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(r.json()["message"], "This endpoint is only available for GitVault Apps");
}

#[tokio::test]
async fn scoped_token_for_github_app() {
    let w = world();
    let code = authorize_code(&w, GHAPP, "").await;
    let r = send(&w, form_post("/login/oauth/access_token", &format!("client_id={GHAPP}&client_secret={}&code={code}", w.gh_secret))).await;
    let token = r.form()["access_token"].clone();
    assert!(token.starts_with("ghu_"));
    let auth = Some(basic(GHAPP, &w.gh_secret));
    let uri = format!("/applications/{GHAPP}/token/scoped");
    let r = send(&w, app_req("POST", &uri, auth.clone(), json!({"access_token": token, "target": "nobody"}))).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    let r = send(&w, app_req("POST", &uri, auth.clone(), json!({"access_token": token, "target": "acme", "permissions": {"issues": "fly"}}))).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    let r = send(&w, app_req("POST", &uri, auth.clone(), json!({"access_token": token, "target": "acme", "repositories": ["rails"]}))).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text);
    let v = r.json();
    let scoped = v["token"].as_str().unwrap().to_owned();
    assert!(scoped.starts_with("ghu_"));
    assert_eq!(v["installation"]["repository_selection"], "selected");
    assert_eq!(w.b.installations.lock().unwrap()[0].2, Some(vec![77]));
    // A scoped token cannot create another.
    let r = send(&w, app_req("POST", &uri, auth, json!({"access_token": scoped, "target_id": 50}))).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    assert_eq!(r.json()["message"], "A scoped token cannot create another scoped token.");
}

#[test]
fn oauth_routes() {
    assert!(is_oauth_route("/login/oauth/access_token"));
    assert!(is_oauth_route("/applications/abc/token"));
    assert!(!is_oauth_route("/user"));
}
