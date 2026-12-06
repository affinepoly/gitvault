//! Target 5b and 6: JSON request bodies through the real routers, in
//! process.
//!
//! - `lfs_batch`: `POST /lfs/{owner}/{repo}/objects/batch` over `MemLfs`
//!   (the LFS batch JSON and its schema validation).
//! - `write_endpoints`: the main write endpoints of `gitvault_app::app`
//!   (issues, pulls, contents, repository PATCH), as `tests/smoke.rs`
//!   drives them, with structurally random JSON built from each endpoint's
//!   field names.
//!
//! Property: no panic, and never a 5xx answer. Each case gets a fresh
//! application (the git repository is copied from a template built once),
//! so a failing case reproduces on its own.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, OnceLock};

use axum::body::Body;
use axum::http::{Request, StatusCode};
use base64::Engine;
use http_body_util::BodyExt;
use serde_json::{json, Map, Value};
use tower::ServiceExt;

use crate::Rng;

fn runtime() -> &'static tokio::runtime::Runtime {
    static RT: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RT.get_or_init(|| tokio::runtime::Builder::new_current_thread().enable_all().build().expect("runtime"))
}

/// Scratch space inside the workspace's `target/` (not the system temp
/// directory).
pub fn scratch() -> PathBuf {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../target/fuzz-tmp");
    std::fs::create_dir_all(&dir).expect("scratch dir");
    dir
}

async fn send(app: &axum::Router, req: Request<Body>) -> (StatusCode, String) {
    let res = app.clone().oneshot(req).await.expect("infallible");
    let status = res.status();
    let body = res.into_body().collect().await.map(|b| b.to_bytes()).unwrap_or_default();
    (status, String::from_utf8_lossy(&body).into_owned())
}

// ---- LFS ----

mod lfs {
    use super::*;
    use gitvault_blobs::MemBlobStore;
    use gitvault_core::auth::Action;
    use gitvault_core::ids::RepoId;
    use gitvault_core::memory::{MemGrants, MemTokens};
    use gitvault_core::ports::RepoInfo;
    use gitvault_git_http::GitRepo;
    use gitvault_lfs::memory::MemLfs;
    use gitvault_lfs::{LfsRepo, LfsSettings};

    pub type B = MemLfs<MemGrants, MemTokens, MemBlobStore>;

    pub fn tok(c: char) -> String {
        format!("ghp_{}", c.to_string().repeat(36))
    }

    fn repo(id: u64, name: &str, public: bool, lfs_enabled: bool) -> LfsRepo {
        LfsRepo {
            repo: GitRepo {
                info: RepoInfo {
                    id: RepoId::new(id).unwrap(),
                    owner_login: "octo".into(),
                    name: name.into(),
                    default_branch: "main".into(),
                    archived: false,
                    locked: false,
                    merge_queue_enabled: false,
                },
                owner_id: 9,
                public,
            },
            network_id: id,
            lfs_enabled,
            disabled: false,
        }
    }

    pub fn app() -> axum::Router {
        let grants = MemGrants::default();
        let id = |n| RepoId::new(n).unwrap();
        grants.grant(1, Action::WriteRef, id(42));
        grants.grant(2, Action::ReadRefs, id(42));
        grants.make_public(id(43));
        let tokens = MemTokens::default();
        tokens.insert(&tok('w'), 1);
        tokens.insert(&tok('r'), 2);
        let settings = LfsSettings {
            server_url: "https://gitvault.test".into(),
            documentation_url: "https://support.gitvault.test/contact".into(),
            enabled: true,
            token_secret: b"secret".to_vec(),
            action_ttl: 3600,
        };
        let b = Arc::new(MemLfs::new(grants, tokens, MemBlobStore::default(), settings, 1_800_000_000));
        b.add_repo(repo(42, "hello", false, true));
        b.add_repo(repo(43, "pub", true, true));
        b.add_repo(repo(44, "nolfs", false, false));
        gitvault_lfs::routes::<B>().with_state(b)
    }
}

/// `[auth, repo, body...]`.
pub fn check_lfs(input: &[u8]) {
    let (auth, repo, body) = match input {
        [a, r, rest @ ..] => (*a, *r, rest),
        _ => (0, 0, input),
    };
    let app = lfs::app();
    let repo = ["hello", "pub", "nolfs", "missing"][usize::from(repo) % 4];
    let mut req = Request::builder()
        .method("POST")
        .uri(format!("/lfs/octo/{repo}/objects/batch"))
        .header("accept", "application/vnd.git-lfs+json");
    let basic = |t: &str| format!("Basic {}", base64::engine::general_purpose::STANDARD.encode(format!("x:{t}")));
    match auth % 4 {
        0 => req = req.header("authorization", basic(&lfs::tok('w'))),
        1 => req = req.header("authorization", basic(&lfs::tok('r'))),
        2 => req = req.header("authorization", basic("ghp_nope")),
        _ => {}
    }
    let req = req.body(Body::from(body.to_vec())).unwrap();
    let (status, text) = runtime().block_on(send(&app, req));
    assert!(!status.is_server_error(), "LFS batch answered {status}: {text}");
}

// ---- structured JSON ----

fn json_string(rng: &mut Rng, field: &str) -> String {
    let pool: &[&str] = match field {
        "head" | "base" | "branch" | "default_branch" => &["main", "feature", "octo:feature", "nope", "", "refs/heads/main", "a..b", "main\u{0}"],
        "sha" => &["", "zz", "ce013625030ba8dba906f756967f9e9ca394464a", "0000000000000000000000000000000000000000"],
        "content" => &["aGVsbG8K", "", "!!!", "aGVsbG8", "====", "aGVs\nbG8K"],
        "state" => &["open", "closed", "all", "merged", ""],
        "state_reason" => &["completed", "not_planned", "reopened", "duplicate", ""],
        "visibility" => &["public", "private", "internal", "secret"],
        "email" => &["octo@example.invalid", "", "not-an-email", "a@b"],
        "date" => &["2026-01-01T00:00:00Z", "yesterday", "", "9999-99-99T99:99:99Z", "-0001-01-01T00:00:00Z"],
        "name" => &["hello", "octo", "", ".", "..", "a/b", "renamed"],
        _ => &["", "x", "octo", "mona", "bug", "🙂", "\u{0}", "<script>", "%00", "../../etc/passwd"],
    };
    let mut s = rng.pick(pool).to_string();
    if rng.one_in(12) {
        s = s.repeat(rng.len(2000).max(1));
    }
    s
}

fn json_value(rng: &mut Rng, field: &str, depth: usize, fields: &[&'static str]) -> Value {
    match rng.below(if depth > 3 { 6 } else { 9 }) {
        0 => Value::Null,
        1 => Value::Bool(rng.one_in(2)),
        2 => json!(*rng.pick(&[0i64, 1, -1, 2, 7, i64::MAX, i64::MIN, 1 << 53, 4_294_967_296])),
        3 => json!(*rng.pick(&[0.5f64, -0.0, 1e300, -1e-300, 1.0])),
        4 | 5 => Value::String(json_string(rng, field)),
        6 => Value::Array((0..rng.len(6)).map(|_| json_value(rng, field, depth + 1, fields)).collect()),
        _ => Value::Object(json_object(rng, fields, depth + 1)),
    }
}

fn json_object(rng: &mut Rng, fields: &[&'static str], depth: usize) -> Map<String, Value> {
    let mut m = Map::new();
    for _ in 0..rng.len(fields.len() + 2) {
        let key = if rng.one_in(10) { rng.pick(&["", "x", "__proto__", "TITLE", "title "]).to_string() } else { rng.pick(fields).to_string() };
        let v = json_value(rng, &key, depth, fields);
        m.insert(key, v);
    }
    m
}

/// `(method, path, fields)` of each write endpoint.
const ENDPOINTS: &[(&str, &str, &[&str])] = &[
    ("POST", "/repos/octo/hello/issues", &["title", "body", "assignee", "assignees", "milestone", "labels", "type", "state"]),
    ("PATCH", "/repos/octo/hello/issues/1", &["title", "body", "state", "state_reason", "milestone", "labels", "assignees", "assignee", "value"]),
    ("POST", "/repos/octo/hello/issues/1/comments", &["body"]),
    ("POST", "/repos/octo/hello/pulls", &["title", "head", "base", "body", "draft", "maintainer_can_modify", "issue", "head_repo"]),
    ("PATCH", "/repos/octo/hello/pulls/1", &["title", "body", "state", "base", "maintainer_can_modify"]),
    ("PUT", "/repos/octo/hello/contents/docs/new.txt", &["message", "content", "sha", "branch", "committer", "author", "name", "email", "date"]),
    ("PUT", "/repos/octo/hello/contents/README", &["message", "content", "sha", "branch", "committer", "author", "name", "email", "date"]),
    ("DELETE", "/repos/octo/hello/contents/README", &["message", "sha", "branch", "committer", "author", "name", "email"]),
    (
        "PATCH",
        "/repos/octo/hello",
        &[
            "name", "description", "homepage", "private", "visibility", "default_branch", "archived", "has_issues",
            "has_projects", "has_wiki", "is_template", "allow_merge_commit", "allow_squash_merge", "allow_rebase_merge",
            "delete_branch_on_merge", "security_and_analysis", "status", "web_commit_signoff_required",
        ],
    ),
];

/// `[endpoint, body...]`: the first byte picks the endpoint.
pub fn generate_write(rng: &mut Rng) -> Vec<u8> {
    let i = rng.below(ENDPOINTS.len());
    let mut out = vec![i as u8];
    let body = match rng.below(12) {
        0 => rng.bytes(64),
        1 => rng.pick(&[&b""[..], b"null", b"[]", b"1", b"\"x\"", b"{", b"{}}", b" \n"]).to_vec(),
        _ => Value::Object(json_object(rng, ENDPOINTS[i].2, 0)).to_string().into_bytes(),
    };
    out.extend_from_slice(&body);
    out
}

pub fn generate_lfs(rng: &mut Rng) -> Vec<u8> {
    let mut out = vec![rng.next_u64() as u8, rng.next_u64() as u8];
    let fields = &["operation", "objects", "oid", "size", "transfers", "ref", "name", "hash_algo"];
    let mut m = json_object(rng, fields, 0);
    if !rng.one_in(4) {
        m.insert("operation".into(), json!(rng.pick(&["upload", "download", "verify", ""])));
        let objs: Vec<Value> = (0..rng.len(8))
            .map(|_| {
                let oid = rng.pick(&[
                    "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824",
                    "0000000000000000000000000000000000000000000000000000000000000000",
                    "",
                    " ",
                    "ZZ",
                    "2CF24DBA5FB0A30E26E83B2AC5B9E29E1B161E5C1FA7425E73043362938B9824",
                ]);
                let size = json_value(rng, "size", 3, fields);
                if rng.one_in(6) {
                    json_value(rng, "x", 2, fields)
                } else {
                    json!({"oid": oid, "size": size})
                }
            })
            .collect();
        m.insert("objects".into(), Value::Array(objs));
    }
    let mut body = Value::Object(m).to_string().into_bytes();
    if rng.one_in(10) {
        rng.mutate(&mut body, 1 << 16);
    }
    out.extend_from_slice(&body);
    out
}

// ---- the assembled application ----

fn git(dir: &Path, args: &[&str], stdin: &str) -> String {
    use std::io::Write;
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
        .expect("git");
    child.stdin.take().unwrap().write_all(stdin.as_bytes()).unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "git {args:?}");
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

/// `octo/hello` as `gitvault-app`'s tests build it: `main` (two commits)
/// and `feature` (one ahead). Built once; cases copy it.
fn template() -> &'static PathBuf {
    static T: OnceLock<PathBuf> = OnceLock::new();
    T.get_or_init(|| {
        // Templates of earlier runs whose process is gone.
        for e in std::fs::read_dir(scratch()).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if let Some(pid) = name.strip_prefix("template-") {
                if !Path::new("/proc").join(pid).exists() {
                    let _ = std::fs::remove_dir_all(e.path());
                }
            }
        }
        let dir = scratch().join(format!("template-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(Command::new("git").args(["init", "--bare", "-q", "--initial-branch=main"]).arg(&dir).status().unwrap().success());
        let blob = git(&dir, &["hash-object", "-w", "--stdin"], "hello\n");
        let tree = git(&dir, &["mktree"], &format!("100644 blob {blob}\tREADME\n"));
        let c0 = git(&dir, &["commit-tree", &tree, "-m", "c0"], "");
        let c1 = git(&dir, &["commit-tree", &tree, "-p", &c0, "-m", "c1"], "");
        let blob2 = git(&dir, &["hash-object", "-w", "--stdin"], "feature\n");
        let tree2 = git(&dir, &["mktree"], &format!("100644 blob {blob}\tREADME\n100644 blob {blob2}\tfeature.txt\n"));
        let f1 = git(&dir, &["commit-tree", &tree2, "-p", &c1, "-m", "feature"], "");
        git(&dir, &["update-ref", "refs/heads/main", &c1], "");
        git(&dir, &["update-ref", "refs/heads/feature", &f1], "");
        dir
    })
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().flatten() {
        let target = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy_dir(&e.path(), &target);
        } else {
            std::fs::copy(e.path(), target).unwrap();
        }
    }
}

struct AppWorld {
    _tmp: tempfile::TempDir,
    app: axum::Router,
    token: String,
}

fn app_world() -> AppWorld {
    use gitvault_api::app::{AppConfig, AppState};
    use gitvault_app::{AnyHooks, Full};
    use gitvault_auth::format::{generate_oauth, TokenKind};
    use gitvault_auth::token::{StoredToken, TokenAccess};
    use gitvault_auth::TokenStore;
    use gitvault_core::ids::RepoId;
    use gitvault_git::{FlatLocator, GitCli};
    use gitvault_repos::model::{Account, NetworkId, Repository, Visibility};

    let tmp = tempfile::tempdir_in(scratch()).unwrap();
    let locator = FlatLocator::new(tmp.path());
    copy_dir(template(), &locator.path_for(RepoId::new(1).unwrap()));
    let core = AppState::new(
        GitCli::new(locator),
        AnyHooks::default(),
        AppConfig {
            api_base: "https://api.gitvault.test".into(),
            docs_base: "https://docs.gitvault.test".into(),
            web_base: "https://gitvault.test".into(),
            avatars_base: "https://avatars.gitvault.test".into(),
        },
    )
    .with_ephemeral_writes(true);
    let octo = Account::user(1, "octo");
    core.accounts.insert(octo.clone());
    core.repos.put(Repository {
        id: RepoId::new(1).unwrap(),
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
        network_id: NetworkId(1),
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
            actor_id: 1,
            kind: TokenKind::ClassicPat,
            hashed_token: t.hashed.clone(),
            token_last_eight: t.last_eight.clone(),
            access: TokenAccess::Scopes(["repo", "delete_repo", "admin:org", "user", "workflow"].iter().map(|s| s.to_string()).collect()),
            expires_at: None,
            accessed_at: None,
            created_at: 1_600_000_000,
            app_token_expiration_enabled: false,
        })
        .unwrap();
    let full = Arc::new(Full::new(core));
    AppWorld { _tmp: tmp, app: gitvault_app::app(full), token: t.raw }
}

fn request(w: &AppWorld, method: &str, uri: &str, body: Vec<u8>) -> Request<Body> {
    Request::builder()
        .method(method)
        .uri(uri)
        .header("x-client-ip", "10.0.0.1")
        .header("authorization", format!("token {}", w.token))
        .header("content-type", "application/json")
        .body(Body::from(body))
        .unwrap()
}

/// `[endpoint, body...]`.
pub fn check_write(input: &[u8]) {
    let (i, body) = match input {
        [i, rest @ ..] => (usize::from(*i) % ENDPOINTS.len(), rest),
        [] => (0, input),
    };
    let w = app_world();
    let (method, path, _) = ENDPOINTS[i];
    runtime().block_on(async {
        // Issue 1 and pull request 1 exist for the PATCH endpoints.
        for (uri, seed) in [
            ("/repos/octo/hello/issues", json!({"title": "seed"})),
            ("/repos/octo/hello/pulls", json!({"title": "Feature", "head": "feature", "base": "main"})),
        ] {
            let (status, text) = send(&w.app, request(&w, "POST", uri, seed.to_string().into_bytes())).await;
            assert_eq!(status, StatusCode::CREATED, "seeding {uri}: {text}");
        }
        let (status, text) = send(&w.app, request(&w, method, path, body.to_vec())).await;
        assert!(!status.is_server_error(), "{method} {path} answered {status}: {text}");
    });
}
