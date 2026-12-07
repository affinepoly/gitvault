//! A seeded in-memory application for the assembly tests.

#![allow(dead_code)]

use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::Value;
use tower::ServiceExt;

use gitvault_api::app::{AppConfig, AppState};
use gitvault_app::{AnyHooks, Full};
use gitvault_auth::format::{generate_oauth, TokenKind};
use gitvault_auth::token::{StoredToken, TokenAccess};
use gitvault_auth::TokenStore;
use gitvault_core::ids::RepoId;
use gitvault_git::{FlatLocator, GitCli};
use gitvault_repos::model::{Account, NetworkId, Repository, Visibility};

pub const API: &str = "https://api.gitvault.test";
pub const DOCS: &str = "https://docs.gitvault.test";
pub const OCTO: u64 = 1;
pub const REPO: u64 = 1;

pub struct World {
    pub tmp: tempfile::TempDir,
    pub full: Arc<Full>,
    pub app: axum::Router,
    /// octo's classic token: `repo`, `delete_repo`, `admin:org`, `user`.
    pub token: String,
    pub main_sha: String,
    pub feature_sha: String,
}

pub fn git(dir: &Path, args: &[&str], stdin: Option<&str>) -> String {
    let mut child = Command::new("git")
        .arg("--git-dir")
        .arg(dir)
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_AUTHOR_NAME", "Octo")
        .env("GIT_AUTHOR_EMAIL", "octo@example.invalid")
        .env("GIT_COMMITTER_NAME", "Octo")
        .env("GIT_COMMITTER_EMAIL", "octo@example.invalid")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(stdin.unwrap_or("").as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "git {args:?}");
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

/// `octo/hello` (id 1, public) with `main` (two commits) and `feature`
/// (one commit ahead of main), owned by user `octo` (id 1).
pub fn world() -> World {
    world_with(|_| {})
}

/// [`world`], with a hook to seed more state before the router is built.
pub fn world_with(seed: impl FnOnce(&Full)) -> World {
    world_at("https://gitvault.test", seed, |full| full)
}

/// [`world`], with a hook that may replace parts of the application (such
/// as its web sign-in settings) before the router is built.
pub fn world_prepared(prepare: impl FnOnce(Full) -> Full) -> World {
    world_at("https://gitvault.test", |_| {}, prepare)
}

/// [`world_with`] with the web base (clone URLs, LFS links) at `web_base`
/// and a hook that configures `Full` before it is shared.
pub fn world_at(web_base: &str, seed: impl FnOnce(&Full), configure: impl FnOnce(Full) -> Full) -> World {
    let tmp = tempfile::tempdir().unwrap();
    let locator = FlatLocator::new(tmp.path());
    let dir = locator.path_for(RepoId::new(REPO).unwrap());
    assert!(Command::new("git")
        .args(["init", "--bare", "-q", "--initial-branch=main"])
        .arg(&dir)
        .status()
        .unwrap()
        .success());
    let blob = git(&dir, &["hash-object", "-w", "--stdin"], Some("hello\n"));
    let tree = git(
        &dir,
        &["mktree"],
        Some(&format!("100644 blob {blob}\tREADME\n")),
    );
    let c0 = git(&dir, &["commit-tree", &tree, "-m", "c0"], None);
    let c1 = git(&dir, &["commit-tree", &tree, "-p", &c0, "-m", "c1"], None);
    let blob2 = git(&dir, &["hash-object", "-w", "--stdin"], Some("feature\n"));
    let tree2 = git(
        &dir,
        &["mktree"],
        Some(&format!(
            "100644 blob {blob}\tREADME\n100644 blob {blob2}\tfeature.txt\n"
        )),
    );
    let f1 = git(
        &dir,
        &["commit-tree", &tree2, "-p", &c1, "-m", "feature"],
        None,
    );
    git(&dir, &["update-ref", "refs/heads/main", &c1], None);
    git(&dir, &["update-ref", "refs/heads/feature", &f1], None);

    let core = AppState::new(
        GitCli::new(locator),
        AnyHooks::default(),
        AppConfig {
            api_base: API.into(),
            docs_base: DOCS.into(),
            web_base: web_base.into(),
            avatars_base: "https://avatars.gitvault.test".into(),
        },
    )
    .with_ephemeral_writes(true);
    let octo = Account::user(OCTO, "octo");
    core.accounts.insert(octo.clone());
    core.repos.put(Repository {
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
    core.tokens
        .store()
        .insert(StoredToken {
            id: 1,
            actor_id: OCTO,
            kind: TokenKind::ClassicPat,
            hashed_token: t.hashed.clone(),
            token_last_eight: t.last_eight.clone(),
            access: TokenAccess::Scopes(
                [
                    "repo",
                    "delete_repo",
                    "admin:org",
                    "user",
                    "gist",
                    "workflow",
                    "notifications",
                    "write:discussion",
                ]
                .iter()
                .map(|s| s.to_string())
                .collect(),
            ),
            expires_at: None,
            accessed_at: None,
            created_at: 1_600_000_000,
            app_token_expiration_enabled: false,
        })
        .unwrap();
    let full = configure(Full::new(core));
    seed(&full);
    let full = Arc::new(full);
    let app = gitvault_app::app(full.clone());
    World {
        tmp,
        full,
        app,
        token: t.raw,
        main_sha: c1,
        feature_sha: f1,
    }
}

/// A classic token for `actor` with `scopes`, in the core token store.
pub fn classic_token(w: &World, id: u64, actor: u64, scopes: &[&str]) -> String {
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

/// A fine-grained token for `actor` on `target` (all its repositories, or
/// only `repos`) with `permissions`, in the core token store.
pub fn fine_grained_token(
    w: &World,
    id: u64,
    actor: u64,
    target: gitvault_auth::token::Target,
    repos: Option<&[u64]>,
    permissions: &[(&str, gitvault_auth::token::PermissionLevel)],
) -> String {
    fine_grained_token_in(&w.full, id, actor, target, repos, permissions)
}

/// [`fine_grained_token`] against a bare [`Full`].
pub fn fine_grained_token_in(
    full: &Full,
    id: u64,
    actor: u64,
    target: gitvault_auth::token::Target,
    repos: Option<&[u64]>,
    permissions: &[(&str, gitvault_auth::token::PermissionLevel)],
) -> String {
    use gitvault_auth::token::{FineGrantedAccess, Grant, RepositorySelection};
    let t = gitvault_auth::format::generate_fine_grained();
    let (repository_selection, repository_ids) = match repos {
        None => (RepositorySelection::All, Vec::new()),
        Some(ids) => (RepositorySelection::Subset, ids.to_vec()),
    };
    let grant = Grant {
        target,
        repository_selection,
        repository_ids,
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

pub struct Res {
    pub status: StatusCode,
    pub body: Value,
    pub raw: String,
    pub headers: axum::http::HeaderMap,
}

impl World {
    pub async fn send(&self, method: &str, uri: &str, body: Option<Value>) -> Res {
        self.send_as(method, uri, Some(&self.token.clone()), body)
            .await
    }

    pub async fn send_as(
        &self,
        method: &str,
        uri: &str,
        token: Option<&str>,
        body: Option<Value>,
    ) -> Res {
        let mut req = Request::builder()
            .method(method)
            .uri(uri)
            .header("x-client-ip", "10.0.0.1");
        if let Some(t) = token {
            req = req.header("authorization", format!("token {t}"));
        }
        let req = match body {
            Some(b) => req
                .header("content-type", "application/json")
                .body(Body::from(b.to_string())),
            None => req.body(Body::empty()),
        }
        .unwrap();
        let res = self.app.clone().oneshot(req).await.unwrap();
        let status = res.status();
        let headers = res.headers().clone();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        let raw = String::from_utf8_lossy(&bytes).into_owned();
        let body = serde_json::from_str(&raw).unwrap_or(Value::Null);
        Res { status, body, raw, headers }
    }
}
