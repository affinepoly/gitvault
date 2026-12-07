//! `gitvault-api-pages` in the full application: site CRUD and builds over
//! the core stores and git, CNAME commits through the core write path, the
//! Pages authorization for every credential kind, and the held-back routes.

mod common;

use axum::http::StatusCode;
use serde_json::json;

use common::*;
use gitvault_jobs::Shutdown;
use gitvault_auth::token::{PermissionLevel, Target};
use gitvault_repos::model::Account;

const HUBOT: u64 = 2;

async fn create_site(w: &World) {
    let r = w.send("POST", "/repos/octo/hello/pages", Some(json!({"source": {"branch": "main"}}))).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
}

#[tokio::test]
async fn site_crud_and_builds() {
    let w = world();
    let r = w.send("GET", "/repos/octo/hello/pages", None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND, "{}", r.raw);

    let r = w.send("POST", "/repos/octo/hello/pages", Some(json!({"source": {"branch": "nope"}}))).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.raw);
    create_site(&w).await;
    let r = w.send("POST", "/repos/octo/hello/pages", Some(json!({"source": {"branch": "main"}}))).await;
    assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.raw);

    let r = w.send("GET", "/repos/octo/hello/pages", None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(r.body["source"], json!({"branch": "main", "path": "/"}), "{}", r.raw);
    assert_eq!(r.body["html_url"], "https://octo.gitvault.io/hello/", "{}", r.raw);
    // Queued, not started: no status yet.
    assert_eq!(r.body["status"], serde_json::Value::Null, "{}", r.raw);

    // Creating the site queued a build; a request while it waits is
    // coalesced with it.
    let r = w.send("POST", "/repos/octo/hello/pages/builds", None).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
    assert_eq!(r.body["status"], "queued");
    assert_eq!(r.body["url"], format!("{API}/repos/octo/hello/pages/builds/latest"));
    let r = w.send("GET", "/repos/octo/hello/pages/builds", None).await;
    assert_eq!(r.body, json!([]), "{}", r.raw);
    let tick = w.full.pages_build_worker("test").drain(&Shutdown::new()).await.unwrap();
    assert_eq!(tick.outcomes.len(), 1, "{tick:?}");
    let r = w.send("GET", "/repos/octo/hello/pages/builds", None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(r.body.as_array().map(Vec::len), Some(1), "{}", r.raw);
    assert_eq!(r.body[0]["status"], "built", "{}", r.raw);
    assert_eq!(r.body[0]["commit"], w.main_sha, "{}", r.raw);
    assert_eq!(r.body[0]["error"], json!({"message": null}), "{}", r.raw);
    assert_eq!(r.body[0]["pusher"]["login"], "octo", "{}", r.raw);
    let r = w.send("GET", "/repos/octo/hello/pages", None).await;
    assert_eq!(r.body["status"], "built", "{}", r.raw);
    let r = w.send("GET", "/repos/octo/hello/pages/builds/latest", None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    let url = r.body["url"].as_str().unwrap().to_owned();
    let path = url.strip_prefix(API).unwrap();
    assert!(path.starts_with("/repos/octo/hello/pages/builds/"), "{url}");
    let r = w.send("GET", path, None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    let r = w.send("GET", "/repos/octo/hello/pages/builds/999", None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND, "{}", r.raw);

    let r = w.send("PUT", "/repos/octo/hello/pages", Some(json!({"source": {"branch": "feature", "path": "/"}}))).await;
    assert_eq!(r.status, StatusCode::NO_CONTENT, "{}", r.raw);
    let r = w.send("GET", "/repos/octo/hello/pages", None).await;
    assert_eq!(r.body["source"]["branch"], "feature", "{}", r.raw);

    let r = w.send("DELETE", "/repos/octo/hello/pages", None).await;
    assert_eq!(r.status, StatusCode::NO_CONTENT, "{}", r.raw);
    let r = w.send("GET", "/repos/octo/hello/pages", None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND, "{}", r.raw);
}

/// A CNAME change is a commit on the Pages branch, written by the core
/// object writer and moved through `UpdateRefService`.
#[tokio::test]
async fn cname_is_committed_to_the_pages_branch() {
    let w = world();
    create_site(&w).await;
    let r = w.send("PUT", "/repos/octo/hello/pages", Some(json!({"cname": "www.example.com"}))).await;
    assert_eq!(r.status, StatusCode::NO_CONTENT, "{}", r.raw);
    let r = w.send("GET", "/repos/octo/hello/contents/CNAME?ref=main", None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(r.body["content"].as_str().map(|c| c.replace('\n', "")), Some("d3d3LmV4YW1wbGUuY29t".into()), "{}", r.raw);
    let r = w.send("GET", "/repos/octo/hello/commits/main", None).await;
    assert_eq!(r.body["commit"]["message"], "Create CNAME", "{}", r.raw);
    assert_eq!(r.body["parents"][0]["sha"], w.main_sha, "{}", r.raw);
    let r = w.send("GET", "/repos/octo/hello/pages", None).await;
    assert_eq!(r.body["cname"], "www.example.com", "{}", r.raw);

    // Removing it deletes the file in another commit.
    let r = w.send("PUT", "/repos/octo/hello/pages", Some(json!({"cname": null}))).await;
    assert_eq!(r.status, StatusCode::NO_CONTENT, "{}", r.raw);
    let r = w.send("GET", "/repos/octo/hello/commits/main", None).await;
    assert_eq!(r.body["commit"]["message"], "Delete CNAME", "{}", r.raw);
    let r = w.send("GET", "/repos/octo/hello/contents/CNAME?ref=main", None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND, "{}", r.raw);
}

/// Branch protection applies to the CNAME commit: 422.
#[tokio::test]
async fn cname_commit_respects_branch_protection() {
    let w = world();
    create_site(&w).await;
    let r = w
        .send(
            "PUT",
            "/repos/octo/hello/branches/main/protection",
            Some(json!({
                "required_status_checks": null,
                "enforce_admins": true,
                "required_pull_request_reviews": {"required_approving_review_count": 1},
                "restrictions": null
            })),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    let r = w.send("PUT", "/repos/octo/hello/pages", Some(json!({"cname": "www.example.com"}))).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.raw);
    assert_eq!(r.body["message"], "Unable to commit CNAME because the Pages branch is protected.", "{}", r.raw);
    let r = w.send("GET", "/repos/octo/hello/commits/main", None).await;
    assert_eq!(r.body["sha"], w.main_sha, "{}", r.raw);
}

/// Health and deployment creation are held back: 404 as unknown routes.
#[tokio::test]
async fn health_and_deployment_creation_are_held_back() {
    let w = world();
    create_site(&w).await;
    for (method, path) in [
        ("GET", "/repos/octo/hello/pages/health"),
        ("POST", "/repos/octo/hello/pages/deployments"),
        ("POST", "/repos/octo/hello/pages/deployment"),
    ] {
        let body = (method != "GET").then(|| json!({"artifact_url": "https://x", "oidc_token": "t", "pages_build_version": "x"}));
        let r = w.send(method, path, body).await;
        assert_eq!(r.status, StatusCode::NOT_FOUND, "{method} {path}: {}", r.raw);
        assert_eq!(r.body["message"], "Not Found", "{method} {path}: {}", r.raw);
    }
}

/// `repo_pages_reader` / `_writer` / `_admin` for each credential kind:
/// never public; classic tokens `oauth_allows_access?`; fine-grained
/// tokens `pages` (and `administration: write` for admin).
#[tokio::test]
async fn pages_authorization_by_credential() {
    let w = world_with(|full| full.core.accounts.insert(Account::user(HUBOT, "hubot")));
    create_site(&w).await;
    let fg = |id, perms: &[(&str, PermissionLevel)]| fine_grained_token(&w, id, OCTO, Target::User(OCTO), None, perms);
    use PermissionLevel::{Read, Write};
    let tokens: Vec<(&str, Option<String>)> = vec![
        ("anonymous", None),
        ("classic repo", Some(w.token.clone())),
        ("classic public_repo", Some(classic_token(&w, 10, OCTO, &["public_repo"]))),
        ("classic read:user", Some(classic_token(&w, 11, OCTO, &["read:user"]))),
        ("hubot classic repo", Some(classic_token(&w, 12, HUBOT, &["repo"]))),
        ("fg contents:write", Some(fg(20, &[("contents", Write)]))),
        ("fg pages:read", Some(fg(21, &[("pages", Read)]))),
        ("fg pages:write", Some(fg(22, &[("pages", Write)]))),
        ("fg pages:write admin:write", Some(fg(23, &[("pages", Write), ("administration", Write)]))),
        ("fg admin:write", Some(fg(24, &[("administration", Write)]))),
        (
            "fg pages:write admin:write other repo",
            Some(fine_grained_token(&w, 25, OCTO, Target::User(OCTO), Some(&[99]), &[("pages", Write), ("administration", Write)])),
        ),
    ];
    // (read, build, admin) statuses.
    let want: &[(u16, u16, u16)] = &[
        (404, 404, 404), // anonymous: never public
        (200, 201, 204),
        (200, 201, 204), // public repository
        (403, 403, 403),
        (200, 404, 404), // reads the public repository, cannot write
        (403, 403, 403),
        (200, 403, 403),
        (200, 201, 403),
        (200, 201, 204),
        (403, 403, 403),
        (403, 403, 403), // not covered, but the repository is public
    ];
    let mut failures = Vec::new();
    for ((name, token), want) in tokens.iter().zip(want) {
        let read = w.send_as("GET", "/repos/octo/hello/pages", token.as_deref(), None).await.status.as_u16();
        let build = w.send_as("POST", "/repos/octo/hello/pages/builds", token.as_deref(), None).await.status.as_u16();
        let body = json!({"source": {"branch": "main", "path": "/"}});
        let admin = w.send_as("PUT", "/repos/octo/hello/pages", token.as_deref(), Some(body)).await.status.as_u16();
        if (read, build, admin) != *want {
            failures.push(format!("{name}: got {:?}, want {want:?}", (read, build, admin)));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Private repositories: the free plan has no Pages for them.
#[tokio::test]
async fn private_repository_plan() {
    let w = world();
    let r = w.send("PATCH", "/repos/octo/hello", Some(json!({"private": true}))).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    let r = w.send("POST", "/repos/octo/hello/pages", Some(json!({"source": {"branch": "main"}}))).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.raw);
    assert_eq!(r.body["message"], "Your current plan does not support GitVault Pages for this repository.", "{}", r.raw);
}
