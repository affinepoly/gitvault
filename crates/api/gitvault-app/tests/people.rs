//! The people group (accounts, apps, oauth, keys, meta, billing, audit,
//! moderation, gists, sso, scim) through public URLs.

mod common;

use axum::http::StatusCode;
use serde_json::json;

use common::*;
use gitvault_repos::model::Account;

/// octo's `simple_user_hash`, as accounts renders it.
fn octo_simple() -> serde_json::Value {
    json!({
        "login": "octo",
        "id": 1,
        "node_id": "U_kgAB",
        "avatar_url": "https://avatars.gitvault.test/u/1?v=4",
        "gravatar_id": "",
        "url": format!("{API}/users/octo"),
        "html_url": "https://gitvault.test/octo",
        "followers_url": format!("{API}/users/octo/followers"),
        "following_url": format!("{API}/users/octo/following{{/other_user}}"),
        "gists_url": format!("{API}/users/octo/gists{{/gist_id}}"),
        "starred_url": format!("{API}/users/octo/starred{{/owner}}{{/repo}}"),
        "subscriptions_url": format!("{API}/users/octo/subscriptions"),
        "organizations_url": format!("{API}/users/octo/orgs"),
        "repos_url": format!("{API}/users/octo/repos"),
        "events_url": format!("{API}/users/octo/events{{/privacy}}"),
        "received_events_url": format!("{API}/users/octo/received_events"),
        "type": "User",
        "user_view_type": "public",
        "site_admin": false,
    })
}

/// The `simple_user_hash` keys of a user body.
fn simple_part(body: &serde_json::Value) -> serde_json::Value {
    let keys = octo_simple();
    let keys = keys.as_object().unwrap();
    serde_json::Value::Object(
        body.as_object().unwrap().iter().filter(|(k, _)| keys.contains_key(*k)).map(|(k, v)| (k.clone(), v.clone())).collect(),
    )
}

#[tokio::test]
async fn simple_user_json_renders_core_accounts() {
    let w = world();
    assert_eq!(gitvault_app::mount::people::simple_user_json(&w.full, OCTO), octo_simple());
    assert_eq!(gitvault_app::mount::people::simple_user_json(&w.full, 999), serde_json::Value::Null);
}

#[tokio::test]
async fn accounts_get_user_and_users_login() {
    let w = world_with(|full| full.core.accounts.insert(Account::org(2, "acme")));
    let r = w.send("GET", "/user", None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(simple_part(&r.body), octo_simple());
    assert_eq!(r.body["name"], json!(null));

    let r = w.send("GET", "/users/octo", None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(simple_part(&r.body), octo_simple());
    // Anonymous callers see the same account.
    let r = w.send_as("GET", "/users/OCTO", None, None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(r.body["login"], "octo");

    let r = w.send("GET", "/users/ghost", None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    let r = w.send_as("GET", "/user", None, None).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED, "{}", r.raw);
}

/// A classic token for `actor` with `scopes`, in the core token store.
fn classic_token(w: &World, id: u64, actor: u64, scopes: &[&str]) -> String {
    use gitvault_auth::format::{generate_oauth, TokenKind};
    use gitvault_auth::token::{StoredToken, TokenAccess};
    use gitvault_auth::TokenStore;
    let t = generate_oauth(TokenKind::ClassicPat);
    w.full
        .core
        .tokens
        .store()
        .insert(StoredToken {
            id,
            actor_id: actor,
            kind: TokenKind::ClassicPat,
            hashed_token: t.hashed.clone(),
            token_last_eight: t.last_eight.clone(),
            access: TokenAccess::Scopes(scopes.iter().map(|s| s.to_string()).collect()),
            expires_at: None,
            accessed_at: None,
            created_at: 1_600_000_000,
            app_token_expiration_enabled: false,
        })
        .unwrap();
    t.raw
}

/// Polls an in-memory (always ready) future.
fn now_ready<F: std::future::Future>(f: F) -> F::Output {
    use std::task::{Context, Poll, Waker};
    match std::pin::pin!(f).as_mut().poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(v) => v,
        Poll::Pending => unreachable!("in-memory stores are always ready"),
    }
}

/// Organization `acme` (id 2) owned by octo, in the core accounts and the
/// core org store.
fn seed_acme(full: &gitvault_app::Full) {
    use gitvault_orgs::{OrgId, OrgStore, Organization, UserId};
    full.core.accounts.insert(Account::org(2, "acme"));
    full.core.accounts.insert(Account::user(3, "hubot"));
    now_ready(full.core.orgs.create_org(&Organization::new(OrgId(2), "acme", UserId(OCTO)))).unwrap();
}

#[tokio::test]
async fn accounts_orgs_and_collaborators() {
    use gitvault_authz::{RepoRole, RoleRef};
    let w = world_with(|full| {
        seed_acme(full);
        let repo = gitvault_core::ids::RepoId::new(REPO).unwrap();
        full.core.abilities.grant_user(3, repo, RoleRef::Preset(RepoRole::Write));
    });
    let r = w.send("GET", "/orgs/acme", None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!((r.body["login"].clone(), r.body["id"].clone()), (json!("acme"), json!(2)));
    // A token cannot show `read:org` to accounts yet (the crate fails
    // closed), so the caller is not a member here: the public-members
    // redirect.
    let r = w.send("GET", "/orgs/acme/members/octo", None).await;
    assert_eq!(r.status, StatusCode::FOUND, "{}", r.raw);
    let r = w.send("GET", "/orgs/nope", None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    // The core grants: hubot is a direct collaborator, the owner has no
    // grant row in this seed.
    let r = w.send("GET", "/repos/octo/hello/collaborators/hubot", None).await;
    assert_eq!(r.status, StatusCode::NO_CONTENT, "{}", r.raw);
    let r = w.send("GET", "/repos/octo/hello/collaborators/octo", None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND, "{}", r.raw);
    let r = w.send("GET", "/repos/octo/hello/collaborators/hubot/permission", None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(r.body["permission"], "write");
    assert_eq!(r.body["user"]["login"], "hubot");
}

#[tokio::test]
async fn meta_is_mounted() {
    let w = world();
    let r = w.send_as("GET", "/zen", None, None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert!(!r.raw.is_empty());
    let r = w.send_as("GET", "/versions", None, None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(r.body, json!(["2026-03-10", "2022-11-28"]));
    let r = w.send("GET", "/rate_limit", None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert!(r.body["resources"]["core"]["limit"].is_number(), "{}", r.raw);
    let r = w.send_as("GET", "/licenses/mit", None, None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(r.body["spdx_id"], "MIT");
    let r = w.send_as("GET", "/", None, None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    // The renderer: user ids are prefixed, scripts dropped, and mentions
    // and issue references stay text (no lookups).
    let text = "# hi\n\n<a name=\"x\" id=\"y\">a</a><script>alert(1)</script> @octo #1";
    let r = w.send("POST", "/markdown", Some(json!({"text": text, "mode": "gfm", "context": "octo/hello"}))).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(
        r.raw,
        "<h1>hi</h1>\n<p><a name=\"user-content-x\" id=\"user-content-y\">a</a>&lt;script&gt;alert(1)&lt;/script&gt; @octo #1</p>",
    );
    let req = axum::http::Request::builder()
        .method("POST")
        .uri("/markdown/raw")
        .header("x-client-ip", "10.0.0.1")
        .header("content-type", "text/plain")
        .body(axum::body::Body::from("**b**"))
        .unwrap();
    let res = tower::ServiceExt::oneshot(w.app.clone(), req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let bytes = http_body_util::BodyExt::collect(res.into_body()).await.unwrap().to_bytes();
    assert!(String::from_utf8_lossy(&bytes).contains("<strong>b</strong>"));
}

#[tokio::test]
async fn audit_log_is_mounted() {
    let w = world_with(seed_acme);
    // Not on the enterprise plan: no audit log API.
    let r = w.send("GET", "/orgs/acme/audit-log", None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND, "{}", r.raw);
    w.full.people.audit.enterprise_plan_orgs.lock().unwrap().insert(2);
    // octo owns acme, but a token cannot show `read:audit_log` to the core
    // grant port: the crate refuses narrowing credentials.
    let r = w.send("GET", "/orgs/acme/audit-log", None).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "{}", r.raw);
    // `forbid: true`: anonymous callers get the 403 as well.
    let r = w.send_as("GET", "/orgs/acme/audit-log", None, None).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "{}", r.raw);
}

#[tokio::test]
async fn sso_and_scim_are_mounted() {
    let w = world_with(seed_acme);
    // octo owns acme, but a token cannot carry organization administration
    // to the account grant policy: the credential's 403.
    let r = w.send("GET", "/orgs/acme/credential-authorizations", None).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "{}", r.raw);
    assert_eq!(r.body["message"], "Resource not accessible by personal access token");
    let r = w.send_as("GET", "/orgs/acme/credential-authorizations", None, None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND, "{}", r.raw);
    // No SAML provider on acme.
    let r = w.send("GET", "/scim/v2/organizations/acme/Users", None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND, "{}", r.raw);
    let r = w.send("GET", "/scim/v2/organizations/nope/Users", None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND, "{}", r.raw);

    // With SAML on acme (sso's stores), scim reaches the access decision:
    // the token cannot carry organization SCIM permissions.
    use gitvault_sso::provider::SamlProvider;
    use gitvault_sso::store::{OrgFacts, SsoStore};
    use gitvault_sso::{OrgId, ProviderId, ProviderTarget};
    let sso = &w.full.people.sso;
    sso.facts.set_org(OrgId(2), OrgFacts { business_plus: true, soft_deleted: false });
    let provider = SamlProvider::new(ProviderId(1), ProviderTarget::Org(OrgId(2)), "https://idp.test/sso", "cert", 0);
    now_ready(sso.sso.save_provider(provider)).unwrap();
    let r = w.send("GET", "/scim/v2/organizations/acme/Users", None).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "{}", r.raw);
}

#[tokio::test]
async fn moderation_is_mounted() {
    let w = world_with(seed_acme);
    // Narrowing credentials cannot show the `user` scope: refused.
    let r = w.send("GET", "/user/blocks", None).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "{}", r.raw);
    let r = w.send_as("GET", "/user/blocks", None, None).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED, "{}", r.raw);
    let r = w.send("GET", "/orgs/acme/blocks", None).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "{}", r.raw);
    // The core AdminRepo decision: octo administers octo/hello, and a classic
    // `repo` token passes `oauth_allows_access?` (roles.rb:634-642).
    let r = w.send("GET", "/repos/octo/hello/interaction-limits", None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(r.body, json!({}));
}

#[tokio::test]
async fn billing_is_mounted() {
    let w = world_with(seed_acme);
    // Account abilities need a non-narrowing credential (tokens cannot show
    // `admin:org` / `user` to the core grant port); a denial is a 404.
    let r = w.send("GET", "/orgs/acme/settings/billing/actions", None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND, "{}", r.raw);
    let r = w.send("GET", "/users/octo/settings/billing/usage", None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND, "{}", r.raw);
    let r = w.send("GET", "/orgs/acme/settings/billing/budgets", None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND, "{}", r.raw);
    let r = w.send_as("GET", "/orgs/acme/settings/billing/budgets", None, None).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED, "{}", r.raw);

    // The authorizer itself: owners with a non-narrowing credential.
    use gitvault_api_billing::{BillingAction as A, BillingAuthorizer, BillingBackend, BillingResource as R};
    use gitvault_core::auth::{Decision, Principal};
    let authz = <gitvault_app::Full as BillingBackend>::authz(&w.full);
    assert_eq!(authz.decide(&Principal::actor(OCTO), A::ManageOrgBilling, R::Org(2)), Decision::Allow);
    assert_eq!(authz.decide(&Principal::actor(3), A::ViewOrgSettings, R::Org(2)), Decision::Deny);
    assert_eq!(authz.decide(&Principal::actor(OCTO), A::ReadUserPlan, R::User(OCTO)), Decision::Allow);
    assert_eq!(authz.decide(&Principal::actor(OCTO), A::ReadUserPlan, R::User(3)), Decision::Deny);
    assert_eq!(authz.decide(&Principal::actor(OCTO), A::ViewBusinessBilling, R::Enterprise(1)), Decision::Deny);
}

const ED25519: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl";

#[tokio::test]
async fn keys_are_mounted() {
    let w = world();
    // octo's seeded token has no public key scope.
    let r = w.send("GET", "/user/keys", None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND, "{}", r.raw);
    let t = classic_token(&w, 2, OCTO, &["admin:public_key", "read:gpg_key"]);
    let w = World { token: t, ..w };
    let r = w.send("GET", "/user/keys", None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(r.body, json!([]));
    // Keys need an email: the users domain's emails, shared through
    // CoreUsers.
    let r = w.send("POST", "/user/keys", Some(json!({"title": "laptop", "key": ED25519}))).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.raw);
    use gitvault_users::UserId;
    w.full.people.accounts.users.add_email(UserId(OCTO), "octo@example.com").await.unwrap();
    let r = w.send("POST", "/user/keys", Some(json!({"title": "laptop", "key": ED25519}))).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
    let id = r.body["id"].as_u64().unwrap();
    let r = w.send_as("GET", "/users/octo/keys", None, None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(r.body[0]["id"], id);
    let r = w.send("GET", "/user/gpg_keys", None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    let r = w.send_as("GET", "/user/keys", None, None).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED, "{}", r.raw);
}

#[tokio::test]
async fn gists_are_mounted() {
    let w = world();
    let r = w.send_as("GET", "/gists/public", None, None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(r.body, json!([]));
    let r = w.send("GET", "/users/octo/gists", None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(r.body, json!([]));
    let r = w.send("GET", "/gists", None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    // Narrowing credentials cannot show the `gist` scope: writes are denied
    // (`GistError::Denied`, a 404).
    let body = json!({"files": {"a.txt": {"content": "hi"}}, "public": true});
    let r = w.send("POST", "/gists", Some(body)).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND, "{}", r.raw);
    let r = w.send("GET", "/gists/0123456789abcdef0123456789abcdef", None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND, "{}", r.raw);
}

#[tokio::test]
async fn oauth_routes_authenticate_themselves() {
    let w = world();
    // The auth middleware lets these through: a bogus credential is not a
    // 401 "Bad credentials" from the middleware.
    let r = w.send_as("POST", "/applications/abc/token", Some("bogus"), Some(json!({"access_token": "x"}))).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND, "{}", r.raw);
    let r = w.send_as("POST", "/login/oauth/access_token", Some("bogus"), Some(json!({"client_id": "nope"}))).await;
    assert_ne!(r.status, StatusCode::UNAUTHORIZED, "{}", r.raw);
    assert!(r.status.is_client_error() || r.status.is_success(), "{} {}", r.status, r.raw);
    // An unmounted-looking path under the prefix is still the crate's.
    let r = w.send_as("GET", "/applications/abc/tokens/secret", None, None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND, "{}", r.raw);
    // Other routes still authenticate.
    let r = w.send_as("GET", "/user", Some("bogus"), None).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED, "{}", r.raw);
}

#[test]
fn skip_auth_and_write_exempt() {
    use axum::http::Method;
    use gitvault_app::mount::people::{skip_auth, write_exempt};
    assert!(skip_auth("/login/oauth/access_token"));
    assert!(skip_auth("/applications/abc/token"));
    assert!(skip_auth("/app"));
    assert!(skip_auth("/app/installations/3/access_tokens"));
    assert!(skip_auth("/repositories/1/installation"));
    assert!(!skip_auth("/app/7"));
    assert!(!skip_auth("/user"));
    assert!(write_exempt(&Method::POST, "/applications/abc/token"));
    assert!(!write_exempt(&Method::PATCH, "/applications/abc/token"));
    assert!(!write_exempt(&Method::POST, "/applications/abc/token/scoped"));
    assert!(write_exempt(&Method::POST, "/markdown"));
    assert!(write_exempt(&Method::POST, "/markdown/raw"));
    assert!(!write_exempt(&Method::GET, "/markdown"));
    assert!(!write_exempt(&Method::POST, "/markdown/x"));
}

/// A public app (id 7, `my-app`) owned by acme, in the apps registry.
fn seed_app(full: &gitvault_app::Full) {
    use gitvault_apps::{Account as AppAccount, AppState, Integration, IntegrationId, IntegrationVersion, Visibility};
    use gitvault_api_apps::AppDetails;
    let app = Integration {
        id: IntegrationId(7),
        client_id: "Iv1.abc".into(),
        name: "My App".into(),
        slug: "my-app".into(),
        owner: AppAccount::org(2),
        visibility: Visibility::Public,
        state: AppState::Active,
        gitvault_owned: false,
        connect_app: false,
        attribution_only: false,
        latest_version: 1,
    };
    let version = IntegrationVersion { integration_id: IntegrationId(7), number: 1, permissions: Default::default(), events: vec![] };
    full.people.apps.service.apps.put_app(app, AppDetails::default(), "unused", version);
}

#[tokio::test]
async fn apps_are_mounted() {
    let w = world_with(|full| {
        seed_acme(full);
        seed_app(full);
    });
    // JWT routes skip the token middleware: a bogus bearer is the JWT
    // extractor's refusal, not the middleware's "Bad credentials".
    let r = w.send_as("GET", "/app", Some("not-a-jwt"), None).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED, "{}", r.raw);
    assert_ne!(r.body["message"], "Bad credentials", "{}", r.raw);
    // The internal id path (the rewrite cannot resolve `/apps/{slug}` yet).
    let r = w.send_as("GET", "/app/7", None, None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(r.body["slug"], "my-app");
    assert_eq!(r.body["owner"]["login"], "acme");
    assert_eq!(r.body["owner"]["type"], "Organization");
    let r = w.send_as("GET", "/apps/my-app", None, None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND, "{}", r.raw);
    // Also a JWT route: octo's token is not an app JWT.
    let r = w.send("GET", "/repos/octo/hello/installation", None).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED, "{}", r.raw);
}
