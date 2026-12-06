//! Credentials on the principal, end to end through the ref endpoints:
//! token grants narrow the user's abilities, app installations are decided by
//! their grant, workflow files need `workflow` / `workflows: write`, and a
//! token store outage is a 503.

use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use axum::body::Body;
use axum::http::Request;
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt;

use gitvault_api::{router, ApiConfig, Deps};
use gitvault_core::auth::{Action, CredentialAuthorizer, CredentialGrant, CredentialKind, Grant, Principal, RepoFacts};
use gitvault_core::ids::RepoId;
use gitvault_core::memory::{
    MemDb, MemDirectory, MemGrants, MemHooks, MemProtections, MemReconcile, MemRepoFacts, MemRulesets, MemTokens,
};
use gitvault_core::ports::RepoInfo;
use gitvault_git::{FlatLocator, GitCli};

const REPO: u64 = 42;

type TestDeps = Deps<
    GitCli<FlatLocator>,
    MemDb,
    MemReconcile,
    CredentialAuthorizer<MemGrants, MemRepoFacts>,
    MemTokens,
    MemDirectory,
    MemProtections,
    MemHooks,
    MemRulesets,
>;

fn git(dir: &Path, args: &[&str], stdin: Option<&str>) -> String {
    use std::io::Write;
    let mut child = Command::new("git")
        .arg("--git-dir")
        .arg(dir)
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@example.invalid")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@example.invalid")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(stdin.unwrap_or("").as_bytes()).unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "git {args:?}");
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

/// A token grant for tests: refs read/write, and optionally workflows.
#[derive(Debug)]
struct Tok {
    write: bool,
    workflows: bool,
    kind: CredentialKind,
}

impl CredentialGrant for Tok {
    fn kind(&self) -> CredentialKind {
        self.kind
    }
    fn permits(&self, a: Action, _: &RepoFacts) -> bool {
        match a {
            Action::ReadRefs => true,
            Action::WriteRef => self.write,
            Action::WriteWorkflowRef => self.write && self.workflows,
            _ => false,
        }
    }
}

struct World {
    _tmp: tempfile::TempDir,
    app: axum::Router,
    deps: Arc<TestDeps>,
    /// `main`: no workflow files. `plain`: child of main, no workflow files.
    /// `wf`: child of main adding `.gitvault/workflows/ci.yml`.
    plain: String,
    wf: String,
}

/// User 1 may write repository 42 (private, owned by org 10).
/// Tokens: `session` (user 1, no narrowing), `ro` (user 1, read-only grant),
/// `pat` (user 1, write without workflow), `patwf` (user 1, write with workflow),
/// `app` (installation without workflows), `appwf` (installation with workflows).
fn world() -> World {
    let tmp = tempfile::tempdir().unwrap();
    let locator = FlatLocator::new(tmp.path());
    let repo = RepoId::new(REPO).unwrap();
    let dir = locator.path_for(repo);
    assert!(Command::new("git").args(["init", "--bare", "-q"]).arg(&dir).status().unwrap().success());
    let empty = git(&dir, &["mktree"], Some(""));
    let main = git(&dir, &["commit-tree", &empty, "-m", "c0"], None);
    let readme = git(&dir, &["hash-object", "-w", "--stdin"], Some("hi\n"));
    let plain_tree = git(&dir, &["mktree"], Some(&format!("100644 blob {readme}\tREADME\n")));
    let plain = git(&dir, &["commit-tree", &plain_tree, "-p", &main, "-m", "plain"], None);
    let ci = git(&dir, &["hash-object", "-w", "--stdin"], Some("on: push\n"));
    let workflows = git(&dir, &["mktree"], Some(&format!("100644 blob {ci}\tci.yml\n")));
    let dot = git(&dir, &["mktree"], Some(&format!("040000 tree {workflows}\tworkflows\n")));
    let wf_tree = git(&dir, &["mktree"], Some(&format!("040000 tree {dot}\t.gitvault\n")));
    let wf = git(&dir, &["commit-tree", &wf_tree, "-p", &main, "-m", "wf"], None);
    git(&dir, &["update-ref", "refs/heads/main", &main], None);

    let directory = MemDirectory::default();
    directory.insert(RepoInfo {
        id: repo,
        owner_login: "octo".into(),
        name: "hello".into(),
        default_branch: "main".into(),
        archived: false,
        locked: false,
        merge_queue_enabled: false,
    });
    let users = MemGrants::default();
    users.grant(1, Action::WriteRef, repo);
    let facts = MemRepoFacts::default();
    facts.insert(RepoFacts { id: repo, public: false, owner_id: 10, owner_is_org: true });

    let tokens = MemTokens::default();
    tokens.insert("session", 1);
    let user_tok = |write, workflows| {
        Principal::with_grant(1, Arc::new(Tok { write, workflows, kind: CredentialKind::PersonalAccessToken }))
    };
    tokens.insert_principal("ro", user_tok(false, false));
    tokens.insert_principal("pat", user_tok(true, false));
    tokens.insert_principal("patwf", user_tok(true, true));
    let app = |workflows| Principal::Installation {
        installation_id: 5,
        bot_id: 500,
        grant: Grant::new(Tok { write: true, workflows, kind: CredentialKind::App }),
    };
    tokens.insert_principal("app", app(false));
    tokens.insert_principal("appwf", app(true));

    let deps = Arc::new(Deps {
        refs: GitCli::new(locator),
        tx: MemDb::default(),
        reconcile: MemReconcile::default(),
        authz: CredentialAuthorizer::new(users, facts),
        authn: tokens,
        directory,
        protections: MemProtections::default(),
        hooks: MemHooks::default(),
        rulesets: MemRulesets::default(),
        config: ApiConfig { api_base: "https://api.gitvault.test".into(), docs_base: "https://docs.gitvault.test".into() },
    });
    World { _tmp: tmp, app: router(Arc::clone(&deps)), deps, plain, wf }
}

async fn call(w: &World, method: &str, uri: &str, token: &str, body: Option<Value>) -> (u16, Value) {
    let req = Request::builder()
        .method(method)
        .uri(uri)
        .header("authorization", format!("token {token}"))
        .body(Body::from(body.map(|b| b.to_string()).unwrap_or_default()))
        .unwrap();
    let res = w.app.clone().oneshot(req).await.unwrap();
    let status = res.status().as_u16();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let body = if bytes.is_empty() { Value::Null } else { serde_json::from_slice(&bytes).unwrap() };
    (status, body)
}

async fn update_main(w: &World, token: &str, sha: &str) -> (u16, Value) {
    call(w, "PATCH", "/repositories/42/git/refs/heads/main", token, Some(json!({ "sha": sha }))).await
}

#[tokio::test]
async fn read_only_grant_narrows_a_writer() {
    let w = world();
    assert_eq!(call(&w, "GET", "/repositories/42/git/refs/heads/main", "ro", None).await.0, 200);
    // The user may write, the token may not: hidden as a 404 like any denied write.
    assert_eq!(update_main(&w, "ro", &w.plain).await.0, 404);
    assert_eq!(update_main(&w, "pat", &w.plain).await.0, 200);
}

#[tokio::test]
async fn workflow_files_need_the_workflow_credential() {
    let w = world();
    let (status, body) = update_main(&w, "pat", &w.wf).await;
    assert_eq!(status, 403);
    assert_eq!(body["message"], "Resource not accessible by personal access token");
    let (status, body) = update_main(&w, "app", &w.wf).await;
    assert_eq!(status, 403);
    assert_eq!(body["message"], "Resource not accessible by integration");
    assert!(w.deps.tx.records().is_empty());

    // Sessions are never checked; workflow credentials pass.
    for token in ["session", "patwf", "appwf"] {
        let w = world();
        assert_eq!(update_main(&w, token, &w.wf).await.0, 200, "{token}");
    }
}

#[tokio::test]
async fn store_outage_is_503_not_401() {
    let w = world();
    w.deps.authn.fail_unavailable(true);
    assert_eq!(call(&w, "GET", "/repositories/42/git/refs/heads/main", "session", None).await.0, 503);
    w.deps.authn.fail_unavailable(false);
    assert_eq!(call(&w, "GET", "/repositories/42/git/refs/heads/main", "nope", None).await.0, 401);
}
