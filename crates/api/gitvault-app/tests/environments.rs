//! Deployment environments through the assembled application:
//! `gitvault-api-environments` (environments, branch and tag policies,
//! custom protection rules) and the environment secrets and variables of
//! `gitvault-api-actions`, on the public `/repos/{owner}/{repo}/...` URLs.

mod common;

use std::collections::HashMap;

use axum::http::StatusCode;
use serde_json::{json, Value};

use common::*;
use gitvault_auth::token::PermissionLevel::{Read, Write};
use gitvault_auth::token::Target;
use gitvault_authz::{RepoRole, RoleRef};
use gitvault_core::ids::RepoId;
use gitvault_repos::model::Account;

const READER: u64 = 2;
const WRITER: u64 = 3;
const ENV: &str = "/repos/octo/hello/environments";

fn now_ready<F: std::future::Future>(f: F) -> F::Output {
    use std::task::{Context, Poll, Waker};
    match std::pin::pin!(f).as_mut().poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(v) => v,
        Poll::Pending => unreachable!("in-memory stores are always ready"),
    }
}

/// A request with a raw (possibly malformed) JSON body, as octo.
async fn raw_body(w: &World, method: &str, uri: &str, body: &str) -> Res {
    use axum::body::Body;
    use axum::http::Request;
    use http_body_util::BodyExt;
    use tower::ServiceExt;
    let req = Request::builder()
        .method(method)
        .uri(uri)
        .header("x-client-ip", "10.0.0.1")
        .header("authorization", format!("token {}", w.token))
        .header("content-type", "application/json")
        .body(Body::from(body.to_owned()))
        .unwrap();
    let res = w.app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let headers = res.headers().clone();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let raw = String::from_utf8_lossy(&bytes).into_owned();
    let body = serde_json::from_str(&raw).unwrap_or(Value::Null);
    Res { status, body, raw, headers }
}

/// The object keys of a raw JSON body, in order (top level only).
fn keys(raw: &str) -> Vec<String> {
    let v: serde_json::Map<String, Value> = serde_json::from_str(raw).unwrap();
    // serde_json's map sorts; read the order from the text instead.
    let mut out = Vec::new();
    let mut depth = 0;
    let bytes = raw.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'{' | b'[' => depth += 1,
            b'}' | b']' => depth -= 1,
            b'"' => {
                let start = i + 1;
                i += 1;
                while bytes[i] != b'"' {
                    if bytes[i] == b'\\' {
                        i += 1;
                    }
                    i += 1;
                }
                if depth == 1 && bytes.get(i + 1) == Some(&b':') {
                    out.push(raw[start..i].to_owned());
                }
            }
            _ => {}
        }
        i += 1;
    }
    assert_eq!(out.len(), v.len());
    out
}

#[tokio::test]
async fn environments_policies_and_rules() {
    let w = world();
    // Create with every built-in rule. User 99 does not exist and is
    // dropped; octo (the owner) may approve.
    let body = json!({
        "wait_timer": 30,
        "prevent_self_review": true,
        "reviewers": [{"type": "User", "id": OCTO}, {"type": "User", "id": 99}],
        "deployment_branch_policy": {"protected_branches": false, "custom_branch_policies": true}
    });
    let r = w.send("PUT", &format!("{ENV}/production"), Some(body)).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(
        keys(&r.raw),
        [
            "id",
            "node_id",
            "name",
            "url",
            "html_url",
            "created_at",
            "updated_at",
            "can_admins_bypass",
            "protection_rules",
            "deployment_branch_policy"
        ]
    );
    let env = r.body.clone();
    assert_eq!(env["name"], "production");
    assert!(env["node_id"].as_str().unwrap().starts_with("EN_"));
    assert_eq!(env["url"], format!("{API}/repos/octo/hello/environments/production"));
    assert_eq!(env["html_url"], "https://gitvault.test/octo/hello/deployments/activity_log?environments_filter=production");
    assert_eq!(env["can_admins_bypass"], true);
    assert_eq!(env["deployment_branch_policy"], json!({"protected_branches": false, "custom_branch_policies": true}));
    let rules = env["protection_rules"].as_array().unwrap();
    let types: Vec<&str> = rules.iter().map(|g| g["type"].as_str().unwrap()).collect();
    // Gates come back in id order; reviewers are created first.
    assert_eq!(types, ["required_reviewers", "wait_timer", "branch_policy"]);
    assert_eq!(rules[1]["wait_timer"], 30);
    assert_eq!(rules[0]["prevent_self_review"], true);
    assert_eq!(rules[0]["reviewers"].as_array().unwrap().len(), 1);
    assert_eq!(rules[0]["reviewers"][0]["type"], "User");
    assert_eq!(rules[0]["reviewers"][0]["reviewer"]["login"], "octo");
    assert!(rules[2]["node_id"].as_str().unwrap().starts_with("GA_"));

    // Read back; the name matches without regard to case.
    let r = w.send("GET", &format!("{ENV}/PRODUCTION"), None).await;
    assert_eq!((r.status, &r.body), (StatusCode::OK, &env));
    assert_eq!(w.send("GET", &format!("{ENV}/staging"), None).await.status, StatusCode::NOT_FOUND);

    // Updating keeps what the body leaves out; the bypass flag moves
    // `updated_at`.
    let r = w.send("PUT", &format!("{ENV}/production"), Some(json!({"can_admins_bypass": false, "wait_timer": 0}))).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(r.body["can_admins_bypass"], false);
    assert_eq!(r.body["protection_rules"].as_array().unwrap().len(), 2);

    // Listing pages with a Link header.
    for name in ["a", "b"] {
        assert_eq!(w.send("PUT", &format!("{ENV}/{name}"), None).await.status, StatusCode::OK);
    }
    let r = w.send("GET", &format!("{ENV}?per_page=2"), None).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(keys(&r.raw), ["total_count", "environments"]);
    assert_eq!(r.body["total_count"], 3);
    assert_eq!(r.body["environments"].as_array().unwrap().len(), 2);
    let link = r.headers.get("link").unwrap().to_str().unwrap();
    assert!(link.contains("page=2") && link.contains("rel=\"next\""), "{link}");

    // Branch and tag policies.
    let pol = format!("{ENV}/production/deployment-branch-policies");
    let r = w.send("POST", &pol, Some(json!({"name": "release/*"}))).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(keys(&r.raw), ["id", "node_id", "name", "type"]);
    assert_eq!((r.body["name"].as_str(), r.body["type"].as_str()), (Some("release/*"), Some("branch")));
    let branch_id = r.body["id"].as_u64().unwrap();
    let again = w.send("POST", &pol, Some(json!({"name": "release/*"}))).await;
    assert_eq!(again.status, StatusCode::SEE_OTHER);
    assert!(again.headers["location"].to_str().unwrap().ends_with("/environments/production/deployment-branch-policies"));
    let r = w.send("POST", &pol, Some(json!({"name": "release/*", "type": "tag"}))).await;
    assert_eq!((r.status, r.body["type"].as_str()), (StatusCode::OK, Some("tag")));
    let tag_id = r.body["id"].as_u64().unwrap();
    let r = w.send("POST", &pol, Some(json!({"name": "bad name"}))).await;
    assert_eq!((r.status, r.body["message"].as_str()), (StatusCode::UNPROCESSABLE_ENTITY, Some("Name is invalid")));
    let r = w.send("POST", &pol, Some(json!({"type": "x"}))).await;
    assert_eq!(r.body["message"], "Invalid request.\n\nx is not a member of [\"branch\", \"tag\"].\n\"name\" wasn't supplied.");
    let r = w.send("GET", &pol, None).await;
    assert_eq!((r.body["total_count"].as_u64(), r.body["branch_policies"].as_array().map(Vec::len)), (Some(2), Some(2)));
    let r = w.send("PUT", &format!("{pol}/{tag_id}"), Some(json!({"name": "v*"}))).await;
    assert_eq!((r.status, r.body["name"].as_str(), r.body["type"].as_str()), (StatusCode::OK, Some("v*"), Some("tag")));
    assert_eq!(w.send("DELETE", &format!("{pol}/{branch_id}"), None).await.status, StatusCode::NO_CONTENT);
    assert_eq!(w.send("GET", &format!("{pol}/{branch_id}"), None).await.status, StatusCode::NOT_FOUND);
    assert_eq!(w.send("GET", &format!("{pol}/nope"), None).await.status, StatusCode::NOT_FOUND);
    // An environment without custom policies has no policy endpoints.
    assert_eq!(w.send("GET", &format!("{ENV}/a/deployment-branch-policies"), None).await.status, StatusCode::NOT_FOUND);

    // Custom protection rules: no app is installed.
    let rules = format!("{ENV}/production/deployment_protection_rules");
    let r = w.send("GET", &rules, None).await;
    assert_eq!((r.status, r.raw.as_str()), (StatusCode::OK, r#"{"total_count":0,"custom_deployment_protection_rules":[]}"#));
    let r = w.send("GET", &format!("{rules}/apps"), None).await;
    assert_eq!(r.raw, r#"{"total_count":0,"available_custom_deployment_protection_rule_integrations":[]}"#);
    let r = w.send("POST", &rules, Some(json!({"integration_id": 5}))).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(r.body["message"], "App not installed on organization");
    assert_eq!(r.body["errors"], json!([{"resource": "DeploymentProtectionRule", "field": "integration_id", "code": "unprocessable"}]));
    assert_eq!(w.send("GET", &format!("{rules}/1"), None).await.status, StatusCode::NOT_FOUND);
    assert_eq!(w.send("DELETE", &format!("{rules}/1"), None).await.status, StatusCode::NOT_FOUND);

    // Environment secrets and variables, gone with their environment.
    let key = w.send("GET", &format!("{ENV}/production/secrets/public-key"), None).await;
    assert_eq!(key.status, StatusCode::OK, "{}", key.raw);
    let key_id = key.body["key_id"].as_str().unwrap().to_owned();
    let put = w
        .send("PUT", &format!("{ENV}/production/secrets/TOKEN"), Some(json!({"encrypted_value": "c2VhbGVk", "key_id": key_id})))
        .await;
    assert_eq!(put.status, StatusCode::CREATED, "{}", put.raw);
    let var = w.send("POST", &format!("{ENV}/production/variables"), Some(json!({"name": "REGION", "value": "eu"}))).await;
    assert_eq!(var.status, StatusCode::CREATED, "{}", var.raw);
    assert_eq!(w.send("GET", &format!("{ENV}/production/secrets"), None).await.body["total_count"], 1);
    assert_eq!(w.send("GET", &format!("{ENV}/nope/secrets"), None).await.status, StatusCode::NOT_FOUND);
    assert_eq!(w.send("DELETE", &format!("{ENV}/production"), None).await.status, StatusCode::NO_CONTENT);
    assert_eq!(w.send("GET", &format!("{ENV}/production"), None).await.status, StatusCode::NOT_FOUND);
    assert_eq!(w.send("DELETE", &format!("{ENV}/production"), None).await.status, StatusCode::NOT_FOUND);
    assert_eq!(w.send("PUT", &format!("{ENV}/production"), None).await.status, StatusCode::OK);
    assert_eq!(w.send("GET", &format!("{ENV}/production/secrets"), None).await.body["total_count"], 0);
    assert_eq!(w.send("GET", &format!("{ENV}/production/variables"), None).await.body["total_count"], 0);
    use gitvault_actions::ports::{CredentialKind, CredentialStore};
    use gitvault_actions::secrets::SecretOwner;
    let creds = &w.full.repo.actions.credentials;
    for env_id in 1..=5 {
        let owner = SecretOwner::Environment { repository_id: REPO, environment_id: env_id };
        assert!(now_ready(creds.list(CredentialKind::Secret, owner)).unwrap().is_empty());
        assert!(now_ready(creds.list(CredentialKind::Variable, owner)).unwrap().is_empty());
    }
}

#[tokio::test]
async fn environment_requests_are_validated() {
    let w = world();
    let uri = format!("{ENV}/production");
    let put = |body: Value| w.send("PUT", &uri, Some(body));
    let msg = |r: Res| (r.status.as_u16(), r.body["message"].as_str().unwrap_or("").to_owned());

    assert_eq!(
        msg(put(json!({"wait_timer": "5", "other": 1})).await),
        (
            422,
            "Invalid request.\n\nInvalid property /wait_timer: `\"5\"` is not of type `integer`.\nInvalid input: \"other\" is not a permitted key."
                .into()
        )
    );
    assert_eq!(
        msg(put(json!({"deployment_branch_policy": {"protected_branches": true, "custom_branch_policies": true}})).await),
        (422, "\"custom_branch_policies\" and \"protected_branches\" cannot have the same value".into())
    );
    assert_eq!(
        msg(put(json!({"wait_timer": 43_201})).await),
        (422, "Failed to create the environment protection rule. The wait timer cannot be greater than 43200 minutes.".into())
    );
    let seven: Vec<Value> = (0..7).map(|_| json!({"type": "User", "id": OCTO})).collect();
    assert_eq!(
        msg(put(json!({"reviewers": seven})).await),
        (422, "Failed to create the environment protection rule. Required reviewers can have at most 6 reviewers.".into())
    );
    assert_eq!(
        msg(put(json!({"reviewers": [{"type": "User", "id": 404}]})).await),
        (422, "Failed to create the environment protection rule. Required reviewers must have at least one reviewer.".into())
    );
    assert_eq!(
        msg(put(json!({"prevent_self_review": true})).await),
        (
            422,
            "Failed to create or update the environment protection rule. Required reviewers must have at least one reviewer to set prevent_self_review."
                .into()
        )
    );
    // The environment itself was created by the first refused request.
    assert_eq!(w.send("GET", &format!("{ENV}/production"), None).await.status, StatusCode::OK);

    let r = raw_body(&w, "PUT", &format!("{ENV}/production"), "{").await;
    assert_eq!(msg(r), (400, "Problems parsing JSON".into()));
    let r = w.send("PUT", &format!("{ENV}/a%27b"), None).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(r.body["message"].as_str().unwrap().starts_with("Name must not contain non-printable characters or the characters"));
    assert_eq!(msg(w.send("PUT", &format!("{ENV}/.."), None).await), (422, "Name must be other than \".\", \"..\", or \"~\"".into()));
    assert_eq!(msg(w.send("PUT", &format!("{ENV}/%7E"), None).await), (422, "Name must be other than \".\", \"..\", or \"~\"".into()));
    assert_eq!(
        msg(w.send("DELETE", &format!("{ENV}/production"), Some(json!({"x": 1}))).await),
        (422, "Invalid request.\n\n\"x\" is not a permitted key.".into())
    );
}

/// Who may do what (`actions_reader`, `repo_envionment_writer`,
/// `repo_administration_writer` / `_reader`, `environment_secrets_*`,
/// roles.rb), on a public and a private repository: 403 on the public one
/// and 404 on the private one, unless a fine-grained token's own message
/// applies.
#[tokio::test]
async fn environment_access_follows_the_legacy_rules() {
    const PAT: &str = "Resource not accessible by personal access token";
    const ADMIN: &str = "Must have admin rights to Repository.";
    type Want = Result<u16, (u16, &'static str)>;
    const NF: Want = Err((404, "Not Found"));
    const DENY: Want = Err((403, ADMIN));

    #[derive(Clone, Copy, Debug)]
    enum Probe {
        EnvRead,
        EnvWrite,
        PolicyWrite,
        Apps,
        CredRead,
        CredWrite,
    }
    use Probe::*;

    #[rustfmt::skip]
    let table: Vec<(&str, Probe, Want, Want)> = vec![
        ("owner repo", EnvRead, Ok(200), Ok(200)),
        ("owner repo", EnvWrite, Ok(200), Ok(200)),
        ("owner repo", PolicyWrite, Ok(200), Ok(200)),
        ("owner repo", Apps, Ok(200), Ok(200)),
        ("owner repo", CredRead, Ok(200), Ok(200)),
        ("owner repo", CredWrite, Ok(201), Ok(201)),
        ("anonymous", EnvRead, Ok(200), NF),
        ("anonymous", EnvWrite, DENY, NF),
        ("anonymous", Apps, DENY, NF),
        ("anonymous", CredRead, DENY, NF),
        ("owner no scopes", EnvRead, Ok(200), NF),
        ("owner no scopes", EnvWrite, DENY, NF),
        // `oauth_allows_access?` lets `public_repo` manage a public
        // repository's environments; credentials still need `repo`.
        ("owner public_repo", EnvWrite, Ok(200), NF),
        ("owner public_repo", CredRead, DENY, NF),
        ("reader repo", EnvRead, Ok(200), Ok(200)),
        ("reader repo", EnvWrite, DENY, NF),
        ("reader repo", Apps, DENY, NF),
        ("reader repo", CredRead, DENY, NF),
        ("writer repo", EnvWrite, DENY, NF),
        ("writer repo", PolicyWrite, DENY, NF),
        ("writer repo", CredRead, Ok(200), Ok(200)),
        ("writer repo", CredWrite, Ok(201), Ok(201)),
        ("fg actions:read", EnvRead, Ok(200), Ok(200)),
        ("fg actions:read", EnvWrite, Err((403, PAT)), Err((403, PAT))),
        ("fg administration:write", EnvWrite, Ok(200), Ok(200)),
        ("fg administration:write", PolicyWrite, Ok(200), Ok(200)),
        ("fg administration:write", Apps, Ok(200), Ok(200)),
        ("fg administration:write", CredRead, Err((403, PAT)), Err((403, PAT))),
        ("fg administration:read", Apps, Ok(200), Ok(200)),
        ("fg administration:read", EnvWrite, Err((403, PAT)), Err((403, PAT))),
        ("fg environments:read", CredRead, Ok(200), Ok(200)),
        ("fg environments:read", CredWrite, Err((403, PAT)), Err((403, PAT))),
        ("fg environments:read", EnvWrite, Err((403, PAT)), Err((403, PAT))),
        ("fg environments:write", CredWrite, Ok(201), Ok(201)),
        ("fg secrets:write", CredRead, Err((403, PAT)), Err((403, PAT))),
    ];

    for public in [true, false] {
        let mut tokens: HashMap<&str, String> = HashMap::new();
        let w = world_with(|full| {
            use gitvault_repos::store::RepoStore;
            if !public {
                let id = RepoId::new(REPO).unwrap();
                let mut repo = now_ready(full.core.repos.get(id)).unwrap().unwrap();
                repo.visibility = gitvault_repos::model::Visibility::Private;
                full.core.repos.put(repo);
            }
            full.core.accounts.insert(Account::user(READER, "reader"));
            full.core.accounts.insert(Account::user(WRITER, "writer"));
            full.core.abilities.grant_user(READER, RepoId::new(REPO).unwrap(), RoleRef::Preset(RepoRole::Read));
            full.core.abilities.grant_user(WRITER, RepoId::new(REPO).unwrap(), RoleRef::Preset(RepoRole::Write));
            let fg = |id, perm: &str, level| fine_grained_token_in(full, id, OCTO, Target::User(OCTO), None, &[(perm, level)]);
            tokens.insert("fg actions:read", fg(10, "actions", Read));
            tokens.insert("fg administration:write", fg(11, "administration", Write));
            tokens.insert("fg administration:read", fg(12, "administration", Read));
            tokens.insert("fg environments:read", fg(13, "environments", Read));
            tokens.insert("fg environments:write", fg(14, "environments", Write));
            tokens.insert("fg secrets:write", fg(15, "secrets", Write));
        });
        tokens.insert("owner repo", w.token.clone());
        tokens.insert("owner no scopes", classic_token(&w, 20, OCTO, &[]));
        tokens.insert("owner public_repo", classic_token(&w, 21, OCTO, &["public_repo"]));
        tokens.insert("reader repo", classic_token(&w, 22, READER, &["repo"]));
        tokens.insert("writer repo", classic_token(&w, 23, WRITER, &["repo"]));
        let seed = json!({"deployment_branch_policy": {"protected_branches": false, "custom_branch_policies": true}});
        assert_eq!(w.send("PUT", &format!("{ENV}/prod"), Some(seed)).await.status, StatusCode::OK);

        let mut failures = Vec::new();
        for (i, (who, probe, on_public, on_private)) in table.iter().enumerate() {
            let want = if public { on_public } else { on_private };
            let (method, uri, body) = match probe {
                EnvRead => ("GET", ENV.to_owned(), None),
                EnvWrite => ("PUT", format!("{ENV}/e{i}"), None),
                PolicyWrite => ("POST", format!("{ENV}/prod/deployment-branch-policies"), Some(json!({"name": format!("b{i}")}))),
                Apps => ("GET", format!("{ENV}/prod/deployment_protection_rules/apps"), None),
                CredRead => ("GET", format!("{ENV}/prod/variables"), None),
                CredWrite => ("POST", format!("{ENV}/prod/variables"), Some(json!({"name": format!("V_{i}"), "value": "x"}))),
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
