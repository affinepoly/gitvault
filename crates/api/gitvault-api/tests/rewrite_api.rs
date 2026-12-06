//! The URL rewrite through `app::app`: public URLs reach the same handlers
//! as the internal paths, queries survive, unknown names are the legacy 404,
//! renamed repositories redirect, and tokens are narrowed by their grant.

use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::Value;
use tower::ServiceExt;

use gitvault_api::app::{app, AppConfig, AppState};
use gitvault_auth::format::{generate_oauth, TokenKind};
use gitvault_auth::token::{StoredToken, TokenAccess};
use gitvault_auth::TokenStore;
use gitvault_core::ids::RepoId;
use gitvault_core::memory::MemHooks;
use gitvault_git::{FlatLocator, GitCli};
use gitvault_repos::model::{Account, NetworkId, Repository, Visibility};
use gitvault_repos::store::RepoStore;

const API: &str = "https://api.gitvault.test";
const PUBLIC: u64 = 42;
const PRIVATE: u64 = 43;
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
        .env("GIT_COMMITTER_NAME", "C")
        .env("GIT_COMMITTER_EMAIL", "c@example.invalid")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(stdin.unwrap_or("").as_bytes()).unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "git {args:?}");
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

fn bare(locator: &FlatLocator, id: u64) {
    let dir = locator.path_for(RepoId::new(id).unwrap());
    assert!(Command::new("git").args(["init", "--bare", "-q"]).arg(&dir).status().unwrap().success());
    let blob = git(&dir, &["hash-object", "-w", "--stdin"], Some("hello\n"));
    let tree = git(&dir, &["mktree"], Some(&format!("100644 blob {blob}\tREADME\n")));
    let c0 = git(&dir, &["commit-tree", &tree, "-m", "c0"], None);
    git(&dir, &["update-ref", "refs/heads/main", &c0], None);
    git(&dir, &["update-ref", "refs/heads/feature", &c0], None);
}

fn repo(id: u64, name: &str, visibility: Visibility) -> Repository {
    Repository {
        id: RepoId::new(id).unwrap(),
        owner_id: OCTO,
        owner_login: "octo".into(),
        owner_kind: Account::user(OCTO, "octo").kind,
        name: name.into(),
        description: None,
        homepage: None,
        visibility,
        archived: false,
        locked: false,
        default_branch: "main".into(),
        parent_id: None,
        network_id: NetworkId(id),
        active: true,
        is_template: false,
        has_issues: true,
        has_projects: true,
        has_wiki: true,
        created_at: 1_600_000_000,
        updated_at: 1_600_000_000,
        pushed_at: None,
    }
}

struct World {
    _tmp: tempfile::TempDir,
    app: axum::Router,
    repo_token: String,
    user_token: String,
}

fn token(state: &AppState<GitCli<FlatLocator>, MemHooks>, id: u64, scopes: &[&str]) -> String {
    let t = generate_oauth(TokenKind::ClassicPat);
    state
        .tokens
        .store()
        .insert(StoredToken {
            id,
            actor_id: OCTO,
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

async fn world() -> World {
    let tmp = tempfile::tempdir().unwrap();
    let locator = FlatLocator::new(tmp.path());
    bare(&locator, PUBLIC);
    bare(&locator, PRIVATE);
    let state = AppState::new(
        GitCli::new(locator),
        MemHooks::default(),
        AppConfig {
            api_base: API.into(),
            docs_base: "https://docs.gitvault.test".into(),
            web_base: "https://gitvault.test".into(),
            avatars_base: "https://avatars.gitvault.test".into(),
        },
    );
    state.accounts.insert(Account::user(OCTO, "octo"));
    state.repos.put(repo(PUBLIC, "hello", Visibility::Public));
    state.repos.put(repo(PRIVATE, "secret", Visibility::Private));
    // `octo/old` was renamed to `octo/hello`, `octo/gone` to `octo/secret`.
    state.repos.add_redirect("octo/old", RepoId::new(PUBLIC).unwrap()).await.unwrap();
    state.repos.add_redirect("octo/gone", RepoId::new(PRIVATE).unwrap()).await.unwrap();
    let repo_token = token(&state, 1, &["repo"]);
    let user_token = token(&state, 2, &["read:user"]);
    World { _tmp: tmp, app: app(Arc::new(state)), repo_token, user_token }
}

struct Res {
    status: StatusCode,
    headers: HeaderMap,
    body: Value,
}

async fn send(w: &World, method: &str, uri: &str, token: Option<&str>) -> Res {
    let mut r = Request::builder().method(method).uri(uri).header("x-client-ip", "10.1.2.3");
    if let Some(t) = token {
        r = r.header("authorization", format!("token {t}"));
    }
    let res = w.app.clone().oneshot(r.body(Body::empty()).unwrap()).await.unwrap();
    let status = res.status();
    let headers = res.headers().clone();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let body = if bytes.is_empty() { Value::Null } else { serde_json::from_slice(&bytes).unwrap() };
    Res { status, headers, body }
}

fn h<'a>(r: &'a Res, k: &str) -> &'a str {
    r.headers.get(k).map(|v| v.to_str().unwrap()).unwrap_or("")
}

#[tokio::test]
async fn public_and_internal_urls_reach_the_same_handler() {
    let w = world().await;
    for (public, internal) in [
        ("/repos/octo/hello/git/ref/heads/main", format!("/repositories/{PUBLIC}/git/ref/heads/main")),
        ("/repos/OCTO/Hello/branches/feature", format!("/repositories/{PUBLIC}/branches/feature")),
        ("/repos/octo/hello", format!("/repositories/{PUBLIC}")),
        ("/users/octo/repos", format!("/user/{OCTO}/repos")),
    ] {
        let a = send(&w, "GET", public, None).await;
        let b = send(&w, "GET", &internal, None).await;
        assert_eq!(a.status, StatusCode::OK, "{public}: {}", a.body);
        assert_eq!((a.status, &a.body), (b.status, &b.body), "{public} vs {internal}");
    }
}

#[tokio::test]
async fn query_strings_survive_and_links_use_the_internal_path() {
    let w = world().await;
    let r = send(&w, "GET", "/repos/octo/hello/branches?per_page=1", None).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.body.as_array().unwrap().len(), 1);
    assert!(
        h(&r, "link").contains(&format!("<{API}/repositories/{PUBLIC}/branches?per_page=1&page=2>; rel=\"next\"")),
        "{}",
        h(&r, "link")
    );
}

#[tokio::test]
async fn unknown_names_are_the_legacy_404() {
    let w = world().await;
    for uri in ["/repos/octo/nope/branches", "/repos/ghost/hello", "/users/ghost/repos", "/orgs/ghost/repos"] {
        let r = send(&w, "GET", uri, None).await;
        assert_eq!(r.status, StatusCode::NOT_FOUND, "{uri}");
        assert_eq!(r.body["message"], "Not Found", "{uri}");
        assert_eq!(r.body["documentation_url"], "https://docs.gitvault.test/rest", "{uri}");
    }
}

#[tokio::test]
async fn renamed_repositories_redirect() {
    let w = world().await;
    let r = send(&w, "GET", "/repos/octo/old/branches?per_page=1", None).await;
    assert_eq!(r.status, StatusCode::MOVED_PERMANENTLY);
    let url = format!("{API}/repositories/{PUBLIC}/branches?per_page=1");
    assert_eq!(h(&r, "location"), url);
    assert_eq!(r.body["message"], "Moved Permanently");
    assert_eq!(r.body["url"], url.as_str());
    // Other verbs keep their method: 307.
    let r = send(&w, "POST", "/repos/octo/old/git/refs", None).await;
    assert_eq!(r.status, StatusCode::TEMPORARY_REDIRECT);
    assert_eq!(h(&r, "location"), format!("{API}/repositories/{PUBLIC}/git/refs"));
    // A redirect to a repository the caller cannot read is a 404.
    let r = send(&w, "GET", "/repos/octo/gone", None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    let r = send(&w, "GET", "/repos/octo/gone", Some(&w.repo_token)).await;
    assert_eq!(r.status, StatusCode::MOVED_PERMANENTLY);
    assert_eq!(h(&r, "location"), format!("{API}/repositories/{PRIVATE}"));
}

#[tokio::test]
async fn tokens_are_narrowed_by_their_grant() {
    let w = world().await;
    // A classic PAT with `repo` reads its owner's private repository.
    let r = send(&w, "GET", "/repos/octo/secret/git/ref/heads/main", Some(&w.repo_token)).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    // Without `repo` the private repository does not exist for the caller.
    let r = send(&w, "GET", "/repos/octo/secret/git/ref/heads/main", Some(&w.user_token)).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    // Public data stays readable.
    let r = send(&w, "GET", "/repos/octo/hello/git/ref/heads/main", Some(&w.user_token)).await;
    assert_eq!(r.status, StatusCode::OK);
}
