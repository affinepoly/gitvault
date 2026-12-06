//! Release endpoints end to end: the in-memory release store, tags created
//! through the write path on a real bare repository. Expected bodies and
//! messages come from `app/api/repository_releases.rb`, the Release model and
//! `release_hash`.

use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt;

use gitvault_api::platform::clock::ManualClock;
use gitvault_api::releases::{MemReleases, WithReleases};
use gitvault_api::{ApiConfig, Deps};
use gitvault_core::auth::Action;
use gitvault_core::ids::RepoId;
use gitvault_core::memory::{
    MemDb, MemDirectory, MemGrants, MemHooks, MemProtections, MemReconcile, MemRulesets, MemTokens,
};
use gitvault_core::ports::RepoInfo;
use gitvault_git::{FlatLocator, GitCli};

type TestDeps = WithReleases<
    Deps<GitCli<FlatLocator>, MemDb, MemReconcile, MemGrants, MemTokens, MemDirectory, MemProtections, MemHooks, MemRulesets>,
    MemReleases,
    ManualClock,
>;

const API: &str = "https://api.gitvault.test";
const DOCS: &str = "https://docs.gitvault.test";
const REPO: u64 = 42;
const EMPTY_REPO: u64 = 43;
const NOW: u64 = 1_800_000_000;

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

#[allow(dead_code)]
struct World {
    _tmp: tempfile::TempDir,
    app: axum::Router,
    deps: Arc<TestDeps>,
    dir: std::path::PathBuf,
    /// c0 <- c1 (main, adds b.txt); c0 <- c2 (feature/x, edits a.txt). c3 unrelated (orphan).
    c0: String,
    c1: String,
    c2: String,
    c3: String,
}

/// Tokens: `writer` (write on 42, 43), `reader` (read on 42), `admin` (write+admin on 42).
fn world(protections: MemProtections) -> World {
    world_at(protections, API)
}

fn world_at(protections: MemProtections, api: &str) -> World {
    let tmp = tempfile::tempdir().unwrap();
    let locator = FlatLocator::new(tmp.path());
    let dir = locator.path_for(RepoId::new(REPO).unwrap());
    for id in [REPO, EMPTY_REPO] {
        let d = locator.path_for(RepoId::new(id).unwrap());
        assert!(Command::new("git").args(["init", "--bare", "-q"]).arg(&d).status().unwrap().success());
    }
    let b1 = git(&dir, &["hash-object", "-w", "--stdin"], Some("one\n"));
    let b2 = git(&dir, &["hash-object", "-w", "--stdin"], Some("one\ntwo\n"));
    let t0 = git(&dir, &["mktree"], Some(&format!("100644 blob {b1}\ta.txt\n")));
    let t1 = git(&dir, &["mktree"], Some(&format!("100644 blob {b1}\ta.txt\n100644 blob {b1}\tb.txt\n")));
    let t2 = git(&dir, &["mktree"], Some(&format!("100644 blob {b2}\ta.txt\n")));
    let c0 = git(&dir, &["commit-tree", &t0, "-m", "c0"], None);
    let c1 = git(&dir, &["commit-tree", &t1, "-p", &c0, "-m", "c1"], None);
    let c2 = git(&dir, &["commit-tree", &t2, "-p", &c0, "-m", "c2\n\nbody"], None);
    let c3 = git(&dir, &["commit-tree", &t0, "-m", "c3"], None);
    git(&dir, &["update-ref", "refs/heads/main", &c1], None);
    git(&dir, &["update-ref", "refs/heads/feature/x", &c2], None);
    git(&dir, &["update-ref", "refs/heads/orphan", &c3], None);
    git(&dir, &["update-ref", "refs/tags/v0", &c0], None);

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
    grants.grant(1, Action::WriteRef, RepoId::new(REPO).unwrap());
    grants.grant(1, Action::WriteRef, RepoId::new(EMPTY_REPO).unwrap());
    grants.grant(2, Action::ReadRefs, RepoId::new(REPO).unwrap());
    grants.grant(3, Action::WriteRef, RepoId::new(REPO).unwrap());
    grants.grant(3, Action::AdminRepo, RepoId::new(REPO).unwrap());
    let tokens = MemTokens::default();
    tokens.insert("admin", 3);
    tokens.insert("writer", 1);
    tokens.insert("reader", 2);

    let deps = Arc::new(WithReleases {
        base: Deps {
            refs: GitCli::new(locator),
            tx: MemDb::default(),
            reconcile: MemReconcile::default(),
            authz: grants,
            authn: tokens,
            directory,
            protections,
            hooks: MemHooks::default(),
            rulesets: MemRulesets::default(),
            config: ApiConfig { api_base: api.into(), docs_base: DOCS.into() },
        },
        releases: MemReleases::default(),
        clock: ManualClock::new(NOW),
    });
    let app = gitvault_api::branches::routes::<TestDeps>()
        .merge(gitvault_api::releases::routes::<TestDeps>())
        .with_state(Arc::clone(&deps));
    World { _tmp: tmp, app, deps, dir, c0, c1, c2, c3 }
}

#[allow(dead_code)]
struct Res {
    status: StatusCode,
    headers: axum::http::HeaderMap,
    body: Value,
}

async fn call(w: &World, method: &str, uri: &str, token: Option<&str>, body: Option<&str>) -> Res {
    let mut req = Request::builder().method(method).uri(uri);
    if let Some(t) = token {
        req = req.header("authorization", format!("token {t}"));
    }
    let req = req.body(Body::from(body.unwrap_or("").to_owned())).unwrap();
    let res = w.app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let headers = res.headers().clone();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let body = if bytes.is_empty() { Value::Null } else { serde_json::from_slice(&bytes).unwrap() };
    Res { status, headers, body }
}

#[allow(dead_code)]
fn error(status: u16, message: &str) -> Value {
    json!({ "message": message, "documentation_url": format!("{DOCS}/rest"), "status": status.to_string() })
}

async fn create(w: &World, token: &str, body: Value) -> Res {
    call(w, "POST", "/repositories/42/releases", Some(token), Some(&body.to_string())).await
}

fn verr(doc: &str, errors: Value) -> Value {
    json!({"message": "Validation Failed", "errors": errors, "documentation_url": format!("{DOCS}{doc}"), "status": "422"})
}

const DOC_CREATE: &str = "/rest/releases/releases#create-a-release";

/// The live report: with the API served under the web host
/// (`http://host/api`), `html_url` was `http://host/api/...`. It is built
/// from the configured web base (`GitVault.url`).
#[tokio::test]
async fn html_url_uses_the_configured_web_base() {
    const DEV_API: &str = "http://dev-host.test:8080/api";
    gitvault_api::shared::WebBase::register(DEV_API, "http://dev-host.test:8080/");
    let w = world_at(MemProtections::default(), DEV_API);
    let r = create(&w, "writer", json!({"tag_name": "v9"})).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
    assert_eq!(r.body["html_url"], "http://dev-host.test:8080/octo/hello/releases/tag/v9", "{}", r.body);
    assert_eq!(r.body["url"].as_str().unwrap(), format!("{DEV_API}/repos/octo/hello/releases/{}", r.body["id"]));
}

#[tokio::test]
async fn create_published_release_creates_tag() {
    let w = world(MemProtections::default());
    let r = create(&w, "writer", json!({"tag_name": "v1.0.0", "name": "One", "body": "notes"})).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
    assert_eq!(git(&w.dir, &["rev-parse", "refs/tags/v1.0.0"], None), w.c1);
    let id = r.body["id"].as_u64().unwrap();
    let nid = r.body["node_id"].clone();
    assert_eq!(
        r.body,
        json!({
            "url": format!("{API}/repos/octo/hello/releases/{id}"),
            "assets_url": format!("{API}/repos/octo/hello/releases/{id}/assets"),
            "upload_url": format!("https://uploads.gitvault.test/repos/octo/hello/releases/{id}/assets{{?name,label}}"),
            "html_url": "https://gitvault.test/octo/hello/releases/tag/v1.0.0",
            "id": id,
            "author": null,
            "node_id": nid,
            "tag_name": "v1.0.0",
            "target_commitish": "main",
            "name": "One",
            "draft": false,
            "immutable": false,
            "prerelease": false,
            // backdate_if_tagged: the tagged commit's date.
            "created_at": "2023-11-14T22:15:00Z",
            "updated_at": "2027-01-15T08:00:00Z",
            "published_at": "2027-01-15T08:00:00Z",
            "assets": [],
            "tarball_url": format!("{API}/repos/octo/hello/tarball/v1.0.0"),
            "zipball_url": format!("{API}/repos/octo/hello/zipball/v1.0.0"),
            "body": "notes",
        })
    );
    assert!(nid.as_str().unwrap().starts_with("RE_"));
    // The record went through the write path (fundamental 01).
    assert_eq!(w.deps.base.tx.records().len(), 1);

    let again = create(&w, "writer", json!({"tag_name": "v1.0.0"})).await;
    assert_eq!(again.body, verr(DOC_CREATE, json!([{"resource": "Release", "code": "already_exists", "field": "tag_name"}])));

    let latest = call(&w, "GET", "/repositories/42/releases/latest", Some("reader"), None).await;
    assert_eq!(latest.body["id"].as_u64(), Some(id));
    let by_tag = call(&w, "GET", "/repositories/42/releases/tags/v1.0.0", Some("reader"), None).await;
    assert_eq!(by_tag.body["id"].as_u64(), Some(id));
}

#[tokio::test]
async fn create_uses_existing_tag_and_validates() {
    let w = world(MemProtections::default());
    let r = create(&w, "writer", json!({"tag_name": "v0"})).await;
    assert_eq!(r.status, StatusCode::CREATED);
    assert_eq!(w.deps.base.tx.records().len(), 0);

    let r = create(&w, "writer", json!({"tag_name": "v2", "target_commitish": "nope"})).await;
    assert_eq!(
        r.body,
        verr(DOC_CREATE, json!([
            {"resource": "Release", "code": "custom", "field": "tag_name", "message": "tag_name is not a valid tag"},
            {"resource": "Release", "code": "custom", "message": "Published releases must have a valid tag"},
            {"resource": "Release", "code": "invalid", "field": "target_commitish"},
        ]))
    );
    let r = create(&w, "writer", json!({"tag_name": "bad tag", "draft": true})).await;
    assert_eq!(r.status, StatusCode::CREATED, "drafts keep a placeholder tag: {}", r.body);

    let r = create(&w, "writer", json!({"tag_name": "v3", "name": "x".repeat(1025)})).await;
    assert_eq!(r.body["errors"], json!([{"resource": "Release", "code": "custom", "field": "name", "message": "name is too long (maximum is 256 characters)"}]));

    assert_eq!(create(&w, "writer", json!({})).await.body, json!({"message": "Invalid request.\n\n\"tag_name\" wasn't supplied.", "documentation_url": format!("{DOCS}/rest"), "status": "422"}));
    assert_eq!(create(&w, "writer", json!({"tag_name": "v4", "draft": "yes"})).await.body["message"], "Invalid request.\n\n\"draft\" must be a boolean.");
    assert_eq!(create(&w, "reader", json!({"tag_name": "v5"})).await.status, StatusCode::NOT_FOUND);
    let r = call(&w, "POST", "/repositories/43/releases", Some("writer"), Some(r#"{"tag_name":"v1"}"#)).await;
    assert_eq!(r.body["errors"], json!([{"resource": "Release", "code": "custom", "message": "Repository is empty."}, {"resource": "Release", "code": "invalid", "field": "target_commitish"}]));
}

#[tokio::test]
async fn drafts_are_hidden_and_publish_creates_tag() {
    let w = world(MemProtections::default());
    let d = create(&w, "writer", json!({"tag_name": "v9", "draft": true, "target_commitish": "feature/x"})).await;
    assert_eq!(d.status, StatusCode::CREATED);
    assert_eq!(d.body["tag_name"], "v9");
    assert_eq!(d.body["published_at"], Value::Null);
    assert_eq!(d.body["tarball_url"], Value::Null);
    let html = d.body["html_url"].as_str().unwrap();
    assert!(html.starts_with("https://gitvault.test/octo/hello/releases/tag/untagged-"), "{html}");
    let id = d.body["id"].as_u64().unwrap();
    let path = format!("/repositories/42/releases/{id}");

    assert_eq!(call(&w, "GET", &path, Some("reader"), None).await.status, StatusCode::NOT_FOUND);
    assert_eq!(call(&w, "GET", &path, Some("writer"), None).await.status, StatusCode::OK);
    assert_eq!(call(&w, "GET", "/repositories/42/releases", Some("reader"), None).await.body, json!([]));
    assert_eq!(call(&w, "GET", "/repositories/42/releases/latest", Some("writer"), None).await.status, StatusCode::NOT_FOUND);
    assert_eq!(git(&w.dir, &["tag", "-l", "v9"], None), "");

    let p = call(&w, "PATCH", &path, Some("writer"), Some(r#"{"draft": false, "name": "Nine"}"#)).await;
    assert_eq!(p.status, StatusCode::OK, "{}", p.body);
    assert_eq!((p.body["draft"].as_bool(), p.body["name"].as_str()), (Some(false), Some("Nine")));
    assert_eq!(git(&w.dir, &["rev-parse", "refs/tags/v9"], None), w.c2);
    assert_eq!(call(&w, "GET", "/repositories/42/releases/latest", Some("reader"), None).await.body["id"].as_u64(), Some(id));

    let del = call(&w, "DELETE", &path, Some("writer"), None).await;
    assert_eq!(del.status, StatusCode::NO_CONTENT);
    assert_eq!(call(&w, "GET", &path, Some("writer"), None).await.status, StatusCode::NOT_FOUND);
    assert_eq!(call(&w, "DELETE", &path, Some("writer"), None).await.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn latest_excludes_prereleases_and_list_paginates() {
    let w = world(MemProtections::default());
    let a = create(&w, "writer", json!({"tag_name": "v1.0.0"})).await.body["id"].as_u64().unwrap();
    let pre = create(&w, "writer", json!({"tag_name": "v2.0.0-rc", "prerelease": true})).await;
    assert_eq!(pre.status, StatusCode::CREATED);
    assert_eq!(call(&w, "GET", "/repositories/42/releases/latest", Some("reader"), None).await.body["id"].as_u64(), Some(a));

    let list = call(&w, "GET", "/repositories/42/releases?per_page=1", Some("reader"), None).await;
    assert_eq!(list.body.as_array().unwrap().len(), 1);
    assert_eq!(list.body[0]["tag_name"], "v2.0.0-rc");
    assert!(list.headers.get("link").unwrap().to_str().unwrap().contains("rel=\"next\""));

    let r = call(&w, "PATCH", &format!("/repositories/42/releases/{a}"), Some("writer"), Some(r#"{"make_latest": "true", "prerelease": true}"#)).await;
    assert_eq!(r.status, StatusCode::OK, "prerelease forces make_latest off: {}", r.body);
    assert_eq!(call(&w, "GET", "/repositories/42/releases/latest", Some("reader"), None).await.status, StatusCode::NOT_FOUND);
    assert_eq!(call(&w, "GET", "/repositories/42/releases/x", Some("reader"), None).await.status, StatusCode::NOT_FOUND);
}
