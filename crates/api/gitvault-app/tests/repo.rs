//! The repository group (`mount::repo`): one request per mounted crate
//! through the public `/repos/{owner}/{repo}/...` URLs, and the cross-crate
//! wiring (release assets, protection on contents writes), and the token
//! rules of repository and organization webhooks.

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt;

use common::*;
use gitvault_auth::format::TokenKind;
use gitvault_auth::token::{FineGrantedAccess, Grant, PermissionLevel, RepositorySelection, StoredToken, Target, TokenAccess};
use gitvault_auth::TokenStore;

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
    let headers = res.headers().clone();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let raw = String::from_utf8_lossy(&bytes).into_owned();
    let body = serde_json::from_str(&raw).unwrap_or(Value::Null);
    Res { status, body, raw, headers }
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

/// Repository administration: topics, keys, invitations, stars, forks
/// (create-fork and transfer: `tests/fork_transfer.rs`).
#[tokio::test]
async fn repo_admin_topics_stars_and_admin_routes() {
    let w = world_with(|full| full.core.accounts.insert(gitvault_repos::model::Account::user(2, "hubot")));
    let r = w.send("GET", "/repos/octo/hello/topics", None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(r.body, json!({"names": []}));
    let r = w.send("PUT", "/repos/octo/hello/topics", Some(json!({"names": ["rust"]}))).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    let r = w.send("GET", "/repos/octo/hello/keys", None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(r.body, json!([]));

    // add-collaborator (PUT; GET on the same path is accounts') invites.
    let r = w.send("PUT", "/repos/octo/hello/collaborators/hubot", Some(json!({"permission": "push"}))).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
    let r = w.send("GET", "/repos/octo/hello/invitations", None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(r.body.as_array().map(Vec::len), Some(1), "{}", r.raw);

    let r = w.send("PUT", "/user/starred/octo/hello", None).await;
    assert_eq!(r.status, StatusCode::NO_CONTENT, "{}", r.raw);
    let r = w.send("GET", "/user/starred/octo/hello", None).await;
    assert_eq!(r.status, StatusCode::NO_CONTENT, "{}", r.raw);
    let r = w.send("GET", "/repos/octo/hello/stargazers", None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(r.body.as_array().map(Vec::len), Some(1), "{}", r.raw);

    let r = w.send("GET", "/repos/octo/hello/forks", None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    // octo's own repository is its own fork.
    let r = w.send("POST", "/repos/octo/hello/forks", Some(json!({}))).await;
    assert_eq!(r.status, StatusCode::ACCEPTED, "{}", r.raw);
    let r = w.send("POST", "/repos/octo/hello/transfer", Some(json!({"new_owner": "x"}))).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.raw);
}

/// Dependency graph: SBOM export and review over the repository's git.
#[tokio::test]
async fn dependency_graph_sbom_and_compare() {
    let w = world();
    let r = w.send("GET", "/repos/octo/hello/dependency-graph/sbom", None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert!(r.body["sbom"].is_object(), "{}", r.raw);
    let r = w.send("GET", "/repos/octo/hello/dependency-graph/compare/main...feature", None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(r.body, json!([]));
    let r = w.send("GET", "/repos/octo/hello/dependency-graph/compare/main...nope", None).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST, "{}", r.raw);
}

/// Packages: octo's token has no packages scope, so the legacy scope error.
#[tokio::test]
async fn packages_refuse_tokens_without_visible_scopes() {
    let w = world();
    let r = w.send("GET", "/users/octo/packages?package_type=npm", None).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "{}", r.raw);
    assert_eq!(r.body["message"], "You need at least read:packages scope to list packages.");
    let r = w.send_as("GET", "/user/packages?package_type=npm", None, None).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED, "{}", r.raw);
}

/// Migrations: exports are mounted (a user export needs `repo` and `user`,
/// `roles.rb:2021`); source imports are not.
#[tokio::test]
async fn migrations_exports_only() {
    let w = world();
    let r = w.send("GET", "/user/migrations", None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    let t = classic_token(&w, 2, OCTO, &["repo"]);
    let r = w.send_as("GET", "/user/migrations", Some(&t), None).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "{}", r.raw);
    assert_eq!(r.body["message"], gitvault_api_migrations::FORBIDDEN_MESSAGE);
    let r = w.send_as("GET", "/user/migrations", None, None).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED, "{}", r.raw);
    let r = w.send("GET", "/repos/octo/hello/import", None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND, "{}", r.raw);
    assert_eq!(r.body["message"], "Not Found");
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
    let gitvault_app::mount::repo::release_assets::AppBlobs::Memory(blobs) = &w.full.repo.release_assets.blobs else {
        panic!("asset content is in memory")
    };
    assert_eq!(blobs.len(), 1);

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
    assert!(blobs.is_empty());
}

// ------------------------------------------------------------------ webhooks

/// Who calls: a token, or an unnarrowed session for the user.
enum Cred {
    Token(String),
    Session(u64),
    Anonymous,
}

/// A fine-grained token for `actor` on `target` with `permissions`.
fn fine_grained(full: &gitvault_app::Full, id: u64, actor: u64, target: Target, permissions: &[(&str, PermissionLevel)]) -> String {
    let t = gitvault_auth::format::generate_fine_grained();
    let grant = Grant {
        target,
        repository_selection: RepositorySelection::All,
        repository_ids: Vec::new(),
        permissions: permissions.iter().map(|(k, v)| (k.to_string(), *v)).collect(),
    };
    full.core
        .tokens
        .store()
        .insert(StoredToken {
            id,
            actor_id: actor,
            kind: TokenKind::FineGrained,
            hashed_token: t.hashed.clone(),
            token_last_eight: t.last_eight.clone(),
            access: TokenAccess::FineGrained(FineGrantedAccess { grants: vec![grant] }),
            expires_at: None,
            accessed_at: None,
            created_at: 1_600_000_000,
            app_token_expiration_enabled: false,
        })
        .unwrap();
    t.raw
}

/// A request as `cred`: tokens through the public URL and the whole
/// middleware stack; sessions (which the token authenticator cannot mint)
/// to the internal path of the assembled routes with the middleware's
/// outcome set.
async fn send_cred(w: &World, cred: &Cred, method: &str, public: &str, internal: &str, body: Option<Value>) -> Res {
    match cred {
        Cred::Token(t) => w.send_as(method, public, Some(t), body).await,
        Cred::Anonymous => w.send_as(method, public, None, body).await,
        Cred::Session(uid) => {
            let mut req = Request::builder().method(method).uri(internal).header("content-type", "application/json");
            req = req.extension(gitvault_api::auth::AuthOutcome {
                principal: gitvault_core::auth::Principal::actor(*uid),
                token: None,
            });
            let body = body.map_or(Body::empty(), |b| Body::from(b.to_string()));
            let res = gitvault_app::routes::routes(w.full.clone()).oneshot(req.body(body).unwrap()).await.unwrap();
            let status = res.status();
            let headers = res.headers().clone();
            let bytes = res.into_body().collect().await.unwrap().to_bytes();
            let raw = String::from_utf8_lossy(&bytes).into_owned();
            let body = serde_json::from_str(&raw).unwrap_or(Value::Null);
            Res { status, body, raw, headers }
        }
    }
}

/// One row: `cred` reads a hook, creates one and deletes the first, with
/// the statuses expected (`P` is 403 with the personal access token
/// message).
struct HookRow {
    label: &'static str,
    cred: Cred,
    get: u16,
    create: u16,
    delete: u16,
}

const P: u16 = 1403;

/// Runs each row on a fresh hook made by octo's `repo` token (or session for
/// organizations), checking the hook is gone only when the delete passed.
async fn run_hook_rows(w: &World, public: &str, internal: &str, owner: &Cred, create_body: Value, rows: Vec<HookRow>) {
    let mut failures = Vec::new();
    for (n, row) in rows.into_iter().enumerate() {
        let mut body = create_body.clone();
        body["config"]["url"] = json!(format!("https://example.com/owner/{n}"));
        let r = send_cred(w, owner, "POST", public, internal, Some(body)).await;
        assert_eq!(r.status, StatusCode::CREATED, "{}: {}", row.label, r.raw);
        let id = r.body["id"].as_u64().unwrap();
        let (p1, i1) = (format!("{public}/{id}"), format!("{internal}/{id}"));
        let mut body = create_body.clone();
        body["config"]["url"] = json!(format!("https://example.com/row/{n}"));
        let steps = [
            ("GET", p1.clone(), i1.clone(), None, row.get),
            ("POST", public.to_owned(), internal.to_owned(), Some(body), row.create),
            ("DELETE", p1.clone(), i1.clone(), None, row.delete),
        ];
        for (method, p, i, body, want) in steps {
            let r = send_cred(w, &row.cred, method, &p, &i, body).await;
            let (want_status, want_message) = if want == P {
                (403, Some("Resource not accessible by personal access token"))
            } else {
                (want, None)
            };
            let message_ok = want_message.is_none_or(|m| r.body["message"] == m);
            if r.status.as_u16() != want_status || !message_ok {
                failures.push(format!("{} {method} {p}: {} (want {want}) {}", row.label, r.status.as_u16(), r.raw));
            }
        }
        // Clean up whatever is left, as the owner.
        let r = send_cred(w, owner, "GET", public, internal, None).await;
        for h in r.body.as_array().cloned().unwrap_or_default() {
            let id = h["id"].as_u64().unwrap();
            let r = send_cred(w, owner, "DELETE", &format!("{public}/{id}"), &format!("{internal}/{id}"), None).await;
            assert_eq!(r.status, StatusCode::NO_CONTENT, "{}: {}", row.label, r.raw);
        }
    }
    assert!(failures.is_empty(), "hook access failures:\n{}", failures.join("\n"));
}

fn row(label: &'static str, cred: Cred, get: u16, create: u16, delete: u16) -> HookRow {
    HookRow { label, cred, get, create, delete }
}

/// Repository hooks (`hooks_access.rb`): `repo_admin` (a classic `repo` or,
/// on a public repository, `public_repo` token of an admin) or the hook
/// role of the ability: `read:repo_hook` reads (and tests), `write:repo_hook`
/// also creates and updates, `admin:repo_hook` also deletes; fine-grained
/// tokens need `repository_hooks` (read, write). The user must be an admin.
#[tokio::test]
async fn repository_hooks_token_rules() {
    use gitvault_authz::{RepoRole, RoleRef};
    use Cred::*;
    let mut t = Vec::new();
    let w = world_with(|full| {
        full.core.accounts.insert(gitvault_repos::model::Account::user(2, "hubot"));
        full.core.abilities.grant_user(2, gitvault_core::ids::RepoId::new(REPO).unwrap(), RoleRef::Preset(RepoRole::Write));
        let user = Target::User(OCTO);
        t.push(fine_grained(full, 20, OCTO, user, &[("repository_hooks", PermissionLevel::Read)]));
        t.push(fine_grained(full, 21, OCTO, user, &[("repository_hooks", PermissionLevel::Write)]));
        t.push(fine_grained(full, 22, OCTO, user, &[("contents", PermissionLevel::Write)]));
    });
    let classic = |id, uid, scopes: &[&str]| Token(classic_token(&w, id, uid, scopes));
    let rows = vec![
        row("classic repo", classic(10, OCTO, &["repo"]), 200, 201, 204),
        row("classic public_repo (public repository)", classic(11, OCTO, &["public_repo"]), 200, 201, 204),
        row("classic read:repo_hook", classic(12, OCTO, &["read:repo_hook"]), 200, P, P),
        row("classic write:repo_hook", classic(13, OCTO, &["write:repo_hook"]), 200, 201, P),
        row("classic admin:repo_hook", classic(14, OCTO, &["admin:repo_hook"]), 200, 201, 204),
        row("classic gist", classic(15, OCTO, &["gist"]), P, P, P),
        row("classic admin:repo_hook, write collaborator", classic(16, 2, &["admin:repo_hook"]), 404, 404, 404),
        row("fine-grained repository_hooks: read", Token(t[0].clone()), 200, P, P),
        row("fine-grained repository_hooks: write", Token(t[1].clone()), 200, 201, 204),
        row("fine-grained contents: write", Token(t[2].clone()), P, P, P),
        row("session, admin", Session(OCTO), 200, 201, 204),
        row("session, write collaborator", Session(2), 404, 404, 404),
        row("anonymous", Anonymous, 404, 404, 404),
    ];
    let owner = Token(w.token.clone());
    run_hook_rows(&w, "/repos/octo/hello/hooks", "/repositories/1/hooks", &owner, json!({"config": {}}), rows).await;
}

/// Organization hooks (`org_hook_reader` / `org_hook_writer`): classic
/// tokens need `admin:org_hook` (without it the organization is hidden: a
/// 404); fine-grained tokens `organization_hooks` read for the reads, write
/// for the rest; people must own the organization.
#[tokio::test]
async fn organization_hooks_token_rules() {
    use gitvault_orgs::{MemberRole, OrgId, OrgStore, Organization, UserId};
    use Cred::*;
    let mut t = Vec::new();
    let w = world_with(|full| {
        full.core.accounts.insert(gitvault_repos::model::Account::org(2, "acme"));
        full.core.accounts.insert(gitvault_repos::model::Account::user(3, "hubot"));
        let mut acme = Organization::new(OrgId(2), "acme", UserId(OCTO));
        acme.add_member(UserId(3), MemberRole::Member).unwrap();
        now_ready(full.core.orgs.create_org(&acme)).unwrap();
        let org = Target::Organization(2);
        t.push(fine_grained(full, 20, OCTO, org, &[("organization_hooks", PermissionLevel::Read)]));
        t.push(fine_grained(full, 21, OCTO, org, &[("organization_hooks", PermissionLevel::Write)]));
        t.push(fine_grained(full, 22, OCTO, org, &[("members", PermissionLevel::Read)]));
        t.push(fine_grained(full, 23, 3, org, &[("organization_hooks", PermissionLevel::Write)]));
    });
    let classic = |id, uid, scopes: &[&str]| Token(classic_token(&w, id, uid, scopes));
    let rows = vec![
        row("classic admin:org_hook", classic(10, OCTO, &["admin:org_hook"]), 200, 201, 204),
        row("classic admin:org", classic(11, OCTO, &["admin:org", "repo"]), 404, 404, 404),
        row("classic admin:org_hook, member", classic(12, 3, &["admin:org_hook"]), 404, 404, 404),
        row("fine-grained organization_hooks: read", Token(t[0].clone()), 200, P, P),
        row("fine-grained organization_hooks: write", Token(t[1].clone()), 200, 201, 204),
        row("fine-grained members: read", Token(t[2].clone()), P, P, P),
        row("fine-grained organization_hooks: write, member", Token(t[3].clone()), 404, 404, 404),
        row("session, owner", Session(OCTO), 200, 201, 204),
        row("session, member", Session(3), 404, 404, 404),
        row("anonymous", Anonymous, 404, 404, 404),
    ];
    let body = json!({"name": "web", "config": {}});
    run_hook_rows(&w, "/orgs/acme/hooks", "/organizations/2/hooks", &Session(OCTO), body, rows).await;
}

fn now_ready<F: std::future::Future>(f: F) -> F::Output {
    use std::task::{Context, Poll, Waker};
    match std::pin::pin!(f).as_mut().poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(v) => v,
        Poll::Pending => unreachable!("in-memory stores are always ready"),
    }
}

/// The Actions credential rules (`actions_reader` / `actions_writer`,
/// `repo_actions_secrets_*`, `repo_actions_variables_*`, roles.rb:3575-3632,
/// 4016-4042, 4274-4300) through the mounted crate, on a public and a
/// private `octo/hello`: workflows by `actions` (reads open on a public
/// repository), secrets by `secrets` and variables by `actions_variables`;
/// classic tokens need `repo` for secrets and variables, never
/// `public_repo`.
#[tokio::test]
async fn actions_credentials_follow_the_legacy_rules() {
    use gitvault_actions::workflow::{Workflow, WorkflowState};
    use gitvault_api_actions::ports::WorkflowRow;
    use gitvault_auth::token::PermissionLevel::{Read, Write};
    use std::collections::HashMap;

    const PAT: &str = "Resource not accessible by personal access token";
    const ADMIN: &str = "Must have admin rights to Repository.";
    const SECRETS_R: &str = "You must have repository read permissions or have the repository secrets fine-grained permission.";
    const SECRETS_W: &str = "You must have repository write permissions or have the repository secrets fine-grained permission.";
    const VARS_R: &str = "You must have repository read permissions or have the repository variables fine-grained permission.";
    const VARS_W: &str = "You must have repository write permissions or have the repository variables fine-grained permission.";

    #[derive(Clone, Copy, Debug)]
    enum Probe {
        ActionsRead,
        ActionsWrite,
        SecretsRead,
        SecretsWrite,
        VarsRead,
        VarsWrite,
    }
    use Probe::*;

    // (token, probe, public answer, private answer): `Ok` is the success
    // status, `Err((status, message))` a denial.
    type Want = Result<u16, (u16, &'static str)>;
    const NF: Want = Err((404, "Not Found"));
    #[rustfmt::skip]
    let table: Vec<(&str, Probe, Want, Want)> = vec![
        ("repo", ActionsRead, Ok(200), Ok(200)),
        ("repo", ActionsWrite, Ok(204), Ok(204)),
        ("repo", SecretsRead, Ok(200), Ok(200)),
        ("repo", SecretsWrite, Ok(201), Ok(201)),
        ("repo", VarsRead, Ok(200), Ok(200)),
        ("repo", VarsWrite, Ok(201), Ok(201)),
        // `public_repo` reaches workflows on a public repository, never
        // secrets or variables.
        ("public_repo", ActionsRead, Ok(200), NF),
        ("public_repo", ActionsWrite, Ok(204), NF),
        ("public_repo", SecretsRead, Err((403, SECRETS_R)), NF),
        ("public_repo", SecretsWrite, Err((403, SECRETS_W)), NF),
        ("public_repo", VarsRead, Err((403, VARS_R)), NF),
        ("public_repo", VarsWrite, Err((403, VARS_W)), NF),
        ("no scopes", ActionsRead, Ok(200), NF),
        ("no scopes", ActionsWrite, Err((403, ADMIN)), NF),
        ("no scopes", SecretsRead, Err((403, SECRETS_R)), NF),
        ("anonymous", ActionsRead, Ok(200), NF),
        ("anonymous", ActionsWrite, Err((403, ADMIN)), NF),
        ("anonymous", SecretsRead, Err((403, SECRETS_R)), NF),
        ("anonymous", VarsRead, Err((403, VARS_R)), NF),
        // Fine-grained: the resource's own permission.
        ("fg actions:read", ActionsRead, Ok(200), Ok(200)),
        ("fg actions:read", ActionsWrite, Err((403, PAT)), Err((403, PAT))),
        ("fg actions:read", SecretsRead, Err((403, PAT)), Err((403, PAT))),
        ("fg actions:write", ActionsWrite, Ok(204), Ok(204)),
        ("fg actions:write", VarsRead, Err((403, PAT)), Err((403, PAT))),
        ("fg secrets:read", ActionsRead, Ok(200), Err((403, PAT))),
        ("fg secrets:read", SecretsRead, Ok(200), Ok(200)),
        ("fg secrets:read", SecretsWrite, Err((403, PAT)), Err((403, PAT))),
        ("fg secrets:read", VarsRead, Err((403, PAT)), Err((403, PAT))),
        ("fg secrets:write", SecretsWrite, Ok(201), Ok(201)),
        ("fg secrets:write", VarsWrite, Err((403, PAT)), Err((403, PAT))),
        ("fg variables:read", VarsRead, Ok(200), Ok(200)),
        ("fg variables:read", VarsWrite, Err((403, PAT)), Err((403, PAT))),
        ("fg variables:write", VarsWrite, Ok(201), Ok(201)),
        ("fg variables:write", SecretsRead, Err((403, PAT)), Err((403, PAT))),
        // `contents: write` is not `actions`, `secrets` or `actions_variables`.
        ("fg contents:write", ActionsRead, Ok(200), Err((403, PAT))),
        ("fg contents:write", ActionsWrite, Err((403, PAT)), Err((403, PAT))),
        ("fg contents:write", SecretsRead, Err((403, PAT)), Err((403, PAT))),
        ("fg contents:write", VarsWrite, Err((403, PAT)), Err((403, PAT))),
    ];

    for public in [true, false] {
        let mut tokens: HashMap<&str, String> = HashMap::new();
        let w = world_with(|full| {
            use gitvault_repos::store::RepoStore;
            if !public {
                let id = gitvault_core::ids::RepoId::new(REPO).unwrap();
                let mut repo = now_ready(full.core.repos.get(id)).unwrap().unwrap();
                repo.visibility = gitvault_repos::model::Visibility::Private;
                full.core.repos.put(repo);
            }
            // The engine knows the repository's workflows (found in git);
            // the API's store keeps their enabled state.
            use gitvault_actions_engine::store::EngineStore;
            let known = gitvault_actions_engine::model::WorkflowRecord {
                id: 50,
                repository_id: REPO,
                path: ".gitvault/workflows/ci.yml".into(),
                name: "CI".into(),
                created_at: 1_600_000_000,
                updated_at: 1_600_000_000,
            };
            now_ready(full.repo.actions.engine.store().upsert_workflow(known)).unwrap();
            full.repo.actions.store.add_workflow(WorkflowRow {
                workflow: Workflow {
                    id: 50,
                    repository_id: REPO,
                    path: ".gitvault/workflows/ci.yml".into(),
                    name: "CI".into(),
                    state: WorkflowState::Active,
                    imposer_repository_id: 0,
                    present_in_default_branch: true,
                    enabled_at: None,
                    disabled_at: None,
                },
                created_at: 1_600_000_000,
                updated_at: 1_600_000_000,
            });
            let fg = |id, perm: &str, level| fine_grained_token_in(full, id, OCTO, gitvault_auth::token::Target::User(OCTO), None, &[(perm, level)]);
            tokens.insert("fg actions:read", fg(10, "actions", Read));
            tokens.insert("fg actions:write", fg(11, "actions", Write));
            tokens.insert("fg secrets:read", fg(12, "secrets", Read));
            tokens.insert("fg secrets:write", fg(13, "secrets", Write));
            tokens.insert("fg variables:read", fg(14, "actions_variables", Read));
            tokens.insert("fg variables:write", fg(15, "actions_variables", Write));
            tokens.insert("fg contents:write", fg(16, "contents", Write));
        });
        tokens.insert("repo", w.token.clone());
        tokens.insert("public_repo", classic_token(&w, 20, OCTO, &["public_repo"]));
        tokens.insert("no scopes", classic_token(&w, 21, OCTO, &[]));
        let key = w.send("GET", "/repos/octo/hello/actions/secrets/public-key", None).await;
        assert_eq!(key.status, StatusCode::OK, "{}", key.raw);
        let key_id = key.body["key_id"].as_str().unwrap().to_owned();

        let mut failures = Vec::new();
        for (i, (who, probe, on_public, on_private)) in table.iter().enumerate() {
            let want = if public { on_public } else { on_private };
            let base = "/repos/octo/hello/actions";
            let (method, uri, body) = match probe {
                ActionsRead => ("GET", format!("{base}/workflows"), None),
                ActionsWrite => ("PUT", format!("{base}/workflows/50/enable"), None),
                SecretsRead => ("GET", format!("{base}/secrets"), None),
                SecretsWrite => (
                    "PUT",
                    format!("{base}/secrets/S_{i}"),
                    Some(json!({"encrypted_value": "c2VhbGVk", "key_id": key_id})),
                ),
                VarsRead => ("GET", format!("{base}/variables"), None),
                VarsWrite => ("POST", format!("{base}/variables"), Some(json!({"name": format!("V_{i}"), "value": "x"}))),
            };
            let token = (*who != "anonymous").then(|| tokens[who].clone());
            let r = w.send_as(method, &uri, token.as_deref(), body).await;
            let got = if r.status.is_success() {
                Ok(r.status.as_u16())
            } else {
                Err((r.status.as_u16(), r.body["message"].as_str().unwrap_or("").to_owned()))
            };
            let want_owned = want.map_err(|(s, m)| (s, m.to_owned()));
            if got != want_owned {
                failures.push(format!("public={public} {who} {probe:?}: got {got:?}, want {want_owned:?}"));
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }
}

/// Secret values are stored as received and never returned; the public key
/// is per repository.
#[tokio::test]
async fn actions_secrets_are_write_only() {
    use gitvault_actions::ports::CredentialKind;
    use gitvault_actions::secrets::{base64_strict_decode, unembed, SecretOwner};

    let w = world();
    let key = w.send("GET", "/repos/octo/hello/actions/secrets/public-key", None).await;
    assert_eq!(key.status, StatusCode::OK, "{}", key.raw);
    let key_id = key.body["key_id"].as_str().unwrap().to_owned();
    assert_ne!(key_id, "1");
    assert_eq!(base64_strict_decode(key.body["key"].as_str().unwrap()).unwrap().len(), 32);
    let again = w.send("GET", "/repos/octo/hello/actions/secrets/public-key", None).await;
    assert_eq!(again.body, key.body);

    let body = json!({"encrypted_value": "c2VhbGVkIGJveA==", "key_id": key_id});
    let r = w.send("PUT", "/repos/octo/hello/actions/secrets/DEPLOY", Some(body)).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
    let stale = json!({"encrypted_value": "c2VhbGVkIGJveA==", "key_id": "1"});
    let r = w.send("PUT", "/repos/octo/hello/actions/secrets/DEPLOY", Some(stale)).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.raw);

    let raw = w
        .full
        .repo
        .actions
        .credentials
        .raw_value(CredentialKind::Secret, SecretOwner::Repository(REPO), "DEPLOY")
        .unwrap();
    let packed = base64_strict_decode(&raw).unwrap();
    assert_eq!(unembed(key_id.parse().unwrap(), &packed).unwrap(), b"sealed box");

    for uri in ["/repos/octo/hello/actions/secrets", "/repos/octo/hello/actions/secrets/DEPLOY"] {
        let r = w.send("GET", uri, None).await;
        assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
        assert!(!r.raw.contains("value") && !r.raw.contains("c2VhbGVk"), "{}", r.raw);
    }
    // An unknown environment, workflow or run is a 404.
    for (method, uri) in [
        ("GET", "/repos/octo/hello/environments/prod/secrets"),
        ("POST", "/repos/octo/hello/actions/workflows/1/dispatches"),
        ("POST", "/repos/octo/hello/actions/runs/1/rerun"),
        ("GET", "/repos/octo/hello/actions/runs/1/logs"),
    ] {
        let r = w.send(method, uri, None).await;
        assert!(matches!(r.status.as_u16(), 404 | 405), "{method} {uri}: {} {}", r.status, r.raw);
    }
}
