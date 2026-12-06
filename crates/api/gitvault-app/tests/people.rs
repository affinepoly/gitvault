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
async fn meta_is_mounted_without_markdown() {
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
    // Held back: the renderer is not served.
    for path in ["/markdown", "/markdown/raw"] {
        let r = w.send("POST", path, Some(json!({"text": "# hi"}))).await;
        assert_eq!(r.status, StatusCode::NOT_FOUND, "{path}: {}", r.raw);
    }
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
