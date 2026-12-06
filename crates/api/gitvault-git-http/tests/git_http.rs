//! End-to-end tests: real bare repositories, the real git client, the real
//! token authenticator, `CredentialAuthorizer` and the git CLI ref store.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gitvault_auth::format::generate_oauth;
use gitvault_auth::{MemTokenStore, StoredToken, TokenAccess, TokenAuthenticator, TokenKind, TokenStore};
use gitvault_core::auth::{Action, CredentialAuthorizer, RepoFacts};
use gitvault_core::ids::RepoId;
use gitvault_core::memory::{
    FailClosedStatusChecks, MemDb, MemGrants, MemHooks, MemProtections, MemReconcile, MemRepoFacts, MemRulesets,
};
use gitvault_core::outbox::OutboxPayload;
use gitvault_core::ports::RepoInfo;
use gitvault_core::protection::BranchProtection;
use gitvault_git::runner::GitRunner;
use gitvault_git::{FlatLocator, GitCli};
use gitvault_git_http::{routes, GitGuards, GitHttpBackend, GitHttpSettings, GitRepo};
use gitvault_git_transport::GitTransport;

const OWNER_ID: u64 = 1;
const WRITER: u64 = 2;
const READER: u64 = 3;
const PUBLIC: u64 = 10;
const PRIVATE: u64 = 11;

struct Backend {
    transport: GitTransport<FlatLocator>,
    refs: GitCli<FlatLocator>,
    tx: MemDb,
    reconcile: MemReconcile,
    authz: CredentialAuthorizer<MemGrants, MemRepoFacts>,
    authn: TokenAuthenticator<MemTokenStore>,
    protections: MemProtections,
    hooks: MemHooks,
    rulesets: MemRulesets,
    checks: FailClosedStatusChecks,
    settings: GitHttpSettings,
    repos: Vec<GitRepo>,
    logins: HashMap<u64, String>,
    suspended: Vec<u64>,
    guards: GitGuards,
}

impl GitHttpBackend for Backend {
    type Locator = FlatLocator;
    type Refs = GitCli<FlatLocator>;
    type Tx = MemDb;
    type Reconcile = MemReconcile;
    type Authz = CredentialAuthorizer<MemGrants, MemRepoFacts>;
    type Authn = TokenAuthenticator<MemTokenStore>;
    type Protections = MemProtections;
    type Hooks = MemHooks;
    type Rulesets = MemRulesets;
    type StatusChecks = FailClosedStatusChecks;

    fn transport(&self) -> &GitTransport<FlatLocator> {
        &self.transport
    }
    fn refs(&self) -> &Self::Refs {
        &self.refs
    }
    fn tx(&self) -> &MemDb {
        &self.tx
    }
    fn reconcile(&self) -> &MemReconcile {
        &self.reconcile
    }
    fn authz(&self) -> &Self::Authz {
        &self.authz
    }
    fn authn(&self) -> &Self::Authn {
        &self.authn
    }
    fn protections(&self) -> &MemProtections {
        &self.protections
    }
    fn hooks(&self) -> &MemHooks {
        &self.hooks
    }
    fn rulesets(&self) -> &MemRulesets {
        &self.rulesets
    }
    fn status_checks(&self) -> &FailClosedStatusChecks {
        &self.checks
    }
    fn settings(&self) -> &GitHttpSettings {
        &self.settings
    }
    async fn resolve(&self, owner: &str, name: &str) -> Option<GitRepo> {
        self.repos
            .iter()
            .find(|r| r.info.owner_login.eq_ignore_ascii_case(owner) && r.info.name.eq_ignore_ascii_case(name))
            .cloned()
    }
    async fn login(&self, actor_id: u64) -> Option<String> {
        self.logins.get(&actor_id).cloned()
    }
    async fn suspended(&self, user_id: u64) -> bool {
        self.suspended.contains(&user_id)
    }
    fn guards(&self) -> &GitGuards {
        &self.guards
    }
}

struct World {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    backend: Arc<Backend>,
    base: String,
    /// `repo` scope.
    writer_token: String,
    /// `repo` + `workflow` scopes.
    workflow_token: String,
    reader_token: String,
}

fn git_env(cmd: &mut std::process::Command, home: &Path) {
    cmd.env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("HOME", home)
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@example.invalid")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@example.invalid")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE");
}

/// Runs git (the client) in `dir`; returns (success, stdout, stderr).
fn git(dir: &Path, home: &Path, args: &[&str]) -> (bool, String, String) {
    let mut cmd = std::process::Command::new("git");
    cmd.current_dir(dir).args(args);
    git_env(&mut cmd, home);
    let out = cmd.output().unwrap();
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

fn git_ok(dir: &Path, home: &Path, args: &[&str]) -> String {
    let (ok, out, err) = git(dir, home, args);
    assert!(ok, "git {args:?} failed:\n{err}");
    out
}

fn token(store: &MemTokenStore, id: u64, actor: u64, scopes: &[&str]) -> String {
    let t = generate_oauth(TokenKind::ClassicPat);
    store
        .insert(StoredToken {
            id,
            actor_id: actor,
            kind: TokenKind::ClassicPat,
            hashed_token: t.hashed.clone(),
            token_last_eight: t.last_eight.clone(),
            access: TokenAccess::Scopes(scopes.iter().map(|s| s.to_string()).collect()),
            expires_at: None,
            accessed_at: None,
            created_at: 0,
            app_token_expiration_enabled: false,
        })
        .unwrap();
    t.raw
}

fn repo(id: u64, name: &str, public: bool) -> GitRepo {
    GitRepo {
        info: RepoInfo {
            id: RepoId::new(id).unwrap(),
            owner_login: "acme".into(),
            name: name.into(),
            default_branch: "main".into(),
            archived: false,
            locked: false,
            merge_queue_enabled: false,
        },
        owner_id: OWNER_ID,
        public,
    }
}

/// A bare repository `<root>/<id>.git` with one commit on `main`.
fn seed(root: &Path, home: &Path, id: u64) {
    let bare = root.join(format!("{id}.git"));
    git_ok(root, home, &["init", "-q", "--bare", "-b", "main", bare.to_str().unwrap()]);
    let work = root.join(format!("seed-{id}"));
    git_ok(root, home, &["init", "-q", "-b", "main", work.to_str().unwrap()]);
    std::fs::write(work.join("README.md"), "hello\n").unwrap();
    git_ok(&work, home, &["add", "."]);
    git_ok(&work, home, &["commit", "-q", "-m", "init"]);
    git_ok(&work, home, &["push", "-q", bare.to_str().unwrap(), "main"]);
}

async fn world(configure: impl FnOnce(&mut Backend)) -> World {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("repos");
    std::fs::create_dir(&root).unwrap();
    seed(&root, tmp.path(), PUBLIC);
    seed(&root, tmp.path(), PRIVATE);

    let grants = MemGrants::default();
    let facts = MemRepoFacts::default();
    for (id, public) in [(PUBLIC, true), (PRIVATE, false)] {
        let rid = RepoId::new(id).unwrap();
        facts.insert(RepoFacts { id: rid, public, owner_id: OWNER_ID, owner_is_org: true });
        grants.grant(WRITER, Action::WriteRef, rid);
        grants.grant(READER, Action::ReadRefs, rid);
        if public {
            grants.make_public(rid);
        }
    }
    let store = MemTokenStore::new();
    let writer_token = token(&store, 1, WRITER, &["repo"]);
    let workflow_token = token(&store, 2, WRITER, &["repo", "workflow"]);
    let reader_token = token(&store, 3, READER, &["repo"]);
    let locator = FlatLocator::new(&root);
    let mut backend = Backend {
        transport: GitTransport::new(GitRunner::new("git"), locator.clone()),
        refs: GitCli::new(locator),
        tx: MemDb::default(),
        reconcile: MemReconcile::default(),
        authz: CredentialAuthorizer::new(grants, facts),
        authn: TokenAuthenticator::new(store),
        protections: MemProtections::default(),
        hooks: MemHooks::default(),
        rulesets: MemRulesets::default(),
        checks: FailClosedStatusChecks,
        settings: GitHttpSettings {
            web_base: "https://gitvault.example".into(),
            docs_base: "https://docs.gitvault.example".into(),
            ..GitHttpSettings::default()
        },
        repos: vec![repo(PUBLIC, "public", true), repo(PRIVATE, "private", false)],
        logins: HashMap::from([(WRITER, "writer".to_string()), (READER, "reader".to_string())]),
        suspended: Vec::new(),
        guards: GitGuards::new(8),
    };
    configure(&mut backend);
    let backend = Arc::new(backend);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let app = routes(backend.clone());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    World { root, backend, base, writer_token, workflow_token, reader_token, _tmp: tmp }
}

impl World {
    fn home(&self) -> &Path {
        self._tmp.path()
    }

    /// The remote URL, with the token as the Basic password when given.
    fn url(&self, name: &str, token: Option<&str>) -> String {
        match token {
            Some(t) => self.base.replacen("http://", &format!("http://x-access-token:{t}@"), 1) + &format!("/acme/{name}.git"),
            None => format!("{}/acme/{name}.git", self.base),
        }
    }

    async fn git(&self, dir: &Path, args: &[&str]) -> (bool, String, String) {
        let (dir, home) = (dir.to_owned(), self.home().to_owned());
        let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        tokio::task::spawn_blocking(move || {
            let a: Vec<&str> = args.iter().map(String::as_str).collect();
            git(&dir, &home, &a)
        })
        .await
        .unwrap()
    }

    async fn clone(&self, name: &str, token: Option<&str>, into: &str) -> (bool, String) {
        let url = self.url(name, token);
        let (ok, _, err) = self.git(self.home(), &["clone", "-q", &url, into]).await;
        (ok, err)
    }

    fn bare(&self, id: u64) -> PathBuf {
        self.root.join(format!("{id}.git"))
    }

    fn rev(&self, id: u64, rev: &str) -> Option<String> {
        let (ok, out, _) = git(&self.bare(id), self.home(), &["rev-parse", "--verify", "-q", rev]);
        ok.then(|| out.trim().to_owned())
    }

    fn has_object(&self, id: u64, oid: &str) -> bool {
        git(&self.bare(id), self.home(), &["cat-file", "-e", oid]).0
    }

    fn quarantines_left(&self, id: u64) -> usize {
        std::fs::read_dir(self.bare(id).join("objects"))
            .unwrap()
            .filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().starts_with("tmp_objdir"))
            .count()
    }

    /// Clones `name` with the writer token and commits `file` on a new
    /// branch `branch` (from `main`). Returns the work tree and the commit.
    async fn commit(&self, name: &str, token: &str, dir: &str, branch: &str, file: &str) -> (PathBuf, String) {
        let work = self.home().join(dir);
        if !work.exists() {
            let (ok, err) = self.clone(name, Some(token), dir).await;
            assert!(ok, "clone failed: {err}");
        }
        git_ok(&work, self.home(), &["checkout", "-q", "-B", branch, "origin/main"]);
        let path = work.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, format!("{branch} {file}\n")).unwrap();
        git_ok(&work, self.home(), &["add", "."]);
        git_ok(&work, self.home(), &["commit", "-q", "-m", &format!("{branch}: {file}")]);
        let oid = git_ok(&work, self.home(), &["rev-parse", "HEAD"]).trim().to_owned();
        (work, oid)
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn anonymous_clone_of_a_public_repository() {
    let w = world(|_| {}).await;
    for (dir, version) in [("v0", "0"), ("v2", "2")] {
        let url = w.url("public", None);
        let proto = format!("protocol.version={version}");
        let (ok, _, err) = w.git(w.home(), &["-c", &proto, "clone", "-q", &url, dir]).await;
        assert!(ok, "protocol v{version} clone failed: {err}");
        assert_eq!(std::fs::read_to_string(w.home().join(dir).join("README.md")).unwrap(), "hello\n");
        // And a fetch through the same protocol.
        let (ok, _, err) = w.git(&w.home().join(dir), &["-c", &proto, "fetch", "-q", "origin"]).await;
        assert!(ok, "fetch failed: {err}");
    }
    // The `.git` suffix is optional.
    let url = format!("{}/acme/public", w.base);
    let (ok, _, err) = w.git(w.home(), &["clone", "-q", &url, "nosuffix"]).await;
    assert!(ok, "{err}");
}

#[tokio::test(flavor = "multi_thread")]
async fn private_repository_needs_credentials() {
    let w = world(|_| {}).await;
    // Anonymous: 401 and a challenge, so git asks for credentials.
    let (ok, err) = w.clone("private", None, "anon").await;
    assert!(!ok);
    assert!(err.contains("could not read Username") || err.contains("Authentication failed"), "{err}");

    // A password that is not a token, and a token that does not exist.
    let url = w.base.replacen("http://", "http://writer:hunter2@", 1) + "/acme/private.git";
    let (ok, _, err) = w.git(w.home(), &["clone", "-q", &url, "pw"]).await;
    assert!(!ok);
    assert!(err.contains("Invalid username or token. Password authentication is not supported for Git operations."), "{err}");
    let bogus = "ghp_000000000000000000000000000000000000";
    let (ok, err) = w.clone("private", Some(bogus), "bogus").await;
    assert!(!ok && err.contains("Invalid username or token."), "{err}");

    // A valid token of a user without access: not found.
    let store = w.backend.authn.store();
    let stranger = token(store, 9, 99, &["repo"]);
    let (ok, err) = w.clone("private", Some(&stranger), "stranger").await;
    assert!(!ok);
    assert!(err.contains("Repository not found.") && err.contains("not found"), "{err}");

    // The reader can clone, but not push.
    let (ok, err) = w.clone("private", Some(&w.reader_token), "reader").await;
    assert!(ok, "{err}");
    let (ok, _, err) = w.git(&w.home().join("reader"), &["push", "-q", "origin", "HEAD:refs/heads/x"]).await;
    assert!(!ok);
    assert!(err.contains("Write access to repository not granted."), "{err}");
    // On a public repository the message names the user.
    let (ok, err) = w.clone("public", Some(&w.reader_token), "reader-pub").await;
    assert!(ok, "{err}");
    let (ok, _, err) = w.git(&w.home().join("reader-pub"), &["push", "-q", "origin", "HEAD:refs/heads/x"]).await;
    assert!(!ok);
    assert!(err.contains("Permission to acme/public.git denied to reader."), "{err}");

    // Anonymous pushes to a public repository are challenged too.
    let (ok, err) = w.clone("public", None, "anon-pub").await;
    assert!(ok, "{err}");
    let (ok, _, err) = w.git(&w.home().join("anon-pub"), &["push", "-q", "origin", "HEAD:refs/heads/x"]).await;
    assert!(!ok);
    assert!(err.contains("could not read Username") || err.contains("Authentication failed"), "{err}");
    assert!(w.backend.tx.records().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn push_creates_a_branch_and_writes_history_and_outbox() {
    let w = world(|_| {}).await;
    let (work, oid) = w.commit("private", &w.writer_token, "work", "topic", "src/lib.rs").await;
    let (ok, _, err) = w.git(&work, &["push", "origin", "topic"]).await;
    assert!(ok, "{err}");
    assert!(err.contains("[new branch]"), "{err}");
    assert_eq!(w.rev(PRIVATE, "refs/heads/topic").as_deref(), Some(oid.as_str()));
    assert!(w.has_object(PRIVATE, &oid));
    assert_eq!(w.quarantines_left(PRIVATE), 0);

    let records = w.backend.tx.records();
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].ref_name.as_str(), "refs/heads/topic");
    assert!(records[0].before.is_zero());
    assert_eq!(records[0].after.as_str(), oid);
    let outbox = w.backend.tx.outbox();
    assert_eq!(outbox.len(), 1);
    assert_eq!(outbox[0].actor, Some(WRITER));
    assert!(matches!(&outbox[0].payload, OutboxPayload::RefUpdated { ref_name, .. } if ref_name.as_str() == "refs/heads/topic"));
    // Hooks ran once, on the real write.
    assert_eq!(w.backend.hooks.calls(), 1);

    // A fast-forward update and a delete.
    std::fs::write(work.join("src/lib.rs"), "v2\n").unwrap();
    git_ok(&work, w.home(), &["commit", "-qam", "v2"]);
    let (ok, _, err) = w.git(&work, &["push", "-q", "origin", "topic"]).await;
    assert!(ok, "{err}");
    let (ok, _, err) = w.git(&work, &["push", "-q", "origin", "--delete", "topic"]).await;
    assert!(ok, "{err}");
    assert_eq!(w.rev(PRIVATE, "refs/heads/topic"), None);
    assert_eq!(w.backend.tx.records().len(), 3);
}

#[tokio::test(flavor = "multi_thread")]
async fn push_to_a_protected_branch_is_rejected_with_the_legacy_message() {
    let w = world(|b| {
        let mut p = BranchProtection::new(1, "main");
        p.authorized_actors = Some([OWNER_ID].into());
        b.protections.add(RepoId::new(PRIVATE).unwrap(), p);
    })
    .await;
    let before = w.rev(PRIVATE, "refs/heads/main").unwrap();
    let (work, oid) = w.commit("private", &w.writer_token, "work", "main", "change.txt").await;
    let (ok, _, err) = w.git(&work, &["push", "origin", "main"]).await;
    assert!(!ok);
    assert!(err.contains("remote: error: GH006: Protected branch update failed for refs/heads/main."), "{err}");
    assert!(
        err.contains("remote: error: You're not authorized to push to this branch. Visit https://docs.gitvault.example/repositories/"),
        "{err}"
    );
    assert!(err.contains("! [remote rejected] main -> main (protected branch hook declined)"), "{err}");
    assert_eq!(w.rev(PRIVATE, "refs/heads/main").as_deref(), Some(before.as_str()));
    // Nothing succeeded, so nothing was migrated.
    assert!(!w.has_object(PRIVATE, &oid));
    assert_eq!(w.quarantines_left(PRIVATE), 0);
    assert!(w.backend.tx.records().is_empty());
    assert_eq!(w.backend.hooks.calls(), 0);

    // Deleting the default branch is refused by policy.
    let (ok, _, err) = w.git(&work, &["push", "origin", "--delete", "main"]).await;
    assert!(!ok);
    assert!(err.contains("refusing to delete the current branch: refs/heads/main"), "{err}");
}

#[tokio::test(flavor = "multi_thread")]
async fn non_fast_forward_is_rejected() {
    let w = world(|b| {
        let mut p = BranchProtection::new(1, "release");
        p.block_force_pushes = Some(Default::default());
        b.protections.add(RepoId::new(PRIVATE).unwrap(), p);
    })
    .await;
    // Create `release` and `scratch` at a commit, then rewrite it.
    let (work, _) = w.commit("private", &w.writer_token, "work", "release", "a.txt").await;
    let (ok, _, err) = w.git(&work, &["push", "-q", "origin", "release", "release:scratch"]).await;
    assert!(ok, "{err}");
    let pushed = w.rev(PRIVATE, "refs/heads/release").unwrap();
    git_ok(&work, w.home(), &["commit", "-q", "--amend", "-m", "rewritten"]);

    // Without --force the client refuses; with it the protection does.
    let (ok, _, err) = w.git(&work, &["push", "origin", "release"]).await;
    assert!(!ok && err.contains("non-fast-forward"), "{err}");
    let (ok, _, err) = w.git(&work, &["push", "--force", "origin", "release"]).await;
    assert!(!ok);
    assert!(err.contains("remote: error: GH006: Protected branch update failed for refs/heads/release."), "{err}");
    assert!(err.contains("remote: error: Cannot force-push to this branch"), "{err}");
    assert!(err.contains("(protected branch hook declined)"), "{err}");
    assert_eq!(w.rev(PRIVATE, "refs/heads/release").as_deref(), Some(pushed.as_str()));

    // An unprotected branch takes a force push.
    let (ok, _, err) = w.git(&work, &["push", "-q", "--force", "origin", "release:scratch"]).await;
    assert!(ok, "{err}");
    assert_ne!(w.rev(PRIVATE, "refs/heads/scratch").as_deref(), Some(pushed.as_str()));
}

#[tokio::test(flavor = "multi_thread")]
async fn workflow_files_need_the_workflow_scope() {
    let w = world(|_| {}).await;
    let (work, oid) = w.commit("private", &w.writer_token, "work", "ci", ".gitvault/workflows/ci.yml").await;
    let (ok, _, err) = w.git(&work, &["push", "origin", "ci"]).await;
    assert!(!ok);
    assert!(
        err.contains("refusing to allow a Personal Access Token to create or update workflow `.gitvault/workflows/ci.yml` without `workflow` scope"),
        "{err}"
    );
    assert_eq!(w.rev(PRIVATE, "refs/heads/ci"), None);
    assert!(!w.has_object(PRIVATE, &oid));

    // The same push with the workflow scope.
    let url = w.url("private", Some(&w.workflow_token));
    git_ok(&work, w.home(), &["remote", "set-url", "origin", &url]);
    let (ok, _, err) = w.git(&work, &["push", "-q", "origin", "ci"]).await;
    assert!(ok, "{err}");
    assert_eq!(w.rev(PRIVATE, "refs/heads/ci").as_deref(), Some(oid.as_str()));
}

#[tokio::test(flavor = "multi_thread")]
async fn atomic_push_is_all_or_nothing() {
    let w = world(|b| {
        let mut p = BranchProtection::new(1, "main");
        p.lock_branch = Some(gitvault_core::protection::Enforcement::Everyone);
        b.protections.add(RepoId::new(PRIVATE).unwrap(), p);
    })
    .await;
    let (work, feature) = w.commit("private", &w.writer_token, "work", "feature", "f.txt").await;
    git_ok(&work, w.home(), &["checkout", "-q", "-B", "main", "origin/main"]);
    std::fs::write(work.join("m.txt"), "m\n").unwrap();
    git_ok(&work, w.home(), &["add", "."]);
    git_ok(&work, w.home(), &["commit", "-qm", "m"]);
    let main_before = w.rev(PRIVATE, "refs/heads/main").unwrap();

    let (ok, _, err) = w.git(&work, &["push", "--atomic", "origin", "feature", "main"]).await;
    assert!(!ok);
    assert!(err.contains("feature -> feature (atomic transaction failed)"), "{err}");
    assert!(err.contains("main -> main (protected branch hook declined)"), "{err}");
    assert!(err.contains("Cannot change this locked branch"), "{err}");
    assert_eq!(w.rev(PRIVATE, "refs/heads/feature"), None);
    assert_eq!(w.rev(PRIVATE, "refs/heads/main").as_deref(), Some(main_before.as_str()));
    assert!(!w.has_object(PRIVATE, &feature));
    assert!(w.backend.tx.records().is_empty());

    // Without --atomic the allowed ref goes through.
    let (ok, _, err) = w.git(&work, &["push", "origin", "feature", "main"]).await;
    assert!(!ok);
    assert!(err.contains("[new branch]") && err.contains("feature -> feature"), "{err}");
    assert_eq!(w.rev(PRIVATE, "refs/heads/feature").as_deref(), Some(feature.as_str()));
    assert_eq!(w.rev(PRIVATE, "refs/heads/main").as_deref(), Some(main_before.as_str()));
    assert_eq!(w.backend.tx.records().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn atomic_push_with_a_hook_refusal_writes_nothing() {
    let w = world(|b| b.hooks.reject_when_name_contains("blocked", "custom hook says no")).await;
    let (work, _) = w.commit("private", &w.writer_token, "work", "ok-branch", "a.txt").await;
    git_ok(&work, w.home(), &["branch", "-f", "blocked"]);
    let (ok, _, err) = w.git(&work, &["push", "--atomic", "origin", "ok-branch", "blocked"]).await;
    assert!(!ok);
    assert!(err.contains("remote: custom hook says no"), "{err}");
    assert!(err.contains("blocked -> blocked (pre-receive hook declined)"), "{err}");
    assert!(err.contains("ok-branch -> ok-branch (atomic transaction failed)"), "{err}");
    assert_eq!(w.rev(PRIVATE, "refs/heads/ok-branch"), None);
    assert!(w.backend.tx.records().is_empty());

    let (ok, _, err) = w.git(&work, &["push", "origin", "ok-branch", "blocked"]).await;
    assert!(!ok, "{err}");
    assert!(w.rev(PRIVATE, "refs/heads/ok-branch").is_some());
    assert_eq!(w.rev(PRIVATE, "refs/heads/blocked"), None);
}

#[tokio::test(flavor = "multi_thread")]
async fn suspended_accounts_are_refused() {
    let w = world(|b| b.suspended.push(WRITER)).await;
    let (ok, err) = w.clone("private", Some(&w.writer_token.clone()), "s").await;
    assert!(!ok);
    assert!(err.contains("Your account is suspended."), "{err}");
}

#[tokio::test(flavor = "multi_thread")]
async fn packs_over_the_limit_are_refused_and_leave_nothing() {
    let w = world(|b| b.settings.max_pack_bytes = 64).await;
    let (work, oid) = w.commit("private", &w.writer_token, "work", "big", "big.txt").await;
    let (ok, _, err) = w.git(&work, &["push", "origin", "big"]).await;
    assert!(!ok);
    assert!(err.contains("pack exceeds maximum allowed size"), "{err}");
    assert!(w.rev(PRIVATE, "refs/heads/big").is_none());
    assert!(!w.has_object(PRIVATE, &oid));
    assert_eq!(w.quarantines_left(PRIVATE), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn busy_servers_refuse_instead_of_queueing() {
    let w = world(|b| b.guards = GitGuards::new(1)).await;
    let held = w.backend.guards().slot().expect("one slot");
    let (ok, err) = w.clone("public", None, "busy").await;
    assert!(!ok);
    assert!(err.contains("503") || err.contains("Too many git operations"), "{err}");
    drop(held);
    let (ok, err) = w.clone("public", None, "free").await;
    assert!(ok, "{err}");
}
