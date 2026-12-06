//! The git object read endpoints end to end: HTTP router -> git CLI on real
//! bare repositories. Expected bodies come from the legacy serializers in
//! `app/api/serializer/git_data_dependency.rb` and
//! `app/api/serializer/repositories_dependency.rb`.

use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt;

use gitvault_api::git_objects::{routes, serial::object_node_id};
use gitvault_api::{ApiConfig, Deps};
use gitvault_core::auth::Action;
use gitvault_core::ids::RepoId;
use gitvault_core::memory::{MemDb, MemDirectory, MemGrants, MemHooks, MemProtections, MemReconcile, MemTokens};
use gitvault_core::ports::RepoInfo;
use gitvault_git::{FlatLocator, GitCli};

type TestDeps = Deps<GitCli<FlatLocator>, MemDb, MemReconcile, MemGrants, MemTokens, MemDirectory, MemProtections, MemHooks>;

const API: &str = "https://api.gitvault.test";
const WEB: &str = "https://gitvault.test";
const DOCS: &str = "https://docs.gitvault.test";
const REPO: u64 = 42;
const EMPTY_REPO: u64 = 43;

fn git(dir: &Path, args: &[&str], stdin: &[u8]) -> String {
    use std::io::Write;
    let mut child = Command::new("git")
        .arg("--git-dir")
        .arg(dir)
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_AUTHOR_NAME", "Ann")
        .env("GIT_AUTHOR_EMAIL", "ann@example.invalid")
        .env("GIT_AUTHOR_DATE", "1700000000 +0100")
        .env("GIT_COMMITTER_NAME", "Cid")
        .env("GIT_COMMITTER_EMAIL", "cid@example.invalid")
        .env("GIT_COMMITTER_DATE", "1700000100 +0000")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(stdin).unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "git {args:?}");
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

struct World {
    _tmp: tempfile::TempDir,
    app: axum::Router,
    hello: String,
    gitmodules: String,
    sub_tree: String,
    tree: String,
    c0: String,
    c1: String,
    tag: String,
    gitlink: String,
}

/// Repository 42 (`octo/hello`, default branch `main`):
///   c0: a.txt = "bye\n"
///   c1 (parent c0): a.txt = "hello\n", dir/inner.txt, link -> a.txt (symlink),
///       lib/x (submodule), .gitmodules
///   refs/heads/main -> c1, refs/tags/v1 -> annotated tag of c1
/// Repository 43 exists with no refs. Token `reader` can read both.
fn world() -> World {
    let tmp = tempfile::tempdir().unwrap();
    let locator = FlatLocator::new(tmp.path());
    let dir = locator.path_for(RepoId::new(REPO).unwrap());
    for id in [REPO, EMPTY_REPO] {
        let d = locator.path_for(RepoId::new(id).unwrap());
        assert!(Command::new("git").args(["init", "--bare", "-q"]).arg(&d).status().unwrap().success());
    }
    let hello = git(&dir, &["hash-object", "-w", "--stdin"], b"hello\n");
    let bye = git(&dir, &["hash-object", "-w", "--stdin"], b"bye\n");
    let inner = git(&dir, &["hash-object", "-w", "--stdin"], b"inner\n");
    let link = git(&dir, &["hash-object", "-w", "--stdin"], b"a.txt");
    let gm_text = b"[submodule \"x\"]\n\tpath = lib/x\n\turl = https://example.invalid/x.git\n";
    let gitmodules = git(&dir, &["hash-object", "-w", "--stdin"], gm_text);
    let gitlink = "1234567890123456789012345678901234567890".to_owned();
    let sub_tree = git(&dir, &["mktree"], format!("100644 blob {inner}\tinner.txt\n").as_bytes());
    let lib_tree = git(&dir, &["mktree"], format!("160000 commit {gitlink}\tx\n").as_bytes());
    let tree = git(
        &dir,
        &["mktree"],
        format!(
            "100644 blob {gitmodules}\t.gitmodules\n100644 blob {hello}\ta.txt\n040000 tree {sub_tree}\tdir\n040000 tree {lib_tree}\tlib\n120000 blob {link}\tlink\n"
        )
        .as_bytes(),
    );
    let tree0 = git(&dir, &["mktree"], format!("100644 blob {bye}\ta.txt\n").as_bytes());
    let c0 = git(&dir, &["commit-tree", &tree0, "-m", "first"], b"");
    let c1 = git(&dir, &["commit-tree", &tree, "-p", &c0, "-m", "second\n\nbody"], b"");
    git(&dir, &["update-ref", "refs/heads/main", &c1], b"");
    git(&dir, &["tag", "-a", "v1", "-m", "release", &c1], b"");
    let tag = git(&dir, &["rev-parse", "refs/tags/v1"], b"");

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
    tokens.insert("stranger", 9);

    let deps: Arc<TestDeps> = Arc::new(Deps {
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
    World {
        _tmp: tmp,
        app: routes::<TestDeps>().with_state(deps),
        hello,
        gitmodules,
        sub_tree,
        tree,
        c0,
        c1,
        tag,
        gitlink,
    }
}

struct Res {
    status: StatusCode,
    headers: axum::http::HeaderMap,
    bytes: Vec<u8>,
}

impl Res {
    fn json(&self) -> Value {
        serde_json::from_slice(&self.bytes).unwrap_or_else(|_| panic!("not json: {:?}", String::from_utf8_lossy(&self.bytes)))
    }
    fn header(&self, name: &str) -> Option<String> {
        self.headers.get(name).map(|v| v.to_str().unwrap().to_owned())
    }
}

async fn get(w: &World, uri: &str, token: Option<&str>, accept: Option<&str>) -> Res {
    let mut req = Request::builder().uri(uri);
    if let Some(t) = token {
        req = req.header("authorization", format!("token {t}"));
    }
    if let Some(a) = accept {
        req = req.header("accept", a);
    }
    let res = w.app.clone().oneshot(req.body(Body::empty()).unwrap()).await.unwrap();
    let status = res.status();
    let headers = res.headers().clone();
    let bytes = res.into_body().collect().await.unwrap().to_bytes().to_vec();
    Res { status, headers, bytes }
}

fn error(message: &str, doc: &str, status: u16) -> Value {
    json!({"message": message, "documentation_url": format!("{DOCS}{doc}"), "status": status.to_string()})
}

fn repo_id() -> RepoId {
    RepoId::new(REPO).unwrap()
}

// ---------------------------------------------------------------- git/commits

#[tokio::test]
async fn get_git_commit_has_legacy_body() {
    let w = world();
    let r = get(&w, &format!("/repositories/42/git/commits/{}", w.c1), Some("reader"), None).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.header("content-type").unwrap(), "application/json; charset=utf-8");
    let expected = json!({
        "sha": w.c1,
        "node_id": object_node_id("C", repo_id(), &w.c1),
        "url": format!("{API}/repos/octo/hello/git/commits/{}", w.c1),
        "html_url": format!("{WEB}/octo/hello/commit/{}", w.c1),
        "author": {"name": "Ann", "email": "ann@example.invalid", "date": "2023-11-14T22:13:20Z"},
        "committer": {"name": "Cid", "email": "cid@example.invalid", "date": "2023-11-14T22:15:00Z"},
        "tree": {"sha": w.tree, "url": format!("{API}/repos/octo/hello/git/trees/{}", w.tree)},
        "message": "second\n\nbody",
        "parents": [{
            "sha": w.c0,
            "url": format!("{API}/repos/octo/hello/git/commits/{}", w.c0),
            "html_url": format!("{WEB}/octo/hello/commit/{}", w.c0),
        }],
        "verification": {"verified": false, "reason": "unsigned", "signature": null, "payload": null, "verified_at": null},
    });
    assert_eq!(r.json(), expected);
    // Key order follows the legacy hash.
    let text = String::from_utf8(r.bytes.clone()).unwrap();
    assert!(text.starts_with("{\"sha\":"));
    assert!(text.find("\"message\"").unwrap() < text.find("\"parents\"").unwrap());
}

#[tokio::test]
async fn git_commit_errors_in_legacy_order() {
    let w = world();
    // Hidden repositories and unknown ids are 404 before anything else.
    let r = get(&w, &format!("/repositories/42/git/commits/{}", w.c1), Some("stranger"), None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    assert_eq!(r.json(), error("Not Found", "/rest", 404));
    let r = get(&w, &format!("/repositories/42/git/commits/{}", w.c1), Some("bogus"), None).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    // ensure_repo_content! comes before the id check.
    let r = get(&w, "/repositories/43/git/commits/nothex", Some("reader"), None).await;
    assert_eq!(r.status, StatusCode::CONFLICT);
    assert_eq!(r.json(), error("Git Repository is empty.", "/rest", 409));
    for bad in ["nothex", "main", w.hello.as_str(), "1111111111111111111111111111111111111111"] {
        let r = get(&w, &format!("/repositories/42/git/commits/{bad}"), Some("reader"), None).await;
        assert_eq!(r.status, StatusCode::NOT_FOUND, "{bad}");
    }
}

// ---------------------------------------------------------------- git/trees

#[tokio::test]
async fn get_tree_flat_and_recursive() {
    let w = world();
    let r = get(&w, &format!("/repositories/42/git/trees/{}", w.tree), Some("reader"), None).await;
    assert_eq!(r.status, StatusCode::OK);
    let body = r.json();
    assert_eq!(body["sha"], w.tree);
    assert_eq!(body["url"], format!("{API}/repos/octo/hello/git/trees/{}", w.tree));
    assert_eq!(body["truncated"], false);
    let entries = body["tree"].as_array().unwrap();
    let paths: Vec<_> = entries.iter().map(|e| e["path"].as_str().unwrap()).collect();
    assert_eq!(paths, [".gitmodules", "a.txt", "dir", "lib", "link"]);
    assert_eq!(
        entries[1],
        json!({"path": "a.txt", "mode": "100644", "type": "blob", "sha": w.hello, "size": 6,
               "url": format!("{API}/repos/octo/hello/git/blobs/{}", w.hello)})
    );
    assert_eq!(
        entries[2],
        json!({"path": "dir", "mode": "040000", "type": "tree", "sha": w.sub_tree,
               "url": format!("{API}/repos/octo/hello/git/trees/{}", w.sub_tree)})
    );

    let r = get(&w, "/repositories/42/git/trees/main?recursive=1", Some("reader"), None).await;
    let body = r.json();
    // The legacy `sha` is what the ref resolved to: the commit.
    assert_eq!(body["sha"], w.c1);
    let entries = body["tree"].as_array().unwrap();
    let sub = entries.iter().find(|e| e["path"] == "lib/x").unwrap();
    assert_eq!(sub, &json!({"path": "lib/x", "mode": "160000", "type": "commit", "sha": w.gitlink}));
    assert!(entries.iter().any(|e| e["path"] == "dir/inner.txt"));
    assert!(entries.iter().any(|e| e["path"] == "dir" && e["type"] == "tree"));
}

#[tokio::test]
async fn get_tree_errors() {
    let w = world();
    let r = get(&w, &format!("/repositories/42/git/trees/{}", w.hello), Some("reader"), None).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        r.json(),
        error("Invalid object requested. SHA must identify a commit or a tree.", "/rest/git/trees#get-a-tree", 422)
    );
    for bad in ["nope", "--all", "main~1"] {
        let r = get(&w, &format!("/repositories/42/git/trees/{bad}"), Some("reader"), None).await;
        assert_eq!(r.status, StatusCode::NOT_FOUND, "{bad}");
    }
    let r = get(&w, "/repositories/43/git/trees/main", Some("reader"), None).await;
    assert_eq!(r.status, StatusCode::CONFLICT);
}

// ---------------------------------------------------------------- git/blobs

#[tokio::test]
async fn get_blob_json_and_raw() {
    let w = world();
    let r = get(&w, &format!("/repositories/42/git/blobs/{}", w.hello), Some("reader"), None).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(
        r.json(),
        json!({
            "sha": w.hello,
            "node_id": object_node_id("B", repo_id(), &w.hello),
            "size": 6,
            "url": format!("{API}/repos/octo/hello/git/blobs/{}", w.hello),
            "content": "aGVsbG8K\n",
            "encoding": "base64",
        })
    );
    let r = get(&w, &format!("/repositories/42/git/blobs/{}", w.hello), Some("reader"), Some("application/vnd.gitvault.raw")).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.bytes, b"hello\n");
    assert_eq!(r.header("content-type").unwrap(), "text/plain; charset=utf-8");
}

#[tokio::test]
async fn get_blob_errors() {
    let w = world();
    let msg = "The sha parameter must be exactly 40 characters and contain only [0-9a-f].";
    let r = get(&w, "/repositories/42/git/blobs/ABC", Some("reader"), None).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(r.json(), error(msg, "/rest", 422));
    // Empty repository wins over the bad sha.
    let r = get(&w, "/repositories/43/git/blobs/ABC", Some("reader"), None).await;
    assert_eq!(r.status, StatusCode::CONFLICT);
    // Wrong type and missing are 404.
    for sha in [w.c1.as_str(), "1111111111111111111111111111111111111111"] {
        let r = get(&w, &format!("/repositories/42/git/blobs/{sha}"), Some("reader"), None).await;
        assert_eq!(r.status, StatusCode::NOT_FOUND);
    }
}

// ---------------------------------------------------------------- git/tags

#[tokio::test]
async fn get_tag_has_legacy_body() {
    let w = world();
    let r = get(&w, &format!("/repositories/42/git/tags/{}", w.tag), Some("reader"), None).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(
        r.json(),
        json!({
            "node_id": object_node_id("TA", repo_id(), &w.tag),
            "sha": w.tag,
            "url": format!("{API}/repos/octo/hello/git/tags/{}", w.tag),
            "tagger": {"name": "Cid", "email": "cid@example.invalid", "date": "2023-11-14T22:15:00Z"},
            "object": {"sha": w.c1, "type": "commit", "url": format!("{API}/repos/octo/hello/git/commits/{}", w.c1)},
            "tag": "v1",
            "message": "release\n",
            "verification": {"verified": false, "reason": "unsigned", "signature": null, "payload": null, "verified_at": null},
        })
    );
    assert!(String::from_utf8(r.bytes).unwrap().starts_with("{\"node_id\":"));
    let r = get(&w, &format!("/repositories/42/git/tags/{}", w.c1), Some("reader"), None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    let r = get(&w, "/repositories/42/git/tags/v1", Some("reader"), None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
}

// ---------------------------------------------------------------- repos commits

#[tokio::test]
async fn list_commits_pages_and_filters() {
    let w = world();
    let r = get(&w, "/repositories/42/commits", Some("reader"), None).await;
    assert_eq!(r.status, StatusCode::OK);
    let body = r.json();
    let shas: Vec<_> = body.as_array().unwrap().iter().map(|c| c["sha"].as_str().unwrap().to_owned()).collect();
    assert_eq!(shas, [w.c1.clone(), w.c0.clone()]);
    assert!(r.header("link").is_none());
    let first = &body[0];
    assert_eq!(first["node_id"], object_node_id("C", repo_id(), &w.c1));
    assert_eq!(first["commit"]["message"], "second\n\nbody");
    assert_eq!(first["commit"]["url"], format!("{API}/repos/octo/hello/git/commits/{}", w.c1));
    assert_eq!(first["commit"]["comment_count"], 0);
    assert_eq!(first["url"], format!("{API}/repos/octo/hello/commits/{}", w.c1));
    assert_eq!(first["html_url"], format!("{WEB}/octo/hello/commit/{}", w.c1));
    assert_eq!(first["comments_url"], format!("{API}/repos/octo/hello/commits/{}/comments", w.c1));
    assert_eq!(first["author"], Value::Null);
    assert_eq!(first["parents"][0]["url"], format!("{API}/repos/octo/hello/commits/{}", w.c0));
    assert!(first.get("stats").is_none());

    let r = get(&w, "/repositories/42/commits?per_page=1", Some("reader"), None).await;
    assert_eq!(r.json().as_array().unwrap().len(), 1);
    assert_eq!(
        r.header("link").unwrap(),
        format!("<{API}/repositories/42/commits?per_page=1&page=2>; rel=\"next\", <{API}/repositories/42/commits?per_page=1&page=2>; rel=\"last\"")
    );
    let r = get(&w, "/repositories/42/commits?per_page=1&page=2", Some("reader"), None).await;
    assert_eq!(r.json()[0]["sha"], w.c0);
    let link = r.header("link").unwrap();
    // The last page is full, yet legacy links no next or last page
    // (`set_pagination_headers`, app/api/app/pagination_dependency.rb).
    assert_eq!(
        link,
        format!("<{API}/repositories/42/commits?per_page=1&page=1>; rel=\"first\", <{API}/repositories/42/commits?per_page=1&page=1>; rel=\"prev\"")
    );
    // One full page holding everything: no Link header at all.
    let r = get(&w, "/repositories/42/commits?per_page=2", Some("reader"), None).await;
    assert_eq!(r.json().as_array().unwrap().len(), 2);
    assert!(r.header("link").is_none(), "{:?}", r.header("link"));

    let r = get(&w, "/repositories/42/commits?path=dir", Some("reader"), None).await;
    assert_eq!(r.json().as_array().unwrap().len(), 1);
    let r = get(&w, &format!("/repositories/42/commits?sha={}", w.c0), Some("reader"), None).await;
    assert_eq!(r.json().as_array().unwrap().len(), 1);
    let r = get(&w, &format!("/repositories/42/commits?last_sha={}", w.c1), Some("reader"), None).await;
    assert_eq!(r.json()[0]["sha"], w.c0);
    let r = get(&w, "/repositories/42/commits?author=nobody", Some("reader"), None).await;
    assert_eq!(r.json(), json!([]));
    let r = get(&w, "/repositories/42/commits?sha=nope", Some("reader"), None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    let r = get(&w, "/repositories/43/commits", Some("reader"), None).await;
    assert_eq!(r.status, StatusCode::CONFLICT);
}

#[tokio::test]
async fn get_commit_with_stats_and_files() {
    let w = world();
    let r = get(&w, "/repositories/42/commits/main", Some("reader"), None).await;
    assert_eq!(r.status, StatusCode::OK);
    let body = r.json();
    assert_eq!(body["sha"], w.c1);
    assert_eq!(body["stats"], json!({"total": 8, "additions": 7, "deletions": 1}));
    let files = body["files"].as_array().unwrap();
    let a = files.iter().find(|f| f["filename"] == "a.txt").unwrap();
    assert_eq!(
        a,
        &json!({
            "sha": w.hello,
            "filename": "a.txt",
            "status": "modified",
            "additions": 1,
            "deletions": 1,
            "changes": 2,
            "blob_url": format!("{WEB}/octo/hello/blob/{}/a.txt", w.c1),
            "raw_url": format!("{WEB}/octo/hello/raw/{}/a.txt", w.c1),
            "contents_url": format!("{API}/repos/octo/hello/contents/a.txt?ref={}", w.c1),
            "patch": "@@ -1 +1 @@\n-bye\n+hello",
        })
    );
    let sub = files.iter().find(|f| f["filename"] == "lib/x").unwrap();
    assert_eq!(sub["blob_url"], Value::Null);
    assert_eq!(files.iter().find(|f| f["filename"] == ".gitmodules").unwrap()["status"], "added");

    let r = get(&w, "/repositories/42/commits/main?per_page=2", Some("reader"), None).await;
    assert_eq!(r.json()["files"].as_array().unwrap().len(), 2);
    assert!(r.header("link").unwrap().contains("rel=\"next\""));

    let r = get(&w, "/repositories/42/commits/v1", Some("reader"), Some("application/vnd.gitvault.sha")).await;
    assert_eq!(r.bytes, w.c1.as_bytes());
    assert_eq!(r.header("content-type").unwrap(), "application/vnd.gitvault.sha; charset=utf-8");

    let r = get(&w, "/repositories/42/commits/nope", Some("reader"), None).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(r.json(), error("No commit found for SHA: nope", "/rest/commits/commits#get-a-commit", 422));
}

// ---------------------------------------------------------------- contents

#[tokio::test]
async fn contents_file_dir_submodule_symlink() {
    let w = world();
    let r = get(&w, "/repositories/42/contents/a.txt", Some("reader"), None).await;
    assert_eq!(r.status, StatusCode::OK);
    let self_url = format!("{API}/repos/octo/hello/contents/a.txt?ref=main");
    let git_url = format!("{API}/repos/octo/hello/git/blobs/{}", w.hello);
    let html_url = format!("{WEB}/octo/hello/blob/main/a.txt");
    assert_eq!(
        r.json(),
        json!({
            "name": "a.txt", "path": "a.txt", "sha": w.hello, "size": 6,
            "url": self_url, "html_url": html_url, "git_url": git_url,
            "download_url": format!("{WEB}/raw/octo/hello/main/a.txt"),
            "type": "file", "content": "aGVsbG8K\n", "encoding": "base64",
            "_links": {"self": self_url, "git": git_url, "html": html_url},
        })
    );

    let r = get(&w, "/repositories/42/contents?ref=v1", Some("reader"), None).await;
    let list = r.json();
    let names: Vec<_> = list.as_array().unwrap().iter().map(|e| e["name"].as_str().unwrap()).collect();
    assert_eq!(names, [".gitmodules", "a.txt", "dir", "lib", "link"]);
    let dir = &list[2];
    assert_eq!(dir["type"], "dir");
    assert_eq!(dir["size"], 0);
    assert_eq!(dir["download_url"], Value::Null);
    assert_eq!(dir["html_url"], format!("{WEB}/octo/hello/tree/v1/dir"));
    assert!(list[1].get("content").is_none());
    assert_eq!(list[4]["type"], "symlink");

    let r = get(&w, "/repositories/42/contents/dir", Some("reader"), None).await;
    assert_eq!(r.json()[0]["path"], "dir/inner.txt");

    let r = get(&w, "/repositories/42/contents/lib", Some("reader"), None).await;
    assert_eq!(r.json()[0]["type"], "file", "submodules in listings keep the pre-changeset type");

    let r = get(&w, "/repositories/42/contents/lib/x", Some("reader"), None).await;
    let sub = r.json();
    assert_eq!(sub["type"], "submodule");
    assert_eq!(sub["sha"], w.gitlink);
    assert_eq!(sub["submodule_git_url"], "https://example.invalid/x.git");

    let r = get(&w, "/repositories/42/contents/link", Some("reader"), None).await;
    let link = r.json();
    assert_eq!((link["type"].as_str(), link["target"].as_str()), (Some("symlink"), Some("a.txt")));
    assert!(link.get("content").is_none());

    let r = get(&w, "/repositories/42/contents/dir", Some("reader"), Some("application/vnd.gitvault.object")).await;
    let obj = r.json();
    assert_eq!((obj["type"].as_str(), obj["entries"][0]["name"].as_str()), (Some("dir"), Some("inner.txt")));

    let r = get(&w, "/repositories/42/contents/.gitmodules", Some("reader"), Some("application/vnd.gitvault.raw")).await;
    assert_eq!(r.headers.get("content-type").unwrap(), "application/vnd.gitvault.raw; charset=utf-8");
    assert!(r.bytes.starts_with(b"[submodule \"x\"]"));
    assert_eq!(list[0]["sha"], w.gitmodules);
}

#[tokio::test]
async fn contents_errors() {
    let w = world();
    let r = get(&w, "/repositories/43/contents/a.txt", Some("reader"), None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    assert_eq!(r.json(), error("This repository is empty.", "/v3/repos/contents/#get-contents", 404));
    let r = get(&w, "/repositories/42/contents/a.txt?ref=nope", Some("reader"), None).await;
    assert_eq!(r.json(), error("No commit found for the ref nope", "/v3/repos/contents/", 404));
    let r = get(&w, &format!("/repositories/42/contents/a.txt?ref={}", w.tree), Some("reader"), None).await;
    assert_eq!(r.json()["message"], format!("No commit found for the ref {}", w.tree));
    let r = get(&w, "/repositories/42/contents/missing.txt", Some("reader"), None).await;
    assert_eq!(r.json(), error("Not Found", "/rest", 404));
    let r = get(&w, "/repositories/42/contents/dir/", Some("reader"), None).await;
    assert_eq!(r.status, StatusCode::FOUND);
    assert_eq!(r.header("location").unwrap(), format!("{API}/repositories/42/contents/dir"));
    let r = get(&w, "/repositories/42/contents/a.txt", Some("stranger"), None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
}
