//! Branch and compare endpoints end to end on a real bare repository.
//! Expected bodies come from `app/api/repository_branches.rb`,
//! `app/api/repositories.rb` (compare) and the serializers.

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
            config: ApiConfig { api_base: API.into(), docs_base: DOCS.into() },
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

use gitvault_core::protection::{BranchProtection, Enforcement};

fn protected_main() -> MemProtections {
    let p = MemProtections::default();
    let mut bp = BranchProtection::new(1, "main");
    bp.required_status_checks = Some((Enforcement::Everyone, vec!["ci".into()]));
    p.add(RepoId::new(REPO).unwrap(), bp);
    p
}

#[tokio::test]
async fn list_branches_short_and_with_protection() {
    let w = world(protected_main());
    let r = call(&w, "GET", "/repositories/42/branches", Some("reader"), None).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(
        r.body,
        json!([
            {"name": "feature/x", "commit": {"sha": w.c2, "url": format!("{API}/repos/octo/hello/commits/{}", w.c2)}, "protected": false},
            {"name": "main", "commit": {"sha": w.c1, "url": format!("{API}/repos/octo/hello/commits/{}", w.c1)}, "protected": true},
            {"name": "orphan", "commit": {"sha": w.c3, "url": format!("{API}/repos/octo/hello/commits/{}", w.c3)}, "protected": false},
        ])
    );
    let r = call(&w, "GET", "/repositories/42/branches?protected=true", Some("admin"), None).await;
    assert_eq!(
        r.body,
        json!([{
            "name": "main",
            "commit": {"sha": w.c1, "url": format!("{API}/repos/octo/hello/commits/{}", w.c1)},
            "protected": true,
            "protection": {"enabled": true, "required_status_checks": {"enforcement_level": "everyone", "contexts": ["ci"], "checks": [{"context": "ci", "app_id": null}]}},
            "protection_url": format!("{API}/repos/octo/hello/branches/main/protection"),
        }])
    );
    let r = call(&w, "GET", "/repositories/42/branches?protected=false&per_page=1&page=2", Some("reader"), None).await;
    assert_eq!(r.body.as_array().unwrap().len(), 1);
    assert_eq!(r.body[0]["name"], "orphan");
    let link = r.headers.get("link").unwrap().to_str().unwrap();
    assert!(link.contains("rel=\"prev\"") && link.contains("rel=\"first\""), "{link}");
}

#[tokio::test]
async fn list_branches_masks_hidden_repos() {
    let w = world(MemProtections::default());
    assert_eq!(call(&w, "GET", "/repositories/43/branches", Some("reader"), None).await.body, error(404, "Not Found"));
    assert_eq!(call(&w, "GET", "/repositories/99/branches", Some("reader"), None).await.status, StatusCode::NOT_FOUND);
    let r = call(&w, "GET", "/repositories/43/branches", Some("writer"), None).await;
    assert_eq!(r.body, json!([]));
}

#[tokio::test]
async fn get_branch_full_body() {
    let w = world(protected_main());
    let r = call(&w, "GET", "/repositories/42/branches/feature/x", Some("reader"), None).await;
    assert_eq!(r.status, StatusCode::OK);
    let b = &r.body;
    assert_eq!(b["name"], "feature/x");
    assert_eq!(b["protected"], false);
    assert_eq!(b["protection"], json!({"enabled": false, "required_status_checks": {"enforcement_level": "off", "contexts": [], "checks": []}}));
    assert_eq!(b["protection_url"], format!("{API}/repos/octo/hello/branches/feature/x/protection"));
    assert_eq!(b["_links"], json!({"self": format!("{API}/repos/octo/hello/branches/feature/x"), "html": "https://gitvault.test/octo/hello/tree/feature/x"}));
    let c = &b["commit"];
    assert_eq!(c["sha"], w.c2);
    assert_eq!(c["commit"]["message"], "c2\n\nbody");
    assert_eq!(c["commit"]["author"], json!({"name": "A", "email": "a@example.invalid", "date": "2023-11-14T22:13:20Z"}));
    assert_eq!(c["commit"]["verification"]["reason"], "unsigned");
    assert_eq!(c["parents"][0]["sha"], w.c0);
    let keys: Vec<_> = b.as_object().unwrap().keys().cloned().collect();
    assert_eq!(keys.len(), 6);

    let r = call(&w, "GET", "/repositories/42/branches/main", Some("reader"), None).await;
    assert_eq!(r.body["protected"], true);
    assert_eq!(r.body["protection"]["enabled"], true);

    let r = call(&w, "GET", "/repositories/42/branches/nope", Some("reader"), None).await;
    assert_eq!(
        r.body,
        json!({"message": "Branch not found", "documentation_url": format!("{DOCS}/rest/branches/branches#get-a-branch"), "status": "404"})
    );
}

#[tokio::test]
async fn compare_diverged() {
    let w = world(MemProtections::default());
    let r = call(&w, "GET", "/repositories/42/compare/main...feature/x", Some("reader"), None).await;
    assert_eq!(r.status, StatusCode::OK);
    let b = &r.body;
    assert_eq!(b["status"], "diverged");
    assert_eq!((b["ahead_by"].as_u64(), b["behind_by"].as_u64(), b["total_commits"].as_u64()), (Some(1), Some(1), Some(1)));
    assert_eq!(b["base_commit"]["sha"], w.c1);
    assert_eq!(b["merge_base_commit"]["sha"], w.c0);
    assert_eq!(b["commits"].as_array().unwrap().len(), 1);
    assert_eq!(b["commits"][0]["sha"], w.c2);
    assert_eq!(b["url"], format!("{API}/repos/octo/hello/compare/main...feature/x"));
    assert_eq!(b["html_url"], "https://gitvault.test/octo/hello/compare/main...feature/x");
    assert_eq!(b["diff_url"], "https://gitvault.test/octo/hello/compare/main...feature/x.diff");
    assert_eq!(b["permalink_url"], format!("https://gitvault.test/octo/hello/compare/octo:{}...octo:{}", &w.c1[..7], &w.c2[..7]));
    let f = &b["files"][0];
    assert_eq!(f["filename"], "a.txt");
    assert_eq!(f["status"], "modified");
    assert_eq!((f["additions"].as_u64(), f["deletions"].as_u64(), f["changes"].as_u64()), (Some(1), Some(0), Some(1)));
    assert_eq!(f["patch"], "@@ -1 +1,2 @@\n one\n+two");
    assert_eq!(b["files"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn compare_statuses_and_errors() {
    let w = world(MemProtections::default());
    let get = |u: String| { let w = &w; async move { call(w, "GET", &u, Some("reader"), None).await } };
    let r = get(format!("/repositories/42/compare/{}...main", w.c0)).await;
    assert_eq!((r.body["status"].as_str(), r.body["ahead_by"].as_u64()), (Some("ahead"), Some(1)));
    let r = get(format!("/repositories/42/compare/main...{}", &w.c0[..10])).await;
    assert_eq!((r.body["status"].as_str(), r.body["behind_by"].as_u64()), (Some("behind"), Some(1)));
    assert_eq!(r.body["commits"], json!([]));
    let r = get("/repositories/42/compare/main...main".into()).await;
    assert_eq!(r.body["status"], "identical");
    assert_eq!(r.body["files"], json!([]));
    let r = get("/repositories/42/compare/main...orphan".into()).await;
    assert_eq!(r.body, error(404, "No common ancestor between main and orphan."));
    assert_eq!(get("/repositories/42/compare/main...nope".into()).await.body, error(404, "Not Found"));
    assert_eq!(get("/repositories/42/compare/main".into()).await.status, StatusCode::NOT_FOUND);
    assert_eq!(get("/repositories/42/compare/main...--output=x".into()).await.status, StatusCode::NOT_FOUND);

    // Pagination: files only on page 1, links in the legacy order.
    let r = get(format!("/repositories/42/compare/{}...main?page=2&per_page=1", w.c0)).await;
    assert!(r.body.get("files").is_none());
    assert_eq!(r.body["commits"], json!([]));
    let link = r.headers.get("link").unwrap().to_str().unwrap();
    assert!(link.contains("page=1>; rel=\"first\"") && link.contains("rel=\"prev\""), "{link}");
}
