//! End to end over MySQL: data written through the HTTP API survives a
//! rebuild of the application from a fresh state (roadmap item 1).
//!
//! Ignored by default. Run with:
//! `GITVAULT_TEST_MYSQL_URL=mysql://user:pass@127.0.0.1:3306/gitvault_test \
//!  cargo test -p gitvault-app --test mysql_e2e -- --ignored --test-threads=1`
//! The database must be disposable: every table of `schemas/` is (re)created
//! in it.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt;

use gitvault_api::app::{AppConfig, AppState};
use gitvault_app::persistence::Persistence;
use gitvault_app::{AnyHooks, Full};
use gitvault_auth::format::{generate_oauth, TokenKind};
use gitvault_auth::token::{StoredToken, TokenAccess};
use gitvault_auth::TokenStore;
use gitvault_git::{FlatLocator, GitCli};
use gitvault_repos::model::{Repository, Visibility};
use gitvault_repos::store::RepoStore;
use gitvault_users::{AccountType, NewUser, UserStore};

#[path = "../../../adapters/gitvault-store-mysql/tests/common/mod.rs"]
mod common;

/// One application over the test database and a git root.
struct Instance {
    app: axum::Router,
    full: Arc<Full>,
}

impl Instance {
    /// A fresh application state (new pool, new in-memory caches) over the
    /// database and `git_root`.
    ///
    /// # Parameters:
    /// - `git_root`: the bare repositories' directory.
    ///
    /// # Returns
    /// The instance.
    async fn build(git_root: &Path) -> Self {
        Self::build_with(git_root, |full| full).await
    }

    /// [`Instance::build`] with a hook that configures `Full` before it is
    /// shared.
    ///
    /// # Parameters:
    /// - `git_root`: the bare repositories' directory.
    /// - `configure`: applied to the state (sign-in settings, ...).
    ///
    /// # Returns
    /// The instance.
    async fn build_with(git_root: &Path, configure: impl FnOnce(Full) -> Full) -> Self {
        let persistence = Persistence::with_pool(common::connect().await).with_codec(Self::codec());
        let core = AppState::with_stores(
            GitCli::new(FlatLocator::new(git_root)),
            AnyHooks::default(),
            AppConfig {
                api_base: "https://api.gitvault.test".into(),
                docs_base: "https://docs.gitvault.test".into(),
                web_base: "https://gitvault.test".into(),
                avatars_base: "https://avatars.gitvault.test".into(),
            },
            persistence.core_stores(git_root),
        )
        .with_ephemeral_writes(persistence.ephemeral_write_path().is_empty());
        let full = Arc::new(configure(Full::with_persistence(core, &persistence)));
        Self { app: gitvault_app::app(full.clone()), full }
    }

    /// The codec for secrets at rest, the same for every instance of the
    /// process (a deployment's key ring).
    ///
    /// # Returns
    /// The codec.
    fn codec() -> Arc<gitvault_secrets::AeadCodec> {
        static CODEC: std::sync::OnceLock<Arc<gitvault_secrets::AeadCodec>> = std::sync::OnceLock::new();
        CODEC.get_or_init(|| Arc::new(gitvault_secrets::AeadCodec::ephemeral())).clone()
    }

    /// Sends one request.
    ///
    /// # Parameters:
    /// - `method`: the HTTP method.
    /// - `uri`: the path.
    /// - `token`: the bearer token, if any.
    /// - `body`: the JSON body, if any.
    ///
    /// # Returns
    /// The status and the JSON body (`Null` when empty).
    async fn send(&self, method: &str, uri: &str, token: Option<&str>, body: Option<Value>) -> (StatusCode, Value) {
        let mut req = Request::builder().method(method).uri(uri).header("x-client-ip", "10.0.0.1");
        if let Some(t) = token {
            req = req.header("authorization", format!("token {t}"));
        }
        let req = match body {
            Some(b) => req.header("content-type", "application/json").body(Body::from(b.to_string())),
            None => req.body(Body::empty()),
        }
        .unwrap();
        let res = self.app.clone().oneshot(req).await.unwrap();
        let status = res.status();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
    }

    /// A classic token with every repository scope, stored in the token
    /// store.
    ///
    /// # Parameters:
    /// - `id`: the token row id.
    /// - `actor`: the owning user.
    ///
    /// # Returns
    /// The raw token.
    fn token(&self, id: u64, actor: u64) -> String {
        let t = generate_oauth(TokenKind::ClassicPat);
        self.full
            .core
            .tokens
            .store()
            .insert(StoredToken {
                id,
                actor_id: actor,
                kind: TokenKind::ClassicPat,
                hashed_token: t.hashed.clone(),
                token_last_eight: t.last_eight.clone(),
                access: TokenAccess::Scopes(["repo", "user"].iter().map(|s| s.to_string()).collect()),
                expires_at: None,
                accessed_at: None,
                created_at: 1_600_000_000,
                app_token_expiration_enabled: false,
            })
            .unwrap();
        t.raw
    }
}

/// Every schema file, by domain and then by number.
fn schema_files() -> Vec<String> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../schemas");
    let mut dirs: Vec<_> = std::fs::read_dir(&root).unwrap().map(|e| e.unwrap().path()).filter(|p| p.is_dir()).collect();
    dirs.sort();
    let mut out = Vec::new();
    for d in dirs {
        let mut files: Vec<_> = std::fs::read_dir(&d)
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.extension().is_some_and(|x| x == "sql"))
            .collect();
        files.sort();
        out.extend(files.iter().map(|f| std::fs::read_to_string(f).unwrap()));
    }
    out
}

/// A bare repository with one commit on `main` (and `release`) and a
/// second on `feature`.
fn bare_repo(dir: &Path) {
    let git = |args: &[&str], stdin: &str| -> String {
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
        child.stdin.take().unwrap().write_all(stdin.as_bytes()).unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success(), "git {args:?}");
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    };
    assert!(Command::new("git").args(["init", "--bare", "-q", "--initial-branch=main"]).arg(dir).status().unwrap().success());
    let blob = git(&["hash-object", "-w", "--stdin"], "hello\n");
    let tree = git(&["mktree"], &format!("100644 blob {blob}\tREADME\n"));
    let c0 = git(&["commit-tree", &tree, "-m", "c0"], "");
    git(&["update-ref", "refs/heads/main", &c0], "");
    git(&["update-ref", "refs/heads/release", &c0], "");
    let blob = git(&["hash-object", "-w", "--stdin"], "hello, feature\n");
    let tree = git(&["mktree"], &format!("100644 blob {blob}\tREADME\n"));
    let c1 = git(&["commit-tree", &tree, "-p", &c0, "-m", "c1"], "");
    git(&["update-ref", "refs/heads/feature", &c1], "");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs MySQL 8: set GITVAULT_TEST_MYSQL_URL and pass --ignored"]
async fn api_writes_survive_a_rebuild() {
    {
        let pool = common::connect().await;
        let files = schema_files();
        let refs: Vec<&str> = files.iter().map(String::as_str).collect();
        common::reset(&pool, &refs).await;
    }
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();

    // ---- first instance: accounts and repository through the stores, the
    // rest through the API.
    let (token, revoked) = {
        let a = Instance::build(root).await;
        let users = a.full.core.users.as_ref().expect("users on MySQL");
        let octo = users
            .create_user(&NewUser { login: "octo".into(), account_type: AccountType::User, enterprise_managed: false })
            .await
            .unwrap();
        let repo_id = a.full.core.repos.allocate_id().await.unwrap();
        let network = a.full.core.repos.allocate_network().await.unwrap();
        bare_repo(&FlatLocator::new(root).path_for(repo_id));
        a.full.core.repos.put(Repository {
            id: repo_id,
            owner_id: octo.id.0,
            owner_login: "octo".into(),
            owner_kind: gitvault_repos::model::AccountKind::User,
            name: "hello".into(),
            description: None,
            homepage: None,
            visibility: Visibility::Public,
            archived: false,
            locked: false,
            default_branch: "main".into(),
            parent_id: None,
            network_id: network,
            active: true,
            is_template: false,
            has_issues: true,
            has_projects: true,
            has_wiki: true,
            created_at: 1_600_000_000,
            updated_at: 1_600_000_000,
            pushed_at: None,
        });
        assert!(a.full.core.repos.get(repo_id).await.unwrap().is_some(), "repository row stored");
        let token = a.token(1, octo.id.0);
        let revoked = a.token(2, octo.id.0);
        let t = Some(token.as_str());

        let (s, b) = a
            .send("POST", "/repos/octo/hello/labels", t, Some(json!({"name": "bug", "color": "d73a4a"})))
            .await;
        assert_eq!(s, StatusCode::CREATED, "{b}");
        let (s, b) = a
            .send("POST", "/repos/octo/hello/issues", t, Some(json!({"title": "Persist me", "body": "b", "labels": ["bug"]})))
            .await;
        assert_eq!(s, StatusCode::CREATED, "{b}");
        assert_eq!(b["number"], 1);
        let (s, b) = a
            .send("POST", "/repos/octo/hello/issues/1/comments", t, Some(json!({"body": "first comment"})))
            .await;
        assert_eq!(s, StatusCode::CREATED, "{b}");
        // A merge into the default branch closes the issue its body
        // references (owner/repo#N goes through the repository lookup).
        // Done before `main` is protected.
        let (s, b) = a.send("POST", "/repos/octo/hello/issues", t, Some(json!({"title": "Close me"}))).await;
        assert_eq!(s, StatusCode::CREATED, "{b}");
        assert_eq!(b["number"], 2);
        let (s, b) = a
            .send(
                "POST",
                "/repos/octo/hello/pulls",
                t,
                Some(json!({"title": "Ship it", "head": "feature", "base": "main", "body": "Closes octo/hello#2"})),
            )
            .await;
        assert_eq!(s, StatusCode::CREATED, "{b}");
        assert_eq!(b["number"], 3);
        let (s, b) = a.send("PUT", "/repos/octo/hello/pulls/3/merge", t, Some(json!({}))).await;
        assert_eq!(s, StatusCode::OK, "{b}");
        assert_eq!(b["merged"], true, "{b}");
        let (s, b) = a
            .send(
                "PUT",
                "/repos/octo/hello/branches/main/protection",
                t,
                Some(json!({
                    "required_status_checks": {"strict": true, "contexts": ["ci"]},
                    "enforce_admins": true,
                    "required_pull_request_reviews": {"required_approving_review_count": 2},
                    "restrictions": null
                })),
            )
            .await;
        assert_eq!(s, StatusCode::OK, "{b}");
        let (s, b) = a
            .send(
                "POST",
                "/repos/octo/hello/rulesets",
                t,
                Some(json!({
                    "name": "no deletes",
                    "target": "branch",
                    "enforcement": "active",
                    "conditions": {"ref_name": {"include": ["~DEFAULT_BRANCH"], "exclude": []}},
                    "rules": [{"type": "deletion"}],
                    "bypass_actors": [{"actor_id": null, "actor_type": "OrganizationAdmin", "bypass_mode": "always"}]
                })),
            )
            .await;
        assert_eq!(s, StatusCode::CREATED, "{b}");
        // A RepositoryRole bypass names a `roles` id: on a database without
        // preset roles, the id setup gives `write`.
        let write = gitvault_api_protection::ruleset::RoleNames::system().id_of("write").unwrap();
        let (s, b) = a
            .send(
                "POST",
                "/repos/octo/hello/rulesets",
                t,
                Some(json!({
                    "name": "tags",
                    "target": "tag",
                    "enforcement": "active",
                    "conditions": {"ref_name": {"include": ["~ALL"], "exclude": []}},
                    "rules": [{"type": "deletion"}],
                    "bypass_actors": [{"actor_id": write, "actor_type": "RepositoryRole", "bypass_mode": "always"}]
                })),
            )
            .await;
        assert_eq!(s, StatusCode::CREATED, "{b}");
        let (s, b) = a
            .send("POST", "/repos/octo/hello/pulls", t, Some(json!({"title": "Feature", "head": "feature", "base": "release", "body": "pr body"})))
            .await;
        assert_eq!(s, StatusCode::CREATED, "{b}");
        assert_eq!(b["number"], 4);
        let (s, b) = a
            .send("POST", "/repos/octo/hello/pulls/4/reviews", t, Some(json!({"event": "COMMENT", "body": "looks fine"})))
            .await;
        assert!(s.is_success(), "{s} {b}");
        let (s, b) = a.send("POST", "/credentials/revoke", None, Some(json!({"credentials": [revoked.clone()]}))).await;
        assert!(s.is_success(), "{s} {b}");
        (token, revoked)
    };

    // ---- second instance: a fresh state over the same database.
    let b = Instance::build(root).await;
    let t = Some(token.as_str());
    let (s, user) = b.send("GET", "/user", t, None).await;
    assert_eq!(s, StatusCode::OK, "the token authenticates after the rebuild: {user}");
    assert_eq!(user["login"], "octo");
    let (s, _) = b.send("GET", "/user", Some(&revoked), None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED, "the revoked token stays revoked");

    let (s, issue) = b.send("GET", "/repos/octo/hello/issues/1", t, None).await;
    assert_eq!(s, StatusCode::OK, "{issue}");
    assert_eq!(issue["title"], "Persist me");
    assert_eq!(issue["comments"], 1);
    assert_eq!(issue["labels"][0]["name"], "bug");
    let (s, comments) = b.send("GET", "/repos/octo/hello/issues/1/comments", t, None).await;
    assert_eq!(s, StatusCode::OK, "{comments}");
    assert_eq!(comments[0]["body"], "first comment");
    let (s, labels) = b.send("GET", "/repos/octo/hello/labels", t, None).await;
    assert_eq!(s, StatusCode::OK, "{labels}");
    assert!(labels.as_array().unwrap().iter().any(|l| l["name"] == "bug"), "{labels}");
    let (s, prot) = b.send("GET", "/repos/octo/hello/branches/main/protection", t, None).await;
    assert_eq!(s, StatusCode::OK, "{prot}");
    assert_eq!(prot["required_pull_request_reviews"]["required_approving_review_count"], 2);
    assert_eq!(prot["required_status_checks"]["contexts"][0], "ci");
    assert_eq!(prot["enforce_admins"]["enabled"], true);

    let (s, rulesets) = b.send("GET", "/repos/octo/hello/rulesets", t, None).await;
    assert_eq!(s, StatusCode::OK, "{rulesets}");
    assert_eq!(rulesets[0]["name"], "no deletes", "{rulesets}");
    let tags = rulesets[1]["id"].as_u64().unwrap();
    let (s, rs) = b.send("GET", &format!("/repos/octo/hello/rulesets/{tags}"), t, None).await;
    assert_eq!(s, StatusCode::OK, "{rs}");
    assert_eq!(rs["current_user_can_bypass"], "always", "the owner holds the write role's bypass: {rs}");
    let id = rulesets[0]["id"].as_u64().unwrap();
    let (s, rs) = b.send("GET", &format!("/repos/octo/hello/rulesets/{id}"), t, None).await;
    assert_eq!(s, StatusCode::OK, "{rs}");
    assert_eq!(rs["rules"][0]["type"], "deletion", "{rs}");
    assert_eq!(rs["bypass_actors"][0]["actor_type"], "OrganizationAdmin", "{rs}");
    // The rule engine enforces the stored ruleset: main cannot be deleted.
    let (s, repo) = b.send("GET", "/repos/octo/hello", t, None).await;
    assert_eq!(s, StatusCode::OK, "{repo}");
    let rid = repo["id"].as_u64().unwrap();
    let (s, del) = b.send("DELETE", &format!("/repositories/{rid}/git/refs/heads/main"), t, None).await;
    assert!(s.is_client_error() && s != StatusCode::NOT_FOUND, "deleting main must be refused by the ruleset: {s} {del}");
    let (s, main) = b.send("GET", &format!("/repositories/{rid}/git/ref/heads/main"), t, None).await;
    assert_eq!(s, StatusCode::OK, "main still exists: {main}");

    let (s, pull) = b.send("GET", "/repos/octo/hello/pulls/4", t, None).await;
    assert_eq!(s, StatusCode::OK, "{pull}");
    assert_eq!(pull["title"], "Feature");
    assert_eq!(pull["head"]["ref"], "feature");
    assert_eq!(pull["state"], "open");
    let (s, pulls) = b.send("GET", "/repos/octo/hello/pulls", t, None).await;
    assert_eq!(s, StatusCode::OK, "{pulls}");
    assert_eq!(pulls.as_array().unwrap().len(), 1, "{pulls}");
    let (s, reviews) = b.send("GET", "/repos/octo/hello/pulls/4/reviews", t, None).await;
    assert_eq!(s, StatusCode::OK, "{reviews}");
    assert_eq!(reviews[0]["body"], "looks fine", "{reviews}");
    assert_eq!(reviews[0]["state"], "COMMENTED", "{reviews}");

    let (s, merged) = b.send("GET", "/repos/octo/hello/pulls/3", t, None).await;
    assert_eq!(s, StatusCode::OK, "{merged}");
    assert_eq!(merged["merged"], true, "{merged}");
    assert!(merged["merged_at"].is_string(), "{merged}");
    assert_eq!(merged["merged_by"]["login"], "octo", "{merged}");
    let (s, closed) = b.send("GET", "/repos/octo/hello/issues/2", t, None).await;
    assert_eq!(s, StatusCode::OK, "{closed}");
    assert_eq!(closed["state"], "closed", "the merge closed the referenced issue: {closed}");
    let (s, events) = b.send("GET", "/repos/octo/hello/issues/3/events", t, None).await;
    assert_eq!(s, StatusCode::OK, "{events}");
    let merged_events = events.as_array().unwrap().iter().filter(|e| e["event"] == "merged").count();
    assert_eq!(merged_events, 1, "exactly one merged event: {events}");
}

/// `octo` and the public `octo/hello` (git in `root`), through the stores.
///
/// # Parameters:
/// - `a`: the instance.
/// - `root`: the git root.
///
/// # Returns
/// A token for `octo`.
async fn seed_octo_hello(a: &Instance, root: &Path) -> String {
    let users = a.full.core.users.as_ref().expect("users on MySQL");
    let octo = users
        .create_user(&NewUser { login: "octo".into(), account_type: AccountType::User, enterprise_managed: false })
        .await
        .unwrap();
    let repo_id = a.full.core.repos.allocate_id().await.unwrap();
    let network = a.full.core.repos.allocate_network().await.unwrap();
    bare_repo(&FlatLocator::new(root).path_for(repo_id));
    a.full.core.repos.put(Repository {
        id: repo_id,
        owner_id: octo.id.0,
        owner_login: "octo".into(),
        owner_kind: gitvault_repos::model::AccountKind::User,
        name: "hello".into(),
        description: None,
        homepage: None,
        visibility: Visibility::Public,
        archived: false,
        locked: false,
        default_branch: "main".into(),
        parent_id: None,
        network_id: network,
        active: true,
        is_template: false,
        has_issues: true,
        has_projects: true,
        has_wiki: true,
        created_at: 1_600_000_000,
        updated_at: 1_600_000_000,
        pushed_at: None,
    });
    a.token(1, octo.id.0)
}

/// The `field` of every object in `v[key]`.
fn names(v: &Value, key: &str, field: &str) -> Vec<String> {
    v[key].as_array().unwrap_or(&Vec::new()).iter().filter_map(|x| x[field].as_str().map(str::to_owned)).collect()
}

/// The writes the web app's e2e pass makes (labels, assignees, comment
/// edit, closing a pull request, repository features, rename, branch
/// protection), each read back at once and again after a rebuild; plus
/// the counters and the search index a rebuilt instance must serve.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs MySQL 8: set GITVAULT_TEST_MYSQL_URL and pass --ignored"]
async fn ui_writes_read_back_and_survive_a_rebuild() {
    {
        let pool = common::connect().await;
        let files = schema_files();
        let refs: Vec<&str> = files.iter().map(String::as_str).collect();
        common::reset(&pool, &refs).await;
    }
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    const ISSUE: &str = "/repos/octo/hello/issues/1";
    const PROTECTION: &str = "/repos/octo/hello/branches/main/protection";

    let token = {
        let a = Instance::build(root).await;
        let token = seed_octo_hello(&a, root).await;
        let t = Some(token.as_str());
        let (s, b) = a.send("POST", "/repos/octo/hello/labels", t, Some(json!({"name": "bug", "color": "d73a4a"}))).await;
        assert_eq!(s, StatusCode::CREATED, "{b}");
        let (s, b) = a.send("POST", "/repos/octo/hello/issues", t, Some(json!({"title": "One", "labels": ["bug"]}))).await;
        assert_eq!(s, StatusCode::CREATED, "{b}");
        let (s, b) = a.send("POST", "/repos/octo/hello/issues", t, Some(json!({"title": "Two"}))).await;
        assert_eq!(s, StatusCode::CREATED, "{b}");

        // Labels: remove, then re-add (the sidebar sends the whole list).
        for want in [vec![], vec!["bug"]] {
            let (s, b) = a.send("PATCH", ISSUE, t, Some(json!({ "labels": want }))).await;
            assert_eq!(s, StatusCode::OK, "{b}");
            assert_eq!(names(&a.send("GET", ISSUE, t, None).await.1, "labels", "name"), want);
        }
        // Assignees: assign, unassign, assign again.
        for want in [vec!["octo"], vec![], vec!["octo"]] {
            let (s, b) = a.send("PATCH", ISSUE, t, Some(json!({ "assignees": want }))).await;
            assert_eq!(s, StatusCode::OK, "{b}");
            assert_eq!(names(&a.send("GET", ISSUE, t, None).await.1, "assignees", "login"), want);
        }

        // A comment, edited.
        let (s, c) = a.send("POST", "/repos/octo/hello/issues/1/comments", t, Some(json!({"body": "first"}))).await;
        assert_eq!(s, StatusCode::CREATED, "{c}");
        let comment = format!("/repos/octo/hello/issues/comments/{}", c["id"].as_u64().unwrap());
        let (s, b) = a.send("PATCH", &comment, t, Some(json!({"body": "first (edited)"}))).await;
        assert_eq!(s, StatusCode::OK, "{b}");
        assert_eq!(a.send("GET", &comment, t, None).await.1["body"], "first (edited)");

        // A pull request, closed.
        let (s, b) = a
            .send("POST", "/repos/octo/hello/pulls", t, Some(json!({"title": "Close me", "head": "feature", "base": "main"})))
            .await;
        assert_eq!(s, StatusCode::CREATED, "{b}");
        assert_eq!(b["number"], 3);
        let (s, b) = a.send("PATCH", "/repos/octo/hello/pulls/3", t, Some(json!({"state": "closed"}))).await;
        assert_eq!(s, StatusCode::OK, "{b}");
        let (_, p) = a.send("GET", "/repos/octo/hello/pulls/3", t, None).await;
        assert_eq!(p["state"], "closed", "{p}");

        // Repository features, and a rename there and back.
        let (s, b) = a.send("PATCH", "/repos/octo/hello", t, Some(json!({"has_projects": false}))).await;
        assert_eq!(s, StatusCode::OK, "{b}");
        let (_, r) = a.send("GET", "/repos/octo/hello", t, None).await;
        assert_eq!(r["has_projects"], false, "{r}");
        let (s, b) = a.send("PATCH", "/repos/octo/hello", t, Some(json!({"name": "hello2"}))).await;
        assert_eq!(s, StatusCode::OK, "{b}");
        let (s, r) = a.send("GET", "/repos/octo/hello2", t, None).await;
        assert_eq!((s, r["name"].as_str()), (StatusCode::OK, Some("hello2")), "{r}");
        let (s, b) = a.send("PATCH", "/repos/octo/hello2", t, Some(json!({"name": "hello"}))).await;
        assert_eq!(s, StatusCode::OK, "{b}");
        let (s, r) = a.send("GET", "/repos/octo/hello", t, None).await;
        assert_eq!((s, r["name"].as_str()), (StatusCode::OK, Some("hello")), "{r}");

        // Branch protection: create, read, delete, read.
        let rule = json!({
            "required_status_checks": null,
            "enforce_admins": true,
            "required_pull_request_reviews": {"required_approving_review_count": 1},
            "restrictions": null
        });
        let (s, b) = a.send("PUT", PROTECTION, t, Some(rule)).await;
        assert_eq!(s, StatusCode::OK, "{b}");
        let (s, b) = a.send("GET", PROTECTION, t, None).await;
        assert_eq!(s, StatusCode::OK, "{b}");
        let (s, b) = a.send("DELETE", PROTECTION, t, None).await;
        assert_eq!(s, StatusCode::NO_CONTENT, "{b}");
        let (s, b) = a.send("GET", PROTECTION, t, None).await;
        assert_eq!(s, StatusCode::NOT_FOUND, "{b}");

        let (_, u) = a.send("GET", "/users/octo", t, None).await;
        assert_eq!(u["public_repos"], 1, "{u}");
        token
    };

    // ---- a fresh instance over the same database.
    let b = Instance::build(root).await;
    assert_eq!(b.full.reindex_search().await, 1);
    let t = Some(token.as_str());
    let (_, i) = b.send("GET", ISSUE, t, None).await;
    assert_eq!(names(&i, "labels", "name"), ["bug"], "{i}");
    assert_eq!(names(&i, "assignees", "login"), ["octo"], "{i}");
    let (_, tl) = b.send("GET", "/repos/octo/hello/issues/1/timeline", t, None).await;
    let events: Vec<&str> = tl.as_array().unwrap().iter().filter_map(|e| e["event"].as_str()).collect();
    for e in ["unlabeled", "labeled", "assigned", "unassigned", "commented"] {
        assert!(events.contains(&e), "{e} missing from {events:?}");
    }
    let (_, cs) = b.send("GET", "/repos/octo/hello/issues/1/comments", t, None).await;
    assert_eq!(cs[0]["body"], "first (edited)", "{cs}");
    let (_, p) = b.send("GET", "/repos/octo/hello/pulls/3", t, None).await;
    assert_eq!(p["state"], "closed", "{p}");
    let (s, r) = b.send("GET", "/repos/octo/hello", t, None).await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(r["has_projects"], false, "{r}");
    let (s, _) = b.send("GET", PROTECTION, t, None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (_, u) = b.send("GET", "/users/octo", t, None).await;
    assert_eq!(u["public_repos"], 1, "{u}");

    // The rebuilt search index: the repository's open issues, by label.
    let (s, found) =
        b.send("GET", "/search/issues?q=repo:octo/hello+is:issue+is:open+label:bug+author:octo", t, None).await;
    assert_eq!(s, StatusCode::OK, "{found}");
    assert_eq!(found["total_count"], 1, "{found}");
    let (_, open) = b.send("GET", "/search/issues?q=repo:octo/hello+is:issue+is:open", t, None).await;
    assert_eq!(open["total_count"], 2, "{open}");
}

/// A cookie jar over one instance's router (web sign-in).
struct Browser {
    app: axum::Router,
    jar: std::collections::BTreeMap<String, String>,
    csrf: String,
}

impl Browser {
    /// A browser without cookies.
    ///
    /// # Parameters:
    /// - `a`: the instance it talks to.
    ///
    /// # Returns
    /// The browser.
    fn new(a: &Instance) -> Self {
        Self { app: a.app.clone(), jar: Default::default(), csrf: String::new() }
    }

    /// The same cookies against another instance (a rebuilt server).
    ///
    /// # Parameters:
    /// - `a`: the instance.
    fn reconnect(&mut self, a: &Instance) {
        self.app = a.app.clone();
    }

    /// Sends one request with the jar's cookies, keeping the cookies and
    /// CSRF token of the reply.
    ///
    /// # Parameters:
    /// - `method`: the HTTP method.
    /// - `uri`: the path.
    /// - `body`: the JSON body, if any; writes carry the CSRF header.
    ///
    /// # Returns
    /// The status and the JSON body.
    async fn send(&mut self, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
        let mut req = Request::builder().method(method).uri(uri).header("x-client-ip", "10.0.0.1");
        if !self.jar.is_empty() {
            let c: Vec<String> = self.jar.iter().map(|(k, v)| format!("{k}={v}")).collect();
            req = req.header(axum::http::header::COOKIE, c.join("; "));
        }
        let req = match body {
            Some(b) => req
                .header("scoped-csrf-token", self.csrf.clone())
                .header("content-type", "application/json")
                .body(Body::from(b.to_string())),
            None => req.body(Body::empty()),
        }
        .unwrap();
        let res = self.app.clone().oneshot(req).await.unwrap();
        let status = res.status();
        for c in res.headers().get_all(axum::http::header::SET_COOKIE) {
            let c = c.to_str().unwrap();
            let (pair, attrs) = c.split_once(';').unwrap_or((c, ""));
            let (k, v) = pair.split_once('=').unwrap();
            if attrs.contains("Max-Age=0") {
                self.jar.remove(k);
            } else {
                self.jar.insert(k.into(), v.into());
            }
        }
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        if let Some(t) = body.get("csrf_token").and_then(Value::as_str) {
            self.csrf = t.to_owned();
        }
        (status, body)
    }

    /// Whether `GET /session` says signed in.
    async fn signed_in(&mut self) -> bool {
        self.send("GET", "/session", None).await.1["signed_in"] == json!(true)
    }
}

/// Sign-in settings for tests: cheap hashing, client address from
/// `X-Client-IP`.
fn signin(full: Full) -> Full {
    let mut s = gitvault_app::mount::signin::SignInSettings::for_web_base("https://gitvault.test");
    s.trust_client_ip_header = true;
    s.hash_cost = gitvault_signin::HashCost::insecure_for_tests();
    full.with_signin(s).unwrap()
}

/// Web sign-in on MySQL: the password and the session written by one
/// instance work on a rebuilt one, and sign-out there ends the session
/// for good.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs MySQL 8: set GITVAULT_TEST_MYSQL_URL and pass --ignored"]
async fn web_sessions_survive_a_rebuild() {
    {
        let pool = common::connect().await;
        let files = schema_files();
        let refs: Vec<&str> = files.iter().map(String::as_str).collect();
        common::reset(&pool, &refs).await;
    }
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    const PW: &str = "correct horse battery staple";

    let a = Instance::build_with(root, signin).await;
    let users = a.full.core.users.as_ref().expect("users on MySQL");
    let octo = users
        .create_user(&NewUser { login: "octo".into(), account_type: AccountType::User, enterprise_managed: false })
        .await
        .unwrap();
    a.full.signin.set_password(octo.id.0, PW).await.unwrap();
    let mut browser = Browser::new(&a);
    assert!(!browser.signed_in().await);
    let (s, b) = browser.send("POST", "/session", Some(json!({"login": "octo", "password": PW}))).await;
    assert!(s.is_success() || s.is_redirection(), "{s} {b}");
    assert!(browser.jar.contains_key("__Host-user_session"), "session cookie set");
    assert!(browser.signed_in().await);
    drop(a);

    // ---- rebuilt: the session still authenticates, the password still
    // signs in, and sign-out ends the server session.
    let b = Instance::build_with(root, signin).await;
    browser.reconnect(&b);
    assert!(browser.signed_in().await, "the session survives the rebuild");
    let mut other = Browser::new(&b);
    other.send("GET", "/session", None).await;
    let (s, r) = other.send("POST", "/session", Some(json!({"login": "octo", "password": PW}))).await;
    assert!(s.is_success() || s.is_redirection(), "{s} {r}");
    assert!(other.signed_in().await, "the password survives the rebuild");
    // The hash itself is in MySQL (not re-seeded): an Argon2id PHC string,
    // and a wrong password is still refused.
    let stored: Vec<u8> = sqlx::query_scalar("SELECT password_hash FROM user_password_hashes WHERE user_id = ?")
        .bind(octo.id.0)
        .fetch_one(&common::connect().await)
        .await
        .unwrap();
    let stored = String::from_utf8(stored).unwrap();
    assert!(stored.starts_with("$argon2id$") && !stored.contains(PW), "{stored}");
    let mut wrong = Browser::new(&b);
    wrong.send("GET", "/session", None).await;
    wrong.send("POST", "/session", Some(json!({"login": "octo", "password": "not-the-password"}))).await;
    assert!(!wrong.signed_in().await, "a wrong password is refused after the rebuild");
    let stolen = browser.jar.clone();
    let (s, r) = browser.send("POST", "/logout", Some(json!({}))).await;
    assert!(s.is_success() || s.is_redirection(), "{s} {r}");
    drop(b);

    let c = Instance::build_with(root, signin).await;
    let mut replay = Browser::new(&c);
    replay.jar = stolen;
    assert!(!replay.signed_in().await, "a signed-out session stays ended");
    other.reconnect(&c);
    assert!(other.signed_in().await);
}

/// Webhooks on MySQL: a hook created through the API, its queued ping and a
/// recorded attempt read back on a rebuilt instance (config decrypted with
/// the deployment's key, last response, deliveries); an edit and a delete
/// survive a rebuild too.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs MySQL 8: set GITVAULT_TEST_MYSQL_URL and pass --ignored"]
async fn webhooks_survive_a_rebuild() {
    use gitvault_core::outbox::UnixMillis;
    use gitvault_webhooks::consumer::DeliveryLog;
    use gitvault_webhooks::queue::DeliveryQueue;
    {
        let pool = common::connect().await;
        let files = schema_files();
        let refs: Vec<&str> = files.iter().map(String::as_str).collect();
        common::reset(&pool, &refs).await;
    }
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    const HOOKS: &str = "/repos/octo/hello/hooks";

    let a = Instance::build(root).await;
    let token = seed_octo_hello(&a, root).await;
    let t = Some(token.as_str());
    let body = json!({
        "config": {"url": "https://example.com/h", "content_type": "json", "secret": "s3"},
        "events": ["push", "issues"],
    });
    let (s, h) = a.send("POST", HOOKS, t, Some(body)).await;
    assert_eq!(s, StatusCode::CREATED, "{h}");
    let id = h["id"].as_u64().unwrap();
    assert_eq!(h["events"], json!(["push", "issues"]), "{h}");
    let (_, list) = a.send("GET", HOOKS, t, None).await;
    assert_eq!(list.as_array().map(Vec::len), Some(1), "{list}");
    assert_eq!(list[0]["events"], json!(["push", "issues"]), "read back at once: {list}");
    // The ping is on the MySQL queue; the worker would send it and log it.
    let queue = &a.full.repo.webhooks.queue;
    let jobs = queue.claim("test", UnixMillis::now(), std::time::Duration::from_secs(30), 10).await.unwrap();
    assert_eq!(jobs.len(), 1);
    let ping = &jobs[0];
    assert_eq!((ping.hook_id, ping.envelope.event.as_str()), (id, "ping"));
    let record = gitvault_webhooks::delivery::DeliveryRecord {
        guid: ping.envelope.guid.clone(),
        hook_id: id,
        event: "ping".into(),
        action: None,
        redelivery: false,
        url: "https://example.com/h".into(),
        status_code: 202,
        status: "OK".into(),
        request_headers: vec![("X-GitVault-Event".into(), "ping".into())],
        request_body: ping.envelope.payload.to_string().into_bytes(),
        response_headers: vec![],
        response_body: b"thanks".to_vec(),
        response_truncated: false,
        duration: std::time::Duration::from_millis(5),
    };
    a.full.repo.webhooks.log.record(&ping.envelope, &record).await.unwrap();
    assert!(queue.complete(ping.id, "test").await.unwrap());
    drop(a);

    let b = Instance::build(root).await;
    let (s, h) = b.send("GET", &format!("{HOOKS}/{id}"), t, None).await;
    assert_eq!(s, StatusCode::OK, "{h}");
    assert_eq!(h["config"]["url"], "https://example.com/h", "{h}");
    assert_eq!(h["config"]["secret"], "********", "the secret decrypts and is masked: {h}");
    assert_eq!(h["events"], json!(["push", "issues"]), "{h}");
    assert_eq!(h["last_response"]["code"], 202, "{h}");
    let (s, ds) = b.send("GET", &format!("{HOOKS}/{id}/deliveries"), t, None).await;
    assert_eq!(s, StatusCode::OK, "{ds}");
    assert_eq!(ds.as_array().map(Vec::len), Some(1), "{ds}");
    assert_eq!(ds[0]["event"], "ping", "{ds}");
    let delivery = ds[0]["id"].as_u64().unwrap();
    let (s, d) = b.send("GET", &format!("{HOOKS}/{id}/deliveries/{delivery}"), t, None).await;
    assert_eq!(s, StatusCode::OK, "{d}");
    assert_eq!(d["response"]["payload"], "thanks", "{d}");
    let (s, e) = b.send("PATCH", &format!("{HOOKS}/{id}"), t, Some(json!({"events": ["push"], "active": false}))).await;
    assert_eq!(s, StatusCode::OK, "{e}");
    drop(b);

    let c = Instance::build(root).await;
    let (_, h) = c.send("GET", &format!("{HOOKS}/{id}"), t, None).await;
    assert_eq!(h["events"], json!(["push"]), "{h}");
    assert_eq!(h["active"], false, "{h}");
    let (s, _) = c.send("DELETE", &format!("{HOOKS}/{id}"), t, None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    drop(c);

    let d = Instance::build(root).await;
    let (s, _) = d.send("GET", &format!("{HOOKS}/{id}"), t, None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (_, list) = d.send("GET", HOOKS, t, None).await;
    assert_eq!(list, json!([]));
}

/// Sends one request with a raw body and extra headers.
///
/// # Parameters:
/// - `a`: the instance.
/// - `method`: the HTTP method.
/// - `uri`: the path.
/// - `token`: the bearer token.
/// - `headers`: extra headers.
/// - `body`: the body bytes.
///
/// # Returns
/// The status and the body bytes.
async fn send_bytes(
    a: &Instance,
    method: &str,
    uri: &str,
    token: &str,
    headers: &[(&str, &str)],
    body: Vec<u8>,
) -> (StatusCode, Vec<u8>) {
    let mut req = Request::builder()
        .method(method)
        .uri(uri)
        .header("x-client-ip", "10.0.0.1")
        .header("authorization", format!("token {token}"))
        .header("content-length", body.len().to_string());
    for (k, v) in headers {
        req = req.header(*k, *v);
    }
    let res = a.app.clone().oneshot(req.body(Body::from(body)).unwrap()).await.unwrap();
    let status = res.status();
    (status, res.into_body().collect().await.unwrap().to_bytes().to_vec())
}

/// Releases on MySQL: a release, its uploaded asset (row in MySQL, content
/// under the LFS root) and the latest-release marker read back on a rebuilt
/// instance; an edit, an asset download count and a delete survive rebuilds
/// too.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs MySQL 8: set GITVAULT_TEST_MYSQL_URL and pass --ignored"]
async fn releases_and_assets_survive_a_rebuild() {
    {
        let pool = common::connect().await;
        let files = schema_files();
        let refs: Vec<&str> = files.iter().map(String::as_str).collect();
        common::reset(&pool, &refs).await;
    }
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("git");
    let lfs = tmp.path().join("lfs");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(&lfs).unwrap();
    let root = root.as_path();
    let git = |full: Full| {
        full.with_git(gitvault_app::mount::git::GitConfig { lfs_root: Some(lfs.clone()), ..Default::default() })
    };
    const RELEASES: &str = "/repos/octo/hello/releases";

    let a = Instance::build_with(root, git).await;
    let token = seed_octo_hello(&a, root).await;
    let t = Some(token.as_str());
    let (s, r) = a
        .send("POST", RELEASES, t, Some(json!({"tag_name": "v1.0.0", "target_commitish": "main", "name": "One", "body": "notes"})))
        .await;
    assert_eq!(s, StatusCode::CREATED, "{r}");
    let id = r["id"].as_u64().unwrap();
    let (s, raw) = send_bytes(
        &a,
        "POST",
        &format!("{RELEASES}/{id}/assets?name=notes.txt"),
        &token,
        &[("content-type", "text/plain")],
        b"release notes\n".to_vec(),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{}", String::from_utf8_lossy(&raw));
    let asset: Value = serde_json::from_slice(&raw).unwrap();
    let asset = asset["id"].as_u64().unwrap();
    let (_, list) = a.send("GET", RELEASES, t, None).await;
    assert_eq!(names(&json!({"r": list}), "r", "tag_name"), ["v1.0.0"], "read back at once: {list}");
    drop(a);

    let b = Instance::build_with(root, git).await;
    let (s, list) = b.send("GET", RELEASES, t, None).await;
    assert_eq!(s, StatusCode::OK, "{list}");
    assert_eq!(list.as_array().map(Vec::len), Some(1), "{list}");
    assert_eq!(list[0]["name"], "One", "{list}");
    assert_eq!(list[0]["body"], "notes", "{list}");
    assert_eq!(names(&list[0], "assets", "name"), ["notes.txt"], "{list}");
    let (s, latest) = b.send("GET", &format!("{RELEASES}/latest"), t, None).await;
    assert_eq!(s, StatusCode::OK, "{latest}");
    assert_eq!(latest["id"], id, "{latest}");
    let (s, tag) = b.send("GET", &format!("{RELEASES}/tags/v1.0.0"), t, None).await;
    assert_eq!(s, StatusCode::OK, "{tag}");
    let (s, bytes) = send_bytes(
        &b,
        "GET",
        &format!("{RELEASES}/assets/{asset}"),
        &token,
        &[("accept", "application/octet-stream")],
        Vec::new(),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{}", String::from_utf8_lossy(&bytes));
    assert_eq!(bytes, b"release notes\n", "the content survives on disk");
    let (s, e) = b.send("PATCH", &format!("{RELEASES}/{id}"), t, Some(json!({"name": "One, edited"}))).await;
    assert_eq!(s, StatusCode::OK, "{e}");
    drop(b);

    let c = Instance::build_with(root, git).await;
    let (_, r) = c.send("GET", &format!("{RELEASES}/{id}"), t, None).await;
    assert_eq!(r["name"], "One, edited", "{r}");
    assert_eq!(r["assets"][0]["download_count"], 1, "{r}");
    let (s, _) = c.send("DELETE", &format!("{RELEASES}/{id}"), t, None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    drop(c);

    let d = Instance::build_with(root, git).await;
    let (s, _) = d.send("GET", &format!("{RELEASES}/{id}"), t, None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _) = d.send("GET", &format!("{RELEASES}/assets/{asset}"), t, None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (_, list) = d.send("GET", RELEASES, t, None).await;
    assert_eq!(list, json!([]));
}

/// Commit comments on MySQL: a comment on a commit, an inline one and a
/// reaction read back on a rebuilt instance; an edit and a delete survive
/// rebuilds too.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs MySQL 8: set GITVAULT_TEST_MYSQL_URL and pass --ignored"]
async fn commit_comments_survive_a_rebuild() {
    {
        let pool = common::connect().await;
        let files = schema_files();
        let refs: Vec<&str> = files.iter().map(String::as_str).collect();
        common::reset(&pool, &refs).await;
    }
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    const COMMENTS: &str = "/repos/octo/hello/comments";

    let a = Instance::build(root).await;
    let token = seed_octo_hello(&a, root).await;
    let t = Some(token.as_str());
    let (s, commit) = a.send("GET", "/repos/octo/hello/commits/main", t, None).await;
    assert_eq!(s, StatusCode::OK, "{commit}");
    let sha = commit["sha"].as_str().unwrap().to_owned();
    let on_commit = format!("/repos/octo/hello/commits/{sha}/comments");
    let (s, c) = a.send("POST", &on_commit, t, Some(json!({"body": "Nice commit"}))).await;
    assert_eq!(s, StatusCode::CREATED, "{c}");
    let id = c["id"].as_u64().unwrap();
    let (s, r) = a.send("POST", &format!("{COMMENTS}/{id}/reactions"), t, Some(json!({"content": "heart"}))).await;
    assert_eq!(s, StatusCode::CREATED, "{r}");
    let (_, list) = a.send("GET", COMMENTS, t, None).await;
    assert_eq!(names(&json!({"c": list}), "c", "body"), ["Nice commit"], "read back at once: {list}");
    drop(a);

    let b = Instance::build(root).await;
    let (s, list) = b.send("GET", &on_commit, t, None).await;
    assert_eq!(s, StatusCode::OK, "{list}");
    assert_eq!(names(&json!({"c": list}), "c", "body"), ["Nice commit"], "{list}");
    assert_eq!(list[0]["commit_id"], sha.as_str(), "{list}");
    assert_eq!(list[0]["reactions"]["heart"], 1, "{list}");
    let (_, reactions) = b.send("GET", &format!("{COMMENTS}/{id}/reactions"), t, None).await;
    assert_eq!(names(&json!({"r": reactions}), "r", "content"), ["heart"], "{reactions}");
    let (s, e) = b.send("PATCH", &format!("{COMMENTS}/{id}"), t, Some(json!({"body": "Nice commit, edited"}))).await;
    assert_eq!(s, StatusCode::OK, "{e}");
    drop(b);

    let c = Instance::build(root).await;
    let (_, got) = c.send("GET", &format!("{COMMENTS}/{id}"), t, None).await;
    assert_eq!(got["body"], "Nice commit, edited", "{got}");
    let (s, _) = c.send("DELETE", &format!("{COMMENTS}/{id}"), t, None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    drop(c);

    let d = Instance::build(root).await;
    let (s, _) = d.send("GET", &format!("{COMMENTS}/{id}"), t, None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (_, list) = d.send("GET", COMMENTS, t, None).await;
    assert_eq!(list, json!([]));
}

/// Commit statuses and deployments on MySQL: a status, a deployment and
/// its status read back on a rebuilt instance; a deleted deployment stays
/// deleted.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs MySQL 8: set GITVAULT_TEST_MYSQL_URL and pass --ignored"]
async fn statuses_and_deployments_survive_a_rebuild() {
    {
        let pool = common::connect().await;
        let files = schema_files();
        let refs: Vec<&str> = files.iter().map(String::as_str).collect();
        common::reset(&pool, &refs).await;
    }
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    const DEPLOYMENTS: &str = "/repos/octo/hello/deployments";

    let a = Instance::build(root).await;
    let token = seed_octo_hello(&a, root).await;
    let t = Some(token.as_str());
    let (_, commit) = a.send("GET", "/repos/octo/hello/commits/main", t, None).await;
    let sha = commit["sha"].as_str().unwrap().to_owned();
    let (s, st) = a
        .send("POST", &format!("/repos/octo/hello/statuses/{sha}"), t, Some(json!({"state": "success", "context": "ci"})))
        .await;
    assert_eq!(s, StatusCode::CREATED, "{st}");
    let (s, d) = a
        .send("POST", DEPLOYMENTS, t, Some(json!({"ref": "main", "environment": "staging", "required_contexts": []})))
        .await;
    assert_eq!(s, StatusCode::CREATED, "{d}");
    let id = d["id"].as_u64().unwrap();
    let (s, ds) = a.send("POST", &format!("{DEPLOYMENTS}/{id}/statuses"), t, Some(json!({"state": "success"}))).await;
    assert_eq!(s, StatusCode::CREATED, "{ds}");
    drop(a);

    let b = Instance::build(root).await;
    let (s, combined) = b.send("GET", &format!("/repos/octo/hello/commits/{sha}/status"), t, None).await;
    assert_eq!(s, StatusCode::OK, "{combined}");
    assert_eq!(combined["state"], "success", "{combined}");
    assert_eq!(names(&combined, "statuses", "context"), ["ci"], "{combined}");
    let (_, list) = b.send("GET", DEPLOYMENTS, t, None).await;
    assert_eq!(list.as_array().map(Vec::len), Some(1), "{list}");
    assert_eq!(list[0]["environment"], "staging", "{list}");
    let (_, statuses) = b.send("GET", &format!("{DEPLOYMENTS}/{id}/statuses"), t, None).await;
    assert_eq!(names(&json!({"s": statuses}), "s", "state"), ["success"], "{statuses}");
    // A successful deployment must be made inactive before it is deleted.
    let (s, ds) = b.send("POST", &format!("{DEPLOYMENTS}/{id}/statuses"), t, Some(json!({"state": "inactive"}))).await;
    assert_eq!(s, StatusCode::CREATED, "{ds}");
    let (s, body) = b.send("DELETE", &format!("{DEPLOYMENTS}/{id}"), t, None).await;
    assert_eq!(s, StatusCode::NO_CONTENT, "{body}");
    drop(b);

    let c = Instance::build(root).await;
    let (s, _) = c.send("GET", &format!("{DEPLOYMENTS}/{id}"), t, None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (_, list) = c.send("GET", DEPLOYMENTS, t, None).await;
    assert_eq!(list, json!([]));
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs MySQL 8: set GITVAULT_TEST_MYSQL_URL and pass --ignored"]
async fn repo_settings_and_admin_survive_a_rebuild() {
    {
        let pool = common::connect().await;
        let files = schema_files();
        let refs: Vec<&str> = files.iter().map(String::as_str).collect();
        common::reset(&pool, &refs).await;
    }
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    const REPO: &str = "/repos/octo/hello";
    const KEY: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl";

    let a = Instance::build(root).await;
    let token = seed_octo_hello(&a, root).await;
    let t = Some(token.as_str());
    let (s, r) = a
        .send(
            "PATCH",
            REPO,
            t,
            Some(json!({"allow_merge_commit": false, "allow_auto_merge": true, "delete_branch_on_merge": true,
                        "squash_merge_commit_title": "PR_TITLE", "squash_merge_commit_message": "BLANK"})),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{r}");
    let (s, r) = a.send("PUT", "/user/starred/octo/hello", t, None).await;
    assert_eq!(s, StatusCode::NO_CONTENT, "{r}");
    let (s, r) = a.send("PUT", &format!("{REPO}/topics"), t, Some(json!({"names": ["rust", "mysql"]}))).await;
    assert_eq!(s, StatusCode::OK, "{r}");
    let (s, link) = a
        .send("POST", &format!("{REPO}/autolinks"), t, Some(json!({"key_prefix": "TICKET-", "url_template": "https://t.example.com/<num>"})))
        .await;
    assert_eq!(s, StatusCode::CREATED, "{link}");
    let (s, key) = a.send("POST", &format!("{REPO}/keys"), t, Some(json!({"title": "deploy", "key": KEY}))).await;
    assert_eq!(s, StatusCode::CREATED, "{key}");
    drop(a);

    let b = Instance::build(root).await;
    let (_, r) = b.send("GET", REPO, t, None).await;
    assert_eq!(r["allow_merge_commit"], false, "{r}");
    assert_eq!(r["allow_auto_merge"], true, "{r}");
    assert_eq!(r["delete_branch_on_merge"], true, "{r}");
    assert_eq!(r["squash_merge_commit_title"], "PR_TITLE", "{r}");
    assert_eq!(r["squash_merge_commit_message"], "BLANK", "{r}");
    let (s, _) = b.send("GET", "/user/starred/octo/hello", t, None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (_, topics) = b.send("GET", &format!("{REPO}/topics"), t, None).await;
    assert_eq!(topics["names"], json!(["rust", "mysql"]), "{topics}");
    let (_, links) = b.send("GET", &format!("{REPO}/autolinks"), t, None).await;
    assert_eq!(names(&json!({"l": links}), "l", "key_prefix"), ["TICKET-"], "{links}");
    let (_, keys) = b.send("GET", &format!("{REPO}/keys"), t, None).await;
    assert_eq!(names(&json!({"k": keys}), "k", "title"), ["deploy"], "{keys}");
    let (s, r) = b.send("PATCH", REPO, t, Some(json!({"allow_merge_commit": true}))).await;
    assert_eq!(s, StatusCode::OK, "{r}");
    let (s, _) = b.send("DELETE", "/user/starred/octo/hello", t, None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, _) = b.send("DELETE", &format!("{REPO}/keys/{}", key["id"]), t, None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    drop(b);

    let c = Instance::build(root).await;
    let (_, r) = c.send("GET", REPO, t, None).await;
    assert_eq!(r["allow_merge_commit"], true, "{r}");
    let (s, _) = c.send("GET", "/user/starred/octo/hello", t, None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (_, keys) = c.send("GET", &format!("{REPO}/keys"), t, None).await;
    assert_eq!(keys, json!([]));
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs MySQL 8: set GITVAULT_TEST_MYSQL_URL and pass --ignored"]
async fn pages_site_survives_a_rebuild() {
    {
        let pool = common::connect().await;
        let files = schema_files();
        let refs: Vec<&str> = files.iter().map(String::as_str).collect();
        common::reset(&pool, &refs).await;
    }
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    const PAGES: &str = "/repos/octo/hello/pages";

    let a = Instance::build(root).await;
    let token = seed_octo_hello(&a, root).await;
    let t = Some(token.as_str());
    let (s, site) = a.send("POST", PAGES, t, Some(json!({"source": {"branch": "main", "path": "/"}}))).await;
    assert_eq!(s, StatusCode::CREATED, "{site}");
    let (s, r) = a.send("POST", &format!("{PAGES}/builds"), t, None).await;
    assert_eq!(s, StatusCode::CREATED, "{r}");
    drop(a);

    let b = Instance::build(root).await;
    let (s, got) = b.send("GET", PAGES, t, None).await;
    assert_eq!(s, StatusCode::OK, "{got}");
    assert_eq!(got["source"]["branch"], "main", "{got}");
    assert_eq!(got["build_type"], site["build_type"], "{got}");
    let (s, body) = b.send("DELETE", PAGES, t, None).await;
    assert_eq!(s, StatusCode::NO_CONTENT, "{body}");
    drop(b);

    let c = Instance::build(root).await;
    let (s, _) = c.send("GET", PAGES, t, None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

/// What a merged pull request must look like: closed, merged, closed when
/// merged; the referenced issue closed; one `merged` event.
async fn assert_merged_pull(i: &Instance, t: Option<&str>) {
    let (s, pr) = i.send("GET", "/repos/octo/hello/pulls/3", t, None).await;
    assert_eq!(s, StatusCode::OK, "{pr}");
    assert_eq!(pr["merged"], true, "{pr}");
    assert_eq!(pr["state"], "closed", "a merged pull request is closed: {pr}");
    assert!(pr["merged_at"].is_string(), "{pr}");
    assert_eq!(pr["closed_at"], pr["merged_at"], "{pr}");
    let (_, all) = i.send("GET", "/repos/octo/hello/pulls?state=all", t, None).await;
    let states: Vec<(u64, String)> = all
        .as_array()
        .unwrap()
        .iter()
        .map(|p| (p["number"].as_u64().unwrap(), p["state"].as_str().unwrap().to_owned()))
        .collect();
    assert_eq!(states, [(3, "closed".to_owned())], "{all}");
    let (_, open) = i.send("GET", "/repos/octo/hello/pulls", t, None).await;
    assert_eq!(open, json!([]), "{open}");
    let (_, closed) = i.send("GET", "/repos/octo/hello/pulls?state=closed", t, None).await;
    assert_eq!(closed.as_array().map(Vec::len), Some(1), "{closed}");
    let (_, issue) = i.send("GET", "/repos/octo/hello/issues/3", t, None).await;
    assert_eq!(issue["state"], "closed", "{issue}");
    let (_, referenced) = i.send("GET", "/repos/octo/hello/issues/2", t, None).await;
    assert_eq!(referenced["state"], "closed", "{referenced}");
    let (_, open_issues) = i.send("GET", "/repos/octo/hello/issues", t, None).await;
    assert_eq!(names(&json!({"i": open_issues}), "i", "title"), ["Stays open"], "{open_issues}");
    // Issue counts (`open_issues_count` is not computed yet, see body.rs):
    // the closed list holds the referenced issue and the pull request.
    let (_, closed_issues) = i.send("GET", "/repos/octo/hello/issues?state=closed", t, None).await;
    let mut numbers: Vec<u64> = closed_issues.as_array().unwrap().iter().filter_map(|x| x["number"].as_u64()).collect();
    numbers.sort_unstable();
    assert_eq!(numbers, [2, 3], "{closed_issues}");
    let (_, events) = i.send("GET", "/repos/octo/hello/issues/3/events", t, None).await;
    let kinds: Vec<&str> = events.as_array().unwrap().iter().filter_map(|e| e["event"].as_str()).collect();
    assert_eq!(kinds.iter().filter(|k| **k == "merged").count(), 1, "{events}");
    assert_eq!(kinds.iter().filter(|k| **k == "closed").count(), 1, "{events}");
    assert!(!kinds.contains(&"reopened"), "{events}");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs MySQL 8: set GITVAULT_TEST_MYSQL_URL and pass --ignored"]
async fn merged_pull_request_is_closed_and_survives_a_rebuild() {
    {
        let pool = common::connect().await;
        let files = schema_files();
        let refs: Vec<&str> = files.iter().map(String::as_str).collect();
        common::reset(&pool, &refs).await;
    }
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();

    let a = Instance::build(root).await;
    let token = seed_octo_hello(&a, root).await;
    let t = Some(token.as_str());
    for title in ["Stays open", "Close me"] {
        let (s, b) = a.send("POST", "/repos/octo/hello/issues", t, Some(json!({"title": title}))).await;
        assert_eq!(s, StatusCode::CREATED, "{b}");
    }
    let (s, b) = a
        .send("POST", "/repos/octo/hello/pulls", t, Some(json!({"title": "Ship it", "head": "feature", "base": "main", "body": "Closes #2"})))
        .await;
    assert_eq!(s, StatusCode::CREATED, "{b}");
    assert_eq!(b["number"], 3);
    let (s, b) = a.send("POST", "/repos/octo/hello/pulls/3/reviews", t, Some(json!({"event": "COMMENT", "body": "ok"}))).await;
    assert!(s.is_success(), "{s} {b}");
    // A read that started before the merge (a branch sync or mergeability
    // check on the pull request page) writes its open snapshot after it.
    let (_, repo) = a.send("GET", "/repos/octo/hello", t, None).await;
    let repo_id = gitvault_core::ids::RepoId::new(repo["id"].as_u64().unwrap()).unwrap();
    let pulls = &a.full.collab.pulls;
    let mut stale = gitvault_pulls::ports::PullStore::get(pulls, repo_id, gitvault_issues::ids::IssueNumber(3)).await.unwrap().unwrap();
    assert!(stale.issue_open);
    let (s, b) = a.send("PUT", "/repos/octo/hello/pulls/3/merge", t, Some(json!({"merge_method": "merge"}))).await;
    assert_eq!(s, StatusCode::OK, "{b}");
    assert_eq!(b["merged"], true, "{b}");
    stale.mergeable = None;
    gitvault_api_pulls::PullQueries::update(pulls, &stale).await.unwrap();
    assert_merged_pull(&a, t).await;
    drop(a);

    let b = Instance::build(root).await;
    assert_merged_pull(&b, t).await;
}
