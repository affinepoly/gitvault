//! Black-box spec for the internal endpoint
//! `GET /repositories/{id}/git/extract-ref/*`, derived only from the legacy
//! source: `app/api/git_refs.rb:153-172` and
//! `lib/github/ref_sha_path_extractor.rb` (abbreviated `rspe.rb` below).
//!
//! Response on success (git_refs.rb:168-171): raw JSON, status 200,
//!   { "name_with_owner": "<owner>/<name>", "ref": <ref or sha>, "path": <string|null> }
//! No ref found: 404 "No ref found" (git_refs.rb:166).

use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt;

use gitvault_api::{router, ApiConfig, Deps};
use gitvault_core::auth::Action;
use gitvault_core::ids::RepoId;
use gitvault_core::memory::{MemDb, MemDirectory, MemGrants, MemHooks, MemProtections, MemReconcile, MemTokens};
use gitvault_core::ports::RepoInfo;
use gitvault_git::{FlatLocator, GitCli};

const API: &str = "https://api.gitvault.test";
const DOCS: &str = "https://docs.gitvault.test";
const REPO: u64 = 42;
const EMPTY_REPO: u64 = 43;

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

struct World {
    _tmp: tempfile::TempDir,
    app: axum::Router,
    /// Target of every ref.
    c0: String,
    /// Commit reachable by sha only (no ref points at it).
    c1: String,
    /// A tree object (not a commit).
    tree: String,
}

/// Repository 42 (`octo/hello`, private): refs/heads/main, refs/heads/feature/x,
/// refs/tags/feature, refs/tags/v1, all -> c0. (Branches `feature` and
/// `feature/x` cannot coexist in git, so the tag `feature` stands in.)
/// Repository 43 (`octo/empty`) exists but has no refs.
/// Tokens: `reader` (ReadRefs on 42 and 43).
fn world() -> World {
    let tmp = tempfile::tempdir().unwrap();
    let locator = FlatLocator::new(tmp.path());
    let dir = locator.path_for(RepoId::new(REPO).unwrap());
    for id in [REPO, EMPTY_REPO] {
        let d = locator.path_for(RepoId::new(id).unwrap());
        assert!(Command::new("git").args(["init", "--bare", "-q"]).arg(&d).status().unwrap().success());
    }
    let tree = git(&dir, &["mktree"], Some(""));
    let c0 = git(&dir, &["commit-tree", &tree, "-m", "c0"], None);
    let c1 = git(&dir, &["commit-tree", &tree, "-p", &c0, "-m", "c1"], None);
    for r in ["refs/heads/main", "refs/heads/feature/x", "refs/tags/feature", "refs/tags/v1"] {
        git(&dir, &["update-ref", r, &c0], None);
    }

    let directory = MemDirectory::default();
    for (id, name) in [(REPO, "hello"), (EMPTY_REPO, "empty")] {
        directory.insert(RepoInfo {
            id: RepoId::new(id).unwrap(),
            owner_login: "octo".into(),
            name: name.into(),
            default_branch: "main".into(),
            archived: false,
            locked: false,
            merge_queue_enabled: false,
        });
    }
    let grants = MemGrants::default();
    grants.grant(2, Action::ReadRefs, RepoId::new(REPO).unwrap());
    grants.grant(2, Action::ReadRefs, RepoId::new(EMPTY_REPO).unwrap());
    let tokens = MemTokens::default();
    tokens.insert("reader", 2);

    let deps = Arc::new(Deps {
        refs: GitCli::new(locator),
        tx: MemDb::default(),
        reconcile: MemReconcile::default(),
        authz: grants,
        authn: tokens,
        directory,
        protections: MemProtections::default(),
        hooks: MemHooks::default(),
        rulesets: gitvault_core::memory::MemRulesets::default(),
        config: ApiConfig { api_base: API.into(), docs_base: DOCS.into() },
    });
    World { _tmp: tmp, app: router(deps), c0, c1, tree }
}

struct Res {
    status: StatusCode,
    body: Value,
}

async fn call(w: &World, uri: &str, token: Option<&str>) -> Res {
    let mut req = Request::builder().method("GET").uri(uri);
    if let Some(t) = token {
        req = req.header("authorization", format!("token {t}"));
    }
    let res = w.app.clone().oneshot(req.body(Body::empty()).unwrap()).await.unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let body = if bytes.is_empty() { Value::Null } else { serde_json::from_slice(&bytes).unwrap() };
    Res { status, body }
}

async fn extract(w: &World, rest: &str) -> Res {
    call(w, &format!("/repositories/42/git/extract-ref/{rest}"), Some("reader")).await
}

fn ok(r: &str, path: Option<&str>) -> Value {
    json!({ "name_with_owner": "octo/hello", "ref": r, "path": path })
}

fn error(status: u16, message: &str) -> Value {
    json!({ "message": message, "documentation_url": format!("{DOCS}/rest"), "status": status.to_string() })
}

// git_refs.rb:165-171; rspe.rb:25-27 (doc example), rspe.rb:127 strips
// "refs/heads/" because the input was not fully qualified, rspe.rb:70-71
// removes "main/" from the path.
#[tokio::test]
async fn simple_branch_with_path() {
    let w = world();
    let r = extract(&w, "main/lib/foo/bar.rb").await;
    assert_eq!(r.status, 200);
    assert_eq!(r.body, ok("main", Some("lib/foo/bar.rb")));
}

// rspe.rb:59-60: ref equal to the whole input gives a null path
// (doc example rspe.rb:29-31).
#[tokio::test]
async fn branch_alone_has_null_path() {
    let w = world();
    let r = extract(&w, "main").await;
    assert_eq!((r.status, r.body), (StatusCode::OK, ok("main", None)));
}

// rspe.rb:204-211 builds candidates for every "/"-prefix and then
// `.reverse`s them, so the LONGEST existing ref wins; within one length,
// refs/heads/ precedes refs/tags/ (rspe.rb:177, 208-209).
// Candidates for "feature/x/a.txt": heads/feature/x/a.txt, tags/feature/x/a.txt,
// heads/feature/x, tags/feature/x, heads/feature, tags/feature.
// So branch feature/x beats tag feature. (Branches `feature` and `feature/x`
// cannot coexist in git, hence the tag.)
#[tokio::test]
async fn slashed_ref_longest_match_wins() {
    let w = world();
    let r = extract(&w, "feature/x/a.txt").await;
    assert_eq!(r.body, ok("feature/x", Some("a.txt")));

    // Only the shorter tag matches here (rspe.rb:153-156 returns the first hit).
    let r = extract(&w, "feature/y/a.txt").await;
    assert_eq!(r.body, ok("feature", Some("y/a.txt")));
}

// Tag lookup via the refs/tags/ prefix (rspe.rb:177) and stripping
// (rspe.rb:127).
#[tokio::test]
async fn tag_with_path() {
    let w = world();
    let r = extract(&w, "v1/docs/readme.md").await;
    assert_eq!((r.status, r.body), (StatusCode::OK, ok("v1", Some("docs/readme.md"))));
}

// rspe.rb:93-97: a 40-hex first chunk resolving to a commit is returned
// as-is (lower case, rspe.rb:118); doc example rspe.rb:37-39.
#[tokio::test]
async fn full_sha_with_path() {
    let w = world();
    let r = extract(&w, &format!("{}/lib/foo.rb", w.c1)).await;
    assert_eq!(r.body, ok(&w.c1, Some("lib/foo.rb")));
    let r = extract(&w, &w.c1.clone()).await;
    assert_eq!(r.body, ok(&w.c1, None));
}

// rspe.rb:117: a sha of a non-commit object is not accepted -> nil ->
// git_refs.rb:166.
#[tokio::test]
async fn tree_sha_is_not_a_ref() {
    let w = world();
    let r = extract(&w, &format!("{}/x", w.tree)).await;
    assert_eq!(r.body, error(404, "No ref found"));
}

// rspe.rb:126: a fully qualified input keeps the qualified name.
#[tokio::test]
async fn fully_qualified_ref_is_returned_qualified() {
    let w = world();
    let r = extract(&w, "refs/heads/main/a.txt").await;
    assert_eq!(r.body, ok("refs/heads/main", Some("a.txt")));
}

// rspe.rb:70-71: repeated slashes after the ref are swallowed and the path
// is normalised with File.expand_path ("." and ".." collapse).
#[tokio::test]
async fn path_is_normalised() {
    let w = world();
    assert_eq!(extract(&w, "main//a/./b/../c.txt").await.body, ok("main", Some("a/c.txt")));
    assert_eq!(extract(&w, "main/").await.body, ok("main", Some("")));
}

// git_refs.rb:166: no ref and no commit -> 404 "No ref found"
// (rspe.rb:33-35, 101).
#[tokio::test]
async fn unknown_ref_is_404_no_ref_found() {
    let w = world();
    let r = extract(&w, "nope/a.txt").await;
    assert_eq!(r.status, 404);
    assert_eq!(r.body, error(404, "No ref found"));
}

// git_refs.rb:162 -> repositories_dependency.rb:16.
#[tokio::test]
async fn empty_repository_is_409() {
    let w = world();
    let r = call(&w, "/repositories/43/git/extract-ref/main/a.txt", Some("reader")).await;
    assert_eq!(r.status, 409);
    assert_eq!(r.body, error(409, "Git Repository is empty."));
}

// git_refs.rb:157-160 (control_access :extract_ref, listed with the read
// actions in config/access_control/repos_access.rb:45): anonymous callers
// on a private repo get a masked 404, a bad token is 401, an unknown repo
// is 404 (find_repo!, git_refs.rb:13).
#[tokio::test]
async fn auth_failure_and_404_masking() {
    let w = world();
    let anon = call(&w, "/repositories/42/git/extract-ref/main/a.txt", None).await;
    assert_eq!(anon.body, error(404, "Not Found"));
    let bad = call(&w, "/repositories/42/git/extract-ref/main/a.txt", Some("wrong")).await;
    assert_eq!(bad.body, error(401, "Bad credentials"));
    let unknown = call(&w, "/repositories/999/git/extract-ref/main/a.txt", Some("reader")).await;
    assert_eq!(unknown.body, error(404, "Not Found"));
}

// git_refs.rb:163 reads the Sinatra splat, which is percent-decoded before
// the extractor sees it.
#[tokio::test]
async fn percent_encoded_input_is_decoded() {
    let w = world();
    assert_eq!(extract(&w, "main/a%20b.txt").await.body, ok("main", Some("a b.txt")));
    assert_eq!(extract(&w, "feature%2Fx/a.txt").await.body, ok("feature/x", Some("a.txt")));
}

// rspe.rb:47 raises InvalidPath on NUL; uncaught in git_refs.rb, so not a 200.
#[tokio::test]
async fn nul_byte_is_rejected() {
    let w = world();
    let r = extract(&w, "main/a%00b").await;
    assert_ne!(r.status, 200);
}

#[allow(dead_code)]
fn _unused(w: &World) -> &str {
    &w.c0
}
