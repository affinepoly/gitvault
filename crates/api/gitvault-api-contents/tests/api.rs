//! The write endpoints end to end: HTTP router -> UpdateRefService and the
//! git CLI on real bare repositories.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use axum::body::Body;
use axum::http::Request;
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt;

use gitvault_api::{ApiConfig, Deps};
use gitvault_api_contents::{routes, ContentsDeps};
use gitvault_core::auth::{Action, CredentialAuthorizer, CredentialGrant, CredentialKind, Principal, RepoFacts};
use gitvault_core::ids::RepoId;
use gitvault_core::memory::{
    MemDb, MemDirectory, MemGrants, MemHooks, MemProtections, MemReconcile, MemRepoFacts, MemRulesets, MemTokens,
};
use gitvault_core::ports::RepoInfo;
use gitvault_core::protection::{BranchProtection, Enforcement};
use gitvault_git::{FlatLocator, GitCli};
use gitvault_git_write::GitWriter;

type Base = Deps<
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
type TestDeps = ContentsDeps<Base, GitWriter<FlatLocator>>;

const REPO: u64 = 42;
const EMPTY: u64 = 43;
const DOCS: &str = "https://docs.gitvault.test";

fn git(dir: &Path, args: &[&str], stdin: &str) -> String {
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
    child.stdin.take().unwrap().write_all(stdin.as_bytes()).unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "git {args:?}");
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

#[derive(Debug)]
struct Tok {
    workflows: bool,
}

impl CredentialGrant for Tok {
    fn kind(&self) -> CredentialKind {
        CredentialKind::PersonalAccessToken
    }
    fn permits(&self, a: Action, _: &RepoFacts) -> bool {
        match a {
            Action::ReadRefs | Action::WriteRef => true,
            Action::WriteWorkflowRef => self.workflows,
            _ => false,
        }
    }
}

struct World {
    _tmp: tempfile::TempDir,
    dir: PathBuf,
    app: axum::Router,
    deps: Arc<TestDeps>,
    /// Blob id of `a.txt` ("a\n") on `main`.
    a_blob: String,
    main: String,
}

/// Repository 42 (`octo/hello`): `main` has `a.txt` = "a\n" and
/// `dir/b.txt` = "b\n". Repository 43 is empty. User 1 may write both.
/// Tokens: `writer` (session), `pat` (no workflow scope), `patwf`.
fn world() -> World {
    let tmp = tempfile::tempdir().unwrap();
    let locator = FlatLocator::new(tmp.path());
    let users = MemGrants::default();
    let facts = MemRepoFacts::default();
    let directory = MemDirectory::default();
    for (id, name) in [(REPO, "hello"), (EMPTY, "empty")] {
        let repo = RepoId::new(id).unwrap();
        let d = locator.path_for(repo);
        assert!(Command::new("git").args(["init", "--bare", "-q"]).arg(&d).status().unwrap().success());
        users.grant(1, Action::WriteRef, repo);
        facts.insert(RepoFacts { id: repo, public: false, owner_id: 10, owner_is_org: true });
        directory.insert(RepoInfo {
            id: repo,
            owner_login: "octo".into(),
            name: name.into(),
            default_branch: "main".into(),
            archived: false,
            locked: false,
            merge_queue_enabled: false,
        });
    }
    let dir = locator.path_for(RepoId::new(REPO).unwrap());
    let a_blob = git(&dir, &["hash-object", "-w", "--stdin"], "a\n");
    let b_blob = git(&dir, &["hash-object", "-w", "--stdin"], "b\n");
    let sub = git(&dir, &["mktree"], &format!("100644 blob {b_blob}\tb.txt\n"));
    let tree = git(&dir, &["mktree"], &format!("100644 blob {a_blob}\ta.txt\n040000 tree {sub}\tdir\n"));
    let main = git(&dir, &["commit-tree", &tree, "-m", "c0"], "");
    git(&dir, &["update-ref", "refs/heads/main", &main], "");

    let tokens = MemTokens::default();
    tokens.insert("writer", 1);
    tokens.insert_principal("pat", Principal::with_grant(1, Arc::new(Tok { workflows: false })));
    tokens.insert_principal("patwf", Principal::with_grant(1, Arc::new(Tok { workflows: true })));

    let base = Deps {
        refs: GitCli::new(locator.clone()),
        tx: MemDb::default(),
        reconcile: MemReconcile::default(),
        authz: CredentialAuthorizer::new(users, facts),
        authn: tokens,
        directory,
        protections: MemProtections::default(),
        hooks: MemHooks::default(),
        rulesets: MemRulesets::default(),
        config: ApiConfig { api_base: "https://api.gitvault.test".into(), docs_base: DOCS.into() },
    };
    let deps = Arc::new(ContentsDeps { base, writer: GitWriter::new(locator) });
    // Mounted beside the read routes, as the app would.
    let app = routes::<TestDeps>()
        .merge(gitvault_api::git_objects::routes::<TestDeps>())
        .with_state(Arc::clone(&deps));
    World { _tmp: tmp, dir, app, deps, a_blob, main }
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

fn b64(s: &str) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(s)
}

fn main_tip(w: &World) -> String {
    git(&w.dir, &["rev-parse", "refs/heads/main"], "")
}

fn show(w: &World, rev: &str) -> String {
    git(&w.dir, &["cat-file", "-p", rev], "")
}

fn error(status: u16, message: &str) -> Value {
    json!({ "message": message, "documentation_url": format!("{DOCS}/rest"), "status": status.to_string() })
}

// ------------------------------------------------------------- contents

#[tokio::test]
async fn create_update_and_delete_a_file() {
    let w = world();
    let body = json!({
        "message": "add c",
        "content": b64("c\n"),
        "committer": { "name": "Cid", "email": "cid@example.invalid", "date": "2023-11-14T22:13:20Z" },
    });
    let (status, created) = call(&w, "PUT", "/repositories/42/contents/new/c.txt", "writer", Some(body)).await;
    assert_eq!(status, 201, "{created}");
    let tip = main_tip(&w);
    assert_eq!(created["commit"]["sha"], json!(tip));
    assert_eq!(created["commit"]["message"], "add c");
    assert_eq!(created["commit"]["parents"][0]["sha"], json!(w.main));
    // A committer without an author is also the author.
    assert_eq!(created["commit"]["author"], json!({ "name": "Cid", "email": "cid@example.invalid", "date": "2023-11-14T22:13:20Z" }));
    let c_blob = git(&w.dir, &["rev-parse", "main:new/c.txt"], "");
    assert_eq!(
        created["content"],
        json!({
            "name": "c.txt",
            "path": "new/c.txt",
            "sha": c_blob,
            "size": 2,
            "url": "https://api.gitvault.test/repos/octo/hello/contents/new/c.txt?ref=main",
            "html_url": "https://gitvault.test/octo/hello/blob/main/new/c.txt",
            "git_url": format!("https://api.gitvault.test/repos/octo/hello/git/blobs/{c_blob}"),
            "download_url": "https://gitvault.test/raw/octo/hello/main/new/c.txt",
            "type": "file",
            "_links": {
                "self": "https://api.gitvault.test/repos/octo/hello/contents/new/c.txt?ref=main",
                "git": format!("https://api.gitvault.test/repos/octo/hello/git/blobs/{c_blob}"),
                "html": "https://gitvault.test/octo/hello/blob/main/new/c.txt",
            },
        })
    );
    // The ref moved through the service: one history row and one outbox event.
    assert_eq!(w.deps.base.tx.records().len(), 1);
    assert_eq!(w.deps.base.tx.outbox().len(), 1);
    // The read route still serves the same path.
    let (status, read) = call(&w, "GET", "/repositories/42/contents/new/c.txt", "writer", None).await;
    assert_eq!((status, read["sha"].clone()), (200, json!(c_blob)));

    // Update needs the current blob sha.
    let update = |sha: &str| json!({ "message": "edit a", "content": b64("A\n"), "sha": sha });
    let (status, body) = call(&w, "PUT", "/repositories/42/contents/a.txt", "writer", Some(update("deadbeef"))).await;
    assert_eq!((status, body), (409, error(409, "a.txt does not match deadbeef")));
    let (status, body) =
        call(&w, "PUT", "/repositories/42/contents/a.txt", "writer", Some(json!({ "message": "m", "content": "" }))).await;
    assert_eq!((status, body), (422, error(422, "Invalid request.\n\n\"sha\" wasn't supplied.")));
    let (status, body) = call(&w, "PUT", "/repositories/42/contents/a.txt", "writer", Some(update(&w.a_blob))).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(git(&w.dir, &["show", "main:a.txt"], ""), "A");
    // A directory is not a file.
    let (status, body) = call(&w, "PUT", "/repositories/42/contents/dir", "writer", Some(update(&w.a_blob))).await;
    assert_eq!((status, body), (422, error(422, "dir is not a file")));
    // A file cannot become a directory.
    let (status, body) = call(
        &w,
        "PUT",
        "/repositories/42/contents/a.txt/x",
        "writer",
        Some(json!({ "message": "m", "content": b64("x") })),
    )
    .await;
    assert_eq!(status, 409);
    assert_eq!(body["message"], "Sorry, a file exists where you’re trying to create a subdirectory. Choose a new path and try again.");

    // Delete, with the parameters in the query string.
    let b_blob = git(&w.dir, &["rev-parse", "main:dir/b.txt"], "");
    let uri = format!("/repositories/42/contents/dir/b.txt?message=rm&sha={b_blob}&branch=main");
    let (status, deleted) = call(&w, "DELETE", &uri, "writer", None).await;
    assert_eq!(status, 200, "{deleted}");
    assert_eq!(deleted["content"], Value::Null);
    assert_eq!(deleted["commit"]["message"], "rm");
    assert_eq!(git(&w.dir, &["ls-tree", "-r", "--name-only", "main"], ""), "a.txt\nnew/c.txt");
    let (status, body) = call(&w, "DELETE", &uri, "writer", None).await;
    assert_eq!((status, body), (404, error(404, "Not Found")));
    assert_eq!(w.deps.base.tx.records().len(), 3);
}

#[tokio::test]
async fn contents_input_errors() {
    let w = world();
    let body = || Some(json!({ "message": "m", "content": b64("x") }));
    let (status, b) = call(&w, "PUT", "/repositories/42/contents/.git/config", "writer", body()).await;
    assert_eq!(status, 422);
    assert_eq!(
        b,
        json!({
            "message": "path contains a malformed path component",
            "errors": [{ "resource": "Commit", "field": "path", "code": "invalid" }],
            "documentation_url": format!("{DOCS}/rest"),
            "status": "422",
        })
    );
    let (status, b) =
        call(&w, "PUT", "/repositories/42/contents/x", "writer", Some(json!({ "message": "m", "content": "@@" }))).await;
    assert_eq!((status, b), (422, error(422, "content is not valid Base64")));
    let (status, b) = call(
        &w,
        "PUT",
        "/repositories/42/contents/x",
        "writer",
        Some(json!({ "message": "m", "content": b64("x"), "branch": "nope" })),
    )
    .await;
    assert_eq!((status, b), (404, error(404, "Branch nope not found")));
    let (status, b) = call(
        &w,
        "PUT",
        "/repositories/42/contents/x",
        "writer",
        Some(json!({ "message": "m", "content": b64("x"), "author": { "name": "a<b", "email": "e@x" } })),
    )
    .await;
    assert_eq!(status, 422);
    assert_eq!(b["errors"][0]["message"], "name can't contain '<' or '>'");
    // Unknown and hidden repositories are 404.
    assert_eq!(call(&w, "PUT", "/repositories/99/contents/x", "writer", body()).await.0, 404);
    assert_eq!(call(&w, "PUT", "/repositories/42/contents/x", "nobody", body()).await.0, 401);
}

#[tokio::test]
async fn first_file_in_an_empty_repository_creates_the_branch() {
    let w = world();
    let body = json!({ "message": "init", "content": b64("hello\n") });
    let (status, b) = call(&w, "PUT", "/repositories/43/contents/README.md", "writer", Some(body)).await;
    assert_eq!(status, 201, "{b}");
    assert_eq!(b["commit"]["parents"], json!([]));
    assert_eq!(b["commit"]["author"]["name"], "user-1");
}

#[tokio::test]
async fn protected_branch_rejects_a_contents_write() {
    let w = world();
    w.deps.base.protections.add(
        RepoId::new(REPO).unwrap(),
        BranchProtection {
            id: 1,
            pattern: "main".into(),
            create_protected: false,
            required_linear_history: None,
            merge_queue: None,
            required_review_thread_resolution: None,
            required_deployments: None,
            required_signatures: None,
            pull_request: None,
            required_status_checks: None,
            strict_required_status_checks: true,
            required_status_check_apps: Default::default(),
            block_force_pushes: None,
            block_deletions: false,
            lock_branch: Some(Enforcement::Everyone),
            authorized_actors: None,
        },
    );
    let body = json!({ "message": "m", "content": b64("x") });
    let (status, b) = call(&w, "PUT", "/repositories/42/contents/x.txt", "writer", Some(body)).await;
    assert_eq!(status, 409);
    assert_eq!(b["message"], "Could not create file: Cannot change this locked branch");
    assert_eq!(b["documentation_url"], format!("{DOCS}/articles/about-protected-branches"));
    assert_eq!(main_tip(&w), w.main);
    assert!(w.deps.base.tx.records().is_empty());
}

#[tokio::test]
async fn workflow_files_need_the_workflow_scope() {
    let w = world();
    let body = || Some(json!({ "message": "ci", "content": b64("on: push\n") }));
    let uri = "/repositories/42/contents/.gitvault/workflows/ci.yml";
    let (status, b) = call(&w, "PUT", uri, "pat", body()).await;
    assert_eq!((status, b), (403, error(403, "Resource not accessible by personal access token")));
    assert_eq!(main_tip(&w), w.main);
    // A token may still write other files, and a token with the scope may write workflows.
    let (status, _) =
        call(&w, "PUT", "/repositories/42/contents/notes.txt", "pat", Some(json!({ "message": "m", "content": b64("n") }))).await;
    assert_eq!(status, 201);
    assert_eq!(call(&w, "PUT", uri, "patwf", body()).await.0, 201);
    // Trees are checked too.
    let tree = json!({ "tree": [{ "path": ".gitvault/workflows/x.yml", "mode": "100644", "type": "blob", "content": "x" }] });
    let (status, b) = call(&w, "POST", "/repositories/42/git/trees", "pat", Some(tree.clone())).await;
    assert_eq!((status, b["message"].clone()), (403, json!("Resource not accessible by personal access token")));
    assert_eq!(call(&w, "POST", "/repositories/42/git/trees", "patwf", Some(tree)).await.0, 201);
}

// ------------------------------------------------------------- git data

#[tokio::test]
async fn blobs_trees_commits_and_tags() {
    let w = world();
    let (status, blob) =
        call(&w, "POST", "/repositories/42/git/blobs", "writer", Some(json!({ "content": "hi\n", "encoding": "utf-8" }))).await;
    assert_eq!(status, 201);
    assert_eq!(
        blob,
        json!({
            "sha": "45b983be36b73c0788dc9cbcb76cbb80fc7bb057",
            "url": "https://api.gitvault.test/repos/octo/hello/git/blobs/45b983be36b73c0788dc9cbcb76cbb80fc7bb057",
        })
    );
    let (_, blob64) =
        call(&w, "POST", "/repositories/42/git/blobs", "writer", Some(json!({ "content": b64("hi\n"), "encoding": "base64" }))).await;
    assert_eq!(blob64["sha"], blob["sha"]);
    let (status, b) = call(&w, "POST", "/repositories/42/git/blobs", "writer", Some(json!({}))).await;
    assert_eq!(status, 422);
    assert_eq!(b["errors"], json!([{ "resource": "Blob", "field": "content", "code": "missing_field" }]));
    let (status, b) = call(&w, "POST", "/repositories/43/git/blobs", "writer", Some(json!({ "content": "x" }))).await;
    assert_eq!((status, b), (409, error(409, "Git Repository is empty.")));

    // Tree on top of main's tree: add hi.txt, delete dir/b.txt.
    let base_tree = git(&w.dir, &["rev-parse", "main^{tree}"], "");
    let tree_req = json!({
        "base_tree": base_tree,
        "tree": [
            { "path": "hi.txt", "mode": "100755", "type": "blob", "sha": blob["sha"] },
            { "path": "dir/b.txt", "mode": "100644", "type": "blob", "sha": null },
            { "path": "lib", "mode": "160000", "type": "commit", "sha": "1234567890123456789012345678901234567890" },
        ],
    });
    let (status, tree) = call(&w, "POST", "/repositories/42/git/trees", "writer", Some(tree_req)).await;
    assert_eq!(status, 201, "{tree}");
    let tree_sha = tree["sha"].as_str().unwrap().to_owned();
    let paths: Vec<&str> = tree["tree"].as_array().unwrap().iter().map(|e| e["path"].as_str().unwrap()).collect();
    assert_eq!(paths, ["a.txt", "hi.txt", "lib"]);
    assert_eq!(tree["tree"][1]["mode"], "100755");
    for (entry, message) in [
        (json!({ "path": "x", "mode": "100644" }), "Must supply either tree.sha or tree.content. Request will be rejected if both are present."),
        (json!({ "path": "x", "mode": "100600", "content": "x" }), "Must supply a valid tree.mode"),
        (json!({ "path": "/x", "mode": "100644", "content": "x" }), "tree.path cannot start with a slash"),
        (json!({ "path": "x", "mode": "040000", "content": "x" }), "A subdirectory may not have content"),
        (
            json!({ "path": "x", "mode": "100644", "type": "blob", "sha": "1111111111111111111111111111111111111111" }),
            "tree.sha 1111111111111111111111111111111111111111 is not a valid blob",
        ),
    ] {
        let (status, b) = call(&w, "POST", "/repositories/42/git/trees", "writer", Some(json!({ "tree": [entry] }))).await;
        assert_eq!((status, b["message"].clone()), (422, json!(message)));
    }
    let (status, b) = call(&w, "POST", "/repositories/42/git/trees", "writer", Some(json!({ "tree": [] }))).await;
    assert_eq!((status, b["message"].clone()), (422, json!("Invalid tree info")));
    let bad_base = json!({ "base_tree": "nope", "tree": [{ "path": "x", "mode": "100644", "content": "x" }] });
    let (status, b) = call(&w, "POST", "/repositories/42/git/trees", "writer", Some(bad_base)).await;
    assert_eq!((status, b["message"].clone()), (422, json!("base_tree is not a valid tree oid")));

    // Commit with a parent and a signature.
    let commit_req = json!({
        "message": "made by api",
        "tree": tree_sha,
        "parents": [w.main],
        "author": { "name": "Ann", "email": "ann@example.invalid", "date": "2023-11-14T23:13:20+01:00" },
        "signature": "-----BEGIN PGP SIGNATURE-----\n\nabc\n-----END PGP SIGNATURE-----\n",
    });
    let (status, commit) = call(&w, "POST", "/repositories/42/git/commits", "writer", Some(commit_req)).await;
    assert_eq!(status, 201, "{commit}");
    let sha = commit["sha"].as_str().unwrap().to_owned();
    assert_eq!(commit["tree"]["sha"], json!(tree_sha));
    assert_eq!(commit["parents"][0]["sha"], json!(w.main));
    assert_eq!(commit["author"], json!({ "name": "Ann", "email": "ann@example.invalid", "date": "2023-11-14T22:13:20Z" }));
    assert_eq!(commit["committer"], commit["author"]);
    assert_eq!(commit["verification"]["reason"], "unknown_key");
    assert!(show(&w, &sha).contains("author Ann <ann@example.invalid> 1700000000 +0100"));
    // No ref moved.
    assert_eq!(main_tip(&w), w.main);
    for (req, message) in [
        (json!({ "message": "m", "tree": blob["sha"] }), "Tree SHA is not a tree object"),
        (json!({ "message": "m", "tree": "1111111111111111111111111111111111111111" }), "Tree SHA does not exist"),
        (json!({ "message": "m", "tree": "xyz" }), "The tree parameter must be exactly 40 characters and contain only [0-9a-f]."),
        (json!({ "message": "m", "tree": tree_sha, "parents": [tree_sha] }), "Parent SHA does not exist or is not a commit object"),
        (
            json!({ "message": "m", "tree": tree_sha, "parents": ["abc"] }),
            "Each SHA in the 'parents' parameter must be exactly 40 characters and contain only [0-9a-f].",
        ),
        (json!({ "tree": tree_sha }), "Invalid request.\n\n\"message\" wasn't supplied."),
    ] {
        let (status, b) = call(&w, "POST", "/repositories/42/git/commits", "writer", Some(req)).await;
        assert_eq!((status, b["message"].clone()), (422, json!(message)));
    }

    // Annotated tag of the new commit.
    let tag_req = json!({
        "tag": "v1.0",
        "message": "release\n",
        "object": sha,
        "type": "commit",
        "tagger": { "name": "Tig", "email": "tig@example.invalid", "date": "2023-11-14T22:13:20Z" },
    });
    let (status, tag) = call(&w, "POST", "/repositories/42/git/tags", "writer", Some(tag_req)).await;
    assert_eq!(status, 201, "{tag}");
    assert_eq!(tag["tag"], "v1.0");
    assert_eq!(tag["message"], "release\n");
    assert_eq!(tag["object"]["sha"], json!(sha));
    assert_eq!(tag["object"]["type"], "commit");
    assert_eq!(tag["tagger"], json!({ "name": "Tig", "email": "tig@example.invalid", "date": "2023-11-14T22:13:20Z" }));
    // Tag objects do not create refs.
    assert!(git(&w.dir, &["tag", "--list"], "").is_empty());
    let bad = json!({ "tag": "bad..name", "message": "m", "object": sha, "type": "commit" });
    let (status, b) = call(&w, "POST", "/repositories/42/git/tags", "writer", Some(bad)).await;
    assert_eq!((status, b["message"].clone()), (422, json!("Could not verify tag name")));
    let missing = json!({ "tag": "v2", "message": "m", "object": "1111111111111111111111111111111111111111", "type": "commit" });
    let (status, b) = call(&w, "POST", "/repositories/42/git/tags", "writer", Some(missing)).await;
    assert_eq!((status, b["message"].clone()), (422, json!("Could not verify object")));
    w.deps.base.hooks.reject_when_name_contains("v3", "no tags today");
    let hooked = json!({ "tag": "v3", "message": "m", "object": sha, "type": "commit" });
    let (status, b) = call(&w, "POST", "/repositories/42/git/tags", "writer", Some(hooked)).await;
    assert_eq!(status, 422);
    assert!(b["message"].as_str().unwrap().starts_with("Could not create tag because a Git pre-receive hook failed.\n\n"));
}

// ------------------------------------------------------------- merges

/// `feature` (from main) changes `a.txt`; `clean` (from main) adds `c.txt`.
fn branches(w: &World) -> (String, String) {
    let base_tree = git(&w.dir, &["rev-parse", "main^{tree}"], "");
    let mk = |name: &str, path: &str, content: &str| {
        let blob = git(&w.dir, &["hash-object", "-w", "--stdin"], content);
        let tree_lines = git(&w.dir, &["ls-tree", &base_tree], "");
        let mut lines: Vec<String> = tree_lines.lines().filter(|l| !l.ends_with(&format!("\t{path}"))).map(str::to_owned).collect();
        lines.push(format!("100644 blob {blob}\t{path}"));
        let tree = git(&w.dir, &["mktree"], &(lines.join("\n") + "\n"));
        let c = git(&w.dir, &["commit-tree", &tree, "-p", &w.main, "-m", name], "");
        git(&w.dir, &["update-ref", &format!("refs/heads/{name}"), &c], "");
        c
    };
    (mk("feature", "a.txt", "feature\n"), mk("clean", "c.txt", "c\n"))
}

#[tokio::test]
async fn merges() {
    let w = world();
    let (feature, clean) = branches(&w);
    let merge = |base: &str, head: &str| json!({ "base": base, "head": head });

    let (status, b) = call(&w, "POST", "/repositories/42/merges", "writer", Some(merge("nope", "clean"))).await;
    assert_eq!(status, 404);
    assert_eq!(b["message"], "Base does not exist");
    assert_eq!(b["documentation_url"], format!("{DOCS}/rest/branches/branches#merge-a-branch"));
    let (status, b) = call(&w, "POST", "/repositories/42/merges", "writer", Some(merge("main", "nope"))).await;
    assert_eq!((status, b["message"].clone()), (404, json!("Head does not exist")));

    // feature into clean: clean merge commit, base moves.
    let (status, b) = call(&w, "POST", "/repositories/42/merges", "writer", Some(merge("clean", "feature"))).await;
    assert_eq!(status, 201, "{b}");
    let merged = git(&w.dir, &["rev-parse", "refs/heads/clean"], "");
    assert_eq!(b["sha"], json!(merged));
    assert_eq!(b["commit"]["message"], "Merge feature into clean");
    assert_eq!(b["parents"][0]["sha"], json!(clean));
    assert_eq!(b["parents"][1]["sha"], json!(feature));
    assert_eq!(b["commit"]["committer"]["name"], "GitVault");
    assert_eq!(w.deps.base.tx.records().len(), 1);

    // Again: already merged.
    let (status, b) = call(&w, "POST", "/repositories/42/merges", "writer", Some(merge("clean", "feature"))).await;
    assert_eq!((status, b), (204, Value::Null));

    // A conflicting change on main.
    let body = json!({ "message": "edit", "content": b64("main\n"), "sha": w.a_blob });
    assert_eq!(call(&w, "PUT", "/repositories/42/contents/a.txt", "writer", Some(body)).await.0, 200);
    let before = main_tip(&w);
    let (status, b) = call(&w, "POST", "/repositories/42/merges", "writer", Some(merge("main", "feature"))).await;
    assert_eq!(status, 409);
    assert_eq!(b["message"], "Merge conflict");
    assert_eq!(main_tip(&w), before);
}

#[tokio::test]
async fn merge_into_a_protected_branch_is_a_conflict() {
    let w = world();
    let (_, clean) = branches(&w);
    w.deps.base.protections.add(
        RepoId::new(REPO).unwrap(),
        BranchProtection {
            id: 1,
            pattern: "feature".into(),
            create_protected: false,
            required_linear_history: Some(Enforcement::Everyone),
            merge_queue: None,
            required_review_thread_resolution: None,
            required_deployments: None,
            required_signatures: None,
            pull_request: None,
            required_status_checks: None,
            strict_required_status_checks: true,
            required_status_check_apps: Default::default(),
            block_force_pushes: None,
            block_deletions: false,
            lock_branch: None,
            authorized_actors: None,
        },
    );
    let (status, b) = call(&w, "POST", "/repositories/42/merges", "writer", Some(json!({ "base": "feature", "head": clean }))).await;
    assert_eq!(status, 409, "{b}");
    assert!(w.deps.base.tx.records().is_empty());
}
