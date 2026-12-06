//! End to end through `app::app`: one router, the full middleware stack, the
//! git CLI on a real bare repository and the in-memory stores. One endpoint
//! from each module, plus the cross-cutting behaviour (authentication once,
//! rate-limit actor, platform headers, route conflicts).

use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode};
use base64::Engine;
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt;

use gitvault_api::app::{app, AppConfig, AppState};
use gitvault_auth::format::{generate_oauth, TokenKind};
use gitvault_auth::token::{StoredToken, TokenAccess};
use gitvault_auth::TokenStore;
use gitvault_core::ids::RepoId;
use gitvault_core::memory::MemHooks;
use gitvault_git::{FlatLocator, GitCli};
use gitvault_repos::model::{Account, NetworkId, Repository, Visibility};

const API: &str = "https://api.gitvault.test";
const DOCS: &str = "https://docs.gitvault.test";
const REPO: u64 = 42;
const OCTO: u64 = 1;

fn git(dir: &Path, args: &[&str], stdin: Option<&str>) -> String {
    use std::io::Write;
    let mut child = Command::new("git")
        .arg("--git-dir")
        .arg(dir)
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_AUTHOR_NAME", "A")
        .env("GIT_AUTHOR_EMAIL", "a@example.invalid")
        .env("GIT_AUTHOR_DATE", "1700000000 +0000")
        .env("GIT_COMMITTER_NAME", "C")
        .env("GIT_COMMITTER_EMAIL", "c@example.invalid")
        .env("GIT_COMMITTER_DATE", "1700000100 +0000")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(stdin.unwrap_or("").as_bytes()).unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "git {args:?}");
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

struct World {
    _tmp: tempfile::TempDir,
    app: axum::Router,
    token: String,
    c1: String,
}

fn world() -> World {
    world_with(true)
}

fn world_with(writes: bool) -> World {
    let tmp = tempfile::tempdir().unwrap();
    let locator = FlatLocator::new(tmp.path());
    let dir = locator.path_for(RepoId::new(REPO).unwrap());
    assert!(Command::new("git").args(["init", "--bare", "-q"]).arg(&dir).status().unwrap().success());
    let blob = git(&dir, &["hash-object", "-w", "--stdin"], Some("hello\n"));
    let tree = git(&dir, &["mktree"], Some(&format!("100644 blob {blob}\tREADME\n")));
    let c0 = git(&dir, &["commit-tree", &tree, "-m", "c0"], None);
    let c1 = git(&dir, &["commit-tree", &tree, "-p", &c0, "-m", "c1"], None);
    git(&dir, &["update-ref", "refs/heads/main", &c1], None);
    git(&dir, &["update-ref", "refs/heads/feature/x", &c0], None);

    let state = AppState::new(
        GitCli::new(locator),
        MemHooks::default(),
        AppConfig {
            api_base: API.into(),
            docs_base: DOCS.into(),
            web_base: "https://gitvault.test".into(),
            avatars_base: "https://avatars.gitvault.test".into(),
        },
    )
    .with_ephemeral_writes(writes);
    let octo = Account::user(OCTO, "octo");
    state.accounts.insert(octo.clone());
    state.repos.put(Repository {
        id: RepoId::new(REPO).unwrap(),
        owner_id: octo.id,
        owner_login: octo.login.clone(),
        owner_kind: octo.kind,
        name: "hello".into(),
        description: None,
        homepage: None,
        visibility: Visibility::Public,
        archived: false,
        locked: false,
        default_branch: "main".into(),
        parent_id: None,
        network_id: NetworkId(REPO),
        active: true,
        is_template: false,
        has_issues: true,
        has_projects: true,
        has_wiki: true,
        created_at: 1_600_000_000,
        updated_at: 1_600_000_000,
        pushed_at: None,
    });
    let t = generate_oauth(TokenKind::ClassicPat);
    state
        .tokens
        .store()
        .insert(StoredToken {
            id: 1,
            actor_id: OCTO,
            kind: TokenKind::ClassicPat,
            hashed_token: t.hashed.clone(),
            token_last_eight: t.last_eight.clone(),
            access: TokenAccess::Scopes(vec!["repo".into()]),
            expires_at: None,
            accessed_at: None,
            created_at: 1_600_000_000,
            app_token_expiration_enabled: false,
        })
        .unwrap();
    World { _tmp: tmp, app: app(Arc::new(state)), token: t.raw, c1 }
}

struct Res {
    status: StatusCode,
    headers: HeaderMap,
    body: Value,
}

async fn send(w: &World, req: Request<Body>) -> Res {
    let res = w.app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let headers = res.headers().clone();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let body = if bytes.is_empty() { Value::Null } else { serde_json::from_slice(&bytes).unwrap() };
    Res { status, headers, body }
}

fn get(uri: &str, auth: Option<String>) -> Request<Body> {
    let mut r = Request::get(uri).header("x-client-ip", "10.1.2.3");
    if let Some(a) = auth {
        r = r.header("authorization", a);
    }
    r.body(Body::empty()).unwrap()
}

fn h<'a>(r: &'a Res, k: &str) -> &'a str {
    r.headers.get(k).map(|v| v.to_str().unwrap()).unwrap_or("")
}

/// The platform headers every successful GET carries.
fn assert_platform_headers(r: &Res, what: &str) {
    assert_eq!(h(r, "x-gitvault-media-type"), "gitvault.v3; format=json", "{what}");
    for k in ["x-ratelimit-limit", "x-ratelimit-remaining", "x-ratelimit-reset", "x-ratelimit-used", "x-ratelimit-resource"] {
        assert!(!h(r, k).is_empty(), "{what}: {k}");
    }
    assert!(!h(r, "x-gitvault-request-id").is_empty(), "{what}: request id");
}

#[tokio::test]
async fn one_endpoint_per_module_through_the_full_stack() {
    let w = world();
    let auth = || Some(format!("token {}", w.token));
    let c1 = w.c1.clone();

    let cases: Vec<(&str, String)> = vec![
        ("refs", format!("/repositories/{REPO}/git/ref/heads/main")),
        ("extract-ref", format!("/repositories/{REPO}/git/extract-ref/main/README")),
        ("git_objects", format!("/repositories/{REPO}/commits/{c1}")),
        ("branches", format!("/repositories/{REPO}/branches/feature/x")),
        ("releases", format!("/repositories/{REPO}/releases")),
        ("repos", format!("/repositories/{REPO}")),
    ];
    for (what, uri) in cases {
        let r = send(&w, get(&uri, auth())).await;
        assert_eq!(r.status, StatusCode::OK, "{what}: {}", r.body);
        assert_platform_headers(&r, what);
        assert!(h(&r, "etag").ends_with('"') && h(&r, "etag").len() > 2, "{what}: etag {:?}", h(&r, "etag"));
        // Authenticated: the 5000/h limit, and the token's scope headers.
        assert_eq!(h(&r, "x-ratelimit-limit"), "5000", "{what}");
        assert_eq!(h(&r, "x-oauth-scopes"), "repo", "{what}");
        assert_eq!(h(&r, "x-accepted-oauth-scopes"), "repo", "{what}");
    }

    let r = send(&w, get(&format!("/repositories/{REPO}/git/ref/heads/main"), auth())).await;
    assert_eq!(r.body["object"]["sha"], json!(c1));
    let r = send(&w, get(&format!("/repositories/{REPO}/branches/feature/x"), auth())).await;
    assert_eq!(r.body["name"], "feature/x");

    // auth: revocation is anonymous-only and always 202.
    let req = Request::post("/credentials/revoke")
        .header("content-type", "application/json")
        .header("x-client-ip", "10.1.2.3")
        .body(Body::from(json!({ "credentials": ["ghp_notarealtoken"] }).to_string()))
        .unwrap();
    let r = send(&w, req).await;
    assert_eq!(r.status, StatusCode::ACCEPTED);
    assert!(!h(&r, "x-ratelimit-limit").is_empty());
}

#[tokio::test]
async fn anonymous_requests_use_the_ip_limit() {
    let w = world();
    let r = send(&w, get(&format!("/repositories/{REPO}/branches"), None)).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(h(&r, "x-ratelimit-limit"), "60");
    assert!(h(&r, "x-oauth-scopes").is_empty());
}

#[tokio::test]
async fn credentials_are_checked_once_by_the_auth_layer() {
    let w = world();
    let uri = format!("/repositories/{REPO}/git/ref/heads/main");

    // Bad token: 401 before any handler.
    let r = send(&w, get(&uri, Some("token ghp_000000000000000000000000000000000000".into()))).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    assert_eq!(r.body, json!({ "message": "Bad credentials", "documentation_url": format!("{DOCS}/rest"), "status": "401" }));

    // Basic with the token as the login (and an empty or x-oauth-basic
    // password) authenticates, as `initialize_token_from_login_or_password`.
    for password in ["", "x-oauth-basic"] {
        let basic = base64::engine::general_purpose::STANDARD.encode(format!("{}:{password}", w.token));
        let r = send(&w, get(&uri, Some(format!("Basic {basic}")))).await;
        assert_eq!(r.status, StatusCode::OK, "basic {password:?}");
        assert_eq!(h(&r, "x-ratelimit-limit"), "5000");
    }
    // Basic with a password that is not a token is ignored (password auth is
    // Enterprise-only): anonymous, and the public repository is readable.
    let basic = base64::engine::general_purpose::STANDARD.encode("octo:secret");
    let r = send(&w, get(&uri, Some(format!("Basic {basic}")))).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(h(&r, "x-ratelimit-limit"), "60");

    // Query-parameter tokens are refused.
    let r = send(&w, get(&format!("{uri}?access_token={}", w.token), None)).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn splat_routes_leave_legacy_suffixes_to_their_own_endpoints() {
    let w = world();
    let auth = || Some(format!("token {}", w.token));
    for uri in [
        format!("/repositories/{REPO}/commits/{}/pulls", w.c1),
        format!("/repositories/{REPO}/commits/main/branches-where-head"),
        format!("/repositories/{REPO}/branches/main/protection"),
        format!("/repositories/{REPO}/branches/feature/x/protection/required_status_checks"),
    ] {
        let r = send(&w, get(&uri, auth())).await;
        assert_eq!(r.status, StatusCode::NOT_FOUND, "{uri}");
        assert_eq!(r.body["message"], "Not Found", "{uri}");
    }
    // A plain ref with a slash still reaches get-commit.
    let r = send(&w, get(&format!("/repositories/{REPO}/commits/feature/x"), auth())).await;
    assert_eq!(r.status, StatusCode::OK);
}

#[tokio::test]
async fn unknown_paths_are_json_404s_with_platform_headers() {
    let w = world();
    let r = send(&w, get("/nope", None)).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    assert_eq!(r.body, json!({ "message": "Not Found", "documentation_url": format!("{DOCS}/rest"), "status": "404" }));
    assert!(!h(&r, "x-ratelimit-limit").is_empty());
}

#[tokio::test]
async fn a_repository_created_through_the_api_is_visible_to_the_git_endpoints() {
    let w = world();
    let req = Request::post("/user/repos")
        .header("authorization", format!("token {}", w.token))
        .header("content-type", "application/json")
        .header("x-client-ip", "10.1.2.3")
        .body(Body::from(json!({ "name": "fresh" }).to_string()))
        .unwrap();
    let r = send(&w, req).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
    let id = r.body["id"].as_u64().unwrap();
    // Creation made the bare repository through the git layer, so the git
    // endpoints find the new row, authorize the creator, and list nothing.
    let auth = Some(format!("token {}", w.token));
    assert!(w._tmp.path().join(format!("{id}.git")).join("HEAD").is_file());
    let r = send(&w, get(&format!("/repositories/{id}/branches"), auth.clone())).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(r.body, json!([]));
    let r = send(&w, get(&format!("/repositories/{id}"), Some(format!("token {}", w.token)))).await;
    assert_eq!(r.status, StatusCode::OK);
}

#[tokio::test]
async fn writes_are_refused_by_default_on_in_memory_stores() {
    let w = world_with(false);
    let req = Request::post("/user/repos")
        .header("authorization", format!("token {}", w.token))
        .header("content-type", "application/json")
        .body(Body::from(json!({ "name": "fresh" }).to_string()))
        .unwrap();
    let r = send(&w, req).await;
    assert_eq!(r.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(
        r.body,
        json!({
            "message": gitvault_api::app::EPHEMERAL_WRITES_REFUSED,
            "documentation_url": format!("{DOCS}/rest"),
            "status": "503"
        })
    );
    // Nothing was created, on disk or in the store.
    assert!(!std::fs::read_dir(w._tmp.path()).unwrap().any(|e| e.unwrap().file_name() != format!("{REPO}.git").as_str()));
    // Reads still work.
    let r = send(&w, get(&format!("/repositories/{REPO}"), Some(format!("token {}", w.token)))).await;
    assert_eq!(r.status, StatusCode::OK);
    let del = Request::delete(format!("/repositories/{REPO}/git/refs/heads/main"))
        .header("authorization", format!("token {}", w.token))
        .body(Body::empty())
        .unwrap();
    assert_eq!(send(&w, del).await.status, StatusCode::SERVICE_UNAVAILABLE);
}
