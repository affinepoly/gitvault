//! The ref endpoints end to end: HTTP router -> service -> git CLI on a real
//! bare repository. Expected bodies and status codes come from
//! `app/api/git_refs.rb` and its helpers in the legacy app.

use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt;

use gitvault_api::{router, ApiConfig, Backend, Deps};
use gitvault_core::auth::Action;
use gitvault_core::ids::RepoId;
use gitvault_core::memory::{
    MemDb, MemDirectory, MemGrants, MemHooks, MemProtections, MemReconcile, MemRulesets, MemTokens,
};
use gitvault_core::ports::RepoInfo;
use gitvault_core::protection::{BranchProtection, Enforcement};
use gitvault_core::rulesets::{
    BypassActor, BypassActorKind, BypassMode, RefNameCondition, RepoRole, Rule, Ruleset,
    RulesetEnforcement, Source, Target,
};
use gitvault_git::{FlatLocator, GitCli};

type TestDeps = Deps<
    GitCli<FlatLocator>,
    MemDb,
    MemReconcile,
    MemGrants,
    MemTokens,
    MemDirectory,
    MemProtections,
    MemHooks,
    MemRulesets,
>;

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

struct World {
    _tmp: tempfile::TempDir,
    app: axum::Router,
    deps: Arc<TestDeps>,
    /// c0 <- c1 (c1's parent is c0). c2 is unrelated.
    c0: String,
    c1: String,
    c2: String,
    tree: String,
}

/// Repository 42 (`octo/hello`, private, default branch `main`):
///   refs/heads/main -> c0, refs/heads/feature/x -> c0, refs/tags/v1 -> c0
/// Repository 43 exists but has no refs.
/// Tokens: `writer` (write on 42 and 43), `reader` (read on 42),
/// `admin` (write and admin on 42).
fn world() -> World {
    let tmp = tempfile::tempdir().unwrap();
    let locator = FlatLocator::new(tmp.path());
    let dir = locator.path_for(RepoId::new(REPO).unwrap());
    for id in [REPO, EMPTY_REPO] {
        let d = locator.path_for(RepoId::new(id).unwrap());
        assert!(Command::new("git")
            .args(["init", "--bare", "-q"])
            .arg(&d)
            .status()
            .unwrap()
            .success());
    }
    let tree = git(&dir, &["mktree"], Some(""));
    let c0 = git(&dir, &["commit-tree", &tree, "-m", "c0"], None);
    let c1 = git(&dir, &["commit-tree", &tree, "-p", &c0, "-m", "c1"], None);
    let c2 = git(&dir, &["commit-tree", &tree, "-m", "c2"], None);
    for r in ["refs/heads/main", "refs/heads/feature/x", "refs/tags/v1"] {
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
    grants.grant(1, Action::WriteRef, RepoId::new(REPO).unwrap());
    grants.grant(1, Action::WriteRef, RepoId::new(EMPTY_REPO).unwrap());
    grants.grant(2, Action::ReadRefs, RepoId::new(REPO).unwrap());
    grants.grant(3, Action::WriteRef, RepoId::new(REPO).unwrap());
    grants.grant(3, Action::AdminRepo, RepoId::new(REPO).unwrap());
    let tokens = MemTokens::default();
    tokens.insert("admin", 3);
    tokens.insert("writer", 1);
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
        rulesets: MemRulesets::default(),
        config: ApiConfig {
            api_base: API.into(),
            docs_base: DOCS.into(),
        },
    });
    World {
        _tmp: tmp,
        app: router(Arc::clone(&deps)),
        deps,
        c0,
        c1,
        c2,
        tree,
    }
}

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
    let body = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap()
    };
    Res {
        status,
        headers,
        body,
    }
}

async fn read(w: &World, uri: &str) -> Res {
    call(w, "GET", uri, Some("reader"), None).await
}

fn error(status: u16, message: &str) -> Value {
    json!({ "message": message, "documentation_url": format!("{DOCS}/rest"), "status": status.to_string() })
}

fn ref_json(name: &str, sha: &str, ty: &str) -> Value {
    json!({
        "ref": name,
        "node_id": gitvault_api::encode::ref_node_id(RepoId::new(REPO).unwrap(), name),
        "url": format!("{API}/repos/octo/hello/git/{name}"),
        "object": { "sha": sha, "type": ty, "url": format!("{API}/repos/octo/hello/git/{ty}s/{sha}") },
    })
}

// ------------------------------------------------------------------ reads

#[tokio::test]
async fn get_ref_returns_the_legacy_shape_and_poll_header() {
    let w = world();
    let r = read(&w, "/repositories/42/git/ref/heads/main").await;
    assert_eq!(r.status, 200);
    assert_eq!(r.body, ref_json("refs/heads/main", &w.c0, "commit"));
    assert_eq!(r.headers["x-poll-interval"], "300");
    assert_eq!(r.headers["content-type"], "application/json; charset=utf-8");
}

#[tokio::test]
async fn get_ref_requires_an_exact_name() {
    let w = world();
    let r = read(&w, "/repositories/42/git/ref/heads/mai").await;
    assert_eq!(r.status, 404);
    assert_eq!(r.body, error(404, "Not Found"));
}

#[tokio::test]
async fn get_all_refs_exact_is_an_object_prefix_is_an_array() {
    let w = world();
    let exact = read(&w, "/repositories/42/git/refs/heads/main").await;
    assert_eq!(exact.body, ref_json("refs/heads/main", &w.c0, "commit"));

    let prefix = read(&w, "/repositories/42/git/refs/heads").await;
    assert_eq!(
        prefix.body,
        json!([
            ref_json("refs/heads/feature/x", &w.c0, "commit"),
            ref_json("refs/heads/main", &w.c0, "commit")
        ])
    );

    let none = read(&w, "/repositories/42/git/refs/heads/nope").await;
    assert_eq!(none.status, 404);
}

#[tokio::test]
async fn matching_refs_is_always_an_array() {
    let w = world();
    let some = read(&w, "/repositories/42/git/matching-refs/tags/v").await;
    assert_eq!(
        some.body,
        json!([ref_json("refs/tags/v1", &w.c0, "commit")])
    );
    let none = read(&w, "/repositories/42/git/matching-refs/tags/zzz").await;
    assert_eq!((none.status, none.body), (StatusCode::OK, json!([])));
    let all = read(&w, "/repositories/42/git/matching-refs/").await;
    assert_eq!(all.body.as_array().unwrap().len(), 3);
}

#[tokio::test]
async fn deprecated_list_paginates_with_link_header() {
    let w = world();
    let r = read(&w, "/repositories/42/git/refs?per_page=1&page=2").await;
    assert_eq!(
        r.body,
        json!([ref_json("refs/heads/main", &w.c0, "commit")])
    );
    let link = r.headers["link"].to_str().unwrap();
    assert!(link.contains("page=1&per_page=1>; rel=\"prev\""), "{link}");
    assert!(link.contains("page=3&per_page=1>; rel=\"next\""), "{link}");
    assert!(link.contains("page=3&per_page=1>; rel=\"last\""), "{link}");
}

#[tokio::test]
async fn private_repo_is_not_found_for_anonymous_and_bad_token_is_401() {
    let w = world();
    let anon = call(&w, "GET", "/repositories/42/git/ref/heads/main", None, None).await;
    assert_eq!(anon.body, error(404, "Not Found"));
    let bad = call(
        &w,
        "GET",
        "/repositories/42/git/ref/heads/main",
        Some("wrong"),
        None,
    )
    .await;
    assert_eq!(bad.body, error(401, "Bad credentials"));
    let unknown = read(&w, "/repositories/999/git/ref/heads/main").await;
    assert_eq!(unknown.status, 404);
}

#[tokio::test]
async fn empty_repository_is_409() {
    let w = world();
    let r = call(
        &w,
        "GET",
        "/repositories/43/git/matching-refs/",
        Some("writer"),
        None,
    )
    .await;
    assert_eq!(r.body, error(409, "Git Repository is empty."));
}

// ------------------------------------------------------------------ create

async fn create(w: &World, token: &str, body: Value) -> Res {
    call(
        w,
        "POST",
        "/repositories/42/git/refs",
        Some(token),
        Some(&body.to_string()),
    )
    .await
}

#[tokio::test]
async fn create_returns_201_and_records_history_and_outbox() {
    let w = world();
    let r = create(
        &w,
        "writer",
        json!({ "ref": "refs/heads/new", "sha": w.c1 }),
    )
    .await;
    assert_eq!(r.status, 201);
    assert_eq!(r.body, ref_json("refs/heads/new", &w.c1, "commit"));
    assert_eq!(w.deps.tx().records().len(), 1);
    assert_eq!(w.deps.tx().outbox().len(), 1);

    let again = create(
        &w,
        "writer",
        json!({ "ref": "refs/heads/new", "sha": w.c1 }),
    )
    .await;
    assert_eq!(again.body, error(422, "Reference already exists"));
}

#[tokio::test]
async fn create_validates_the_body_before_looking_up_the_repo() {
    let w = world();
    // Unknown repository, bad sha: the legacy order makes this a 422, not a 404.
    let r = call(
        &w,
        "POST",
        "/repositories/999/git/refs",
        Some("writer"),
        Some(r#"{"ref":"refs/heads/x","sha":"abc"}"#),
    )
    .await;
    assert_eq!(
        r.body,
        error(
            422,
            "The sha parameter must be exactly 40 characters and contain only [0-9a-f]."
        )
    );

    let bad_json = call(
        &w,
        "POST",
        "/repositories/42/git/refs",
        Some("writer"),
        Some("{"),
    )
    .await;
    assert_eq!(bad_json.body, error(400, "Problems parsing JSON"));

    let missing = create(&w, "writer", json!({ "sha": w.c1 })).await;
    assert_eq!(
        missing.body,
        error(422, "Invalid request.\n\n\"ref\" wasn't supplied.")
    );
}

#[tokio::test]
async fn create_name_rules() {
    let w = world();
    let cases = [
        (
            "refs/heads",
            "Reference name must contain at least three slash-separated components.",
        ),
        ("heads/main2", "Reference name must start with 'refs/'."),
        (
            "refs/heads/a..b",
            "refs/heads/a..b is not a valid ref name.",
        ),
        ("refs/pull/1/head", "refs/pull/* is read-only."),
        (
            "refs/__gh__/x",
            "refs/__gh__/* is reserved for internal use.",
        ),
    ];
    for (name, message) in cases {
        let r = create(&w, "writer", json!({ "ref": name, "sha": w.c1 })).await;
        assert_eq!(r.body, error(422, message), "{name}");
    }
}

#[tokio::test]
async fn create_with_missing_object_is_422() {
    let w = world();
    let r = create(
        &w,
        "writer",
        json!({ "ref": "refs/heads/x", "sha": "dead000000000000000000000000000000000000" }),
    )
    .await;
    assert_eq!(r.body, error(422, "Object does not exist"));
}

#[tokio::test]
async fn create_without_write_access_is_404_and_archived_is_403() {
    let w = world();
    let r = create(&w, "reader", json!({ "ref": "refs/heads/x", "sha": w.c1 })).await;
    assert_eq!(r.body, error(404, "Not Found"));

    let mut info = repo_info(&w).await;
    info.archived = true;
    w.deps.directory().insert(info);
    let r = create(&w, "writer", json!({ "ref": "refs/heads/x", "sha": w.c1 })).await;
    assert_eq!(
        r.body,
        error(403, "Repository was archived so is read-only.")
    );
}

async fn repo_info(w: &World) -> RepoInfo {
    use gitvault_core::ports::RepoDirectory;
    w.deps
        .directory()
        .get(RepoId::new(REPO).unwrap())
        .await
        .unwrap()
}

// ------------------------------------------------------------------ update

async fn update(w: &World, method: &str, name: &str, body: Value) -> Res {
    call(
        w,
        method,
        &format!("/repositories/42/git/refs/{name}"),
        Some("writer"),
        Some(&body.to_string()),
    )
    .await
}

#[tokio::test]
async fn update_fast_forward_with_each_verb() {
    for method in ["PATCH", "POST", "PUT"] {
        let w = world();
        let r = update(&w, method, "heads/main", json!({ "sha": w.c1 })).await;
        assert_eq!(r.status, 200, "{method}");
        assert_eq!(r.body, ref_json("refs/heads/main", &w.c1, "commit"));
    }
}

#[tokio::test]
async fn update_rejects_non_fast_forward_unless_forced() {
    let w = world();
    let r = update(&w, "PATCH", "heads/main", json!({ "sha": w.c2 })).await;
    assert_eq!(r.body, error(422, "Update is not a fast forward"));
    let forced = update(
        &w,
        "PATCH",
        "heads/main",
        json!({ "sha": w.c2, "force": true }),
    )
    .await;
    assert_eq!(forced.status, 200);
    assert_eq!(forced.body["object"]["sha"], w.c2.as_str());
}

#[tokio::test]
async fn update_branch_to_a_tree_is_not_a_commit() {
    let w = world();
    let r = update(
        &w,
        "PATCH",
        "heads/main",
        json!({ "sha": w.tree, "force": true }),
    )
    .await;
    assert_eq!(r.body, error(422, "Object is not a commit"));
}

#[tokio::test]
async fn update_missing_ref_and_internal_ref() {
    let w = world();
    let r = update(&w, "PATCH", "heads/nope", json!({ "sha": w.c1 })).await;
    assert_eq!(r.body, error(422, "Reference does not exist"));
    let r = update(&w, "PATCH", "pull/1/head", json!({ "sha": w.c1 })).await;
    assert_eq!(r.body, error(422, "refs/pull/* is read-only."));
}

#[tokio::test]
async fn update_to_the_same_sha_succeeds_without_a_write() {
    let w = world();
    let r = update(&w, "PATCH", "heads/main", json!({ "sha": w.c0 })).await;
    assert_eq!(r.status, 200);
    assert!(w.deps.tx().records().is_empty());
}

// ------------------------------------------------------------------ delete

#[tokio::test]
async fn delete_returns_204_and_protects_the_default_branch() {
    let w = world();
    let r = call(
        &w,
        "DELETE",
        "/repositories/42/git/refs/heads/feature/x",
        Some("writer"),
        None,
    )
    .await;
    assert_eq!((r.status, r.body), (StatusCode::NO_CONTENT, Value::Null));
    let gone = read(&w, "/repositories/42/git/ref/heads/feature/x").await;
    assert_eq!(gone.status, 404);

    let main = call(
        &w,
        "DELETE",
        "/repositories/42/git/refs/heads/main",
        Some("writer"),
        None,
    )
    .await;
    assert_eq!(main.body, error(422, "Cannot delete the default branch"));

    let missing = call(
        &w,
        "DELETE",
        "/repositories/42/git/refs/heads/nope",
        Some("writer"),
        None,
    )
    .await;
    assert_eq!(missing.body, error(422, "Reference does not exist"));
}

// ------------------------------------------------- protections and hooks

fn protect(pattern: &str) -> BranchProtection {
    BranchProtection {
        id: 1,
        pattern: pattern.into(),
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
        lock_branch: None,
        authorized_actors: None,
    }
}

fn protected_error(message: &str) -> Value {
    json!({
        "message": message,
        "documentation_url": format!("{DOCS}/articles/about-protected-branches"),
        "status": "422",
    })
}

async fn write(w: &World, method: &str, uri: &str, token: &str, body: Value) -> Res {
    call(w, method, uri, Some(token), Some(&body.to_string())).await
}

#[tokio::test]
async fn protected_branch_blocks_force_update() {
    let w = world();
    w.deps.protections.add(
        RepoId::new(REPO).unwrap(),
        BranchProtection {
            block_force_pushes: Some(Default::default()),
            ..protect("main")
        },
    );
    let r = write(
        &w,
        "PATCH",
        "/repositories/42/git/refs/heads/main",
        "writer",
        json!({"sha": w.c2, "force": true}),
    )
    .await;
    assert_eq!(r.status, 422);
    assert_eq!(r.body, protected_error("Cannot force-push to this branch"));
    assert_eq!(
        read(&w, "/repositories/42/git/ref/heads/main").await.body["object"]["sha"],
        json!(w.c0)
    );
    // A fast forward is still allowed.
    let ok = write(
        &w,
        "PATCH",
        "/repositories/42/git/refs/heads/main",
        "writer",
        json!({"sha": w.c1}),
    )
    .await;
    assert_eq!(ok.status, 200);
}

#[tokio::test]
async fn block_deletions_blocks_delete() {
    let w = world();
    w.deps.protections.add(
        RepoId::new(REPO).unwrap(),
        BranchProtection {
            block_deletions: true,
            ..protect("feature/*")
        },
    );
    let r = call(
        &w,
        "DELETE",
        "/repositories/42/git/refs/heads/feature/x",
        Some("writer"),
        None,
    )
    .await;
    assert_eq!(r.status, 422);
    assert_eq!(r.body, protected_error("Cannot delete this branch"));
    assert_eq!(
        read(&w, "/repositories/42/git/ref/heads/feature/x")
            .await
            .status,
        200
    );
}

#[tokio::test]
async fn admin_bypasses_a_non_admins_rule() {
    let w = world();
    w.deps.protections.add(
        RepoId::new(REPO).unwrap(),
        BranchProtection {
            lock_branch: Some(Enforcement::NonAdmins),
            ..protect("main")
        },
    );
    let body = json!({"sha": w.c1});
    let r = write(
        &w,
        "PATCH",
        "/repositories/42/git/refs/heads/main",
        "writer",
        body.clone(),
    )
    .await;
    assert_eq!(r.body, protected_error("Cannot change this locked branch"));
    let ok = write(
        &w,
        "PATCH",
        "/repositories/42/git/refs/heads/main",
        "admin",
        body,
    )
    .await;
    assert_eq!(ok.status, 200);
    assert_eq!(ok.body, ref_json("refs/heads/main", &w.c1, "commit"));
}

#[tokio::test]
async fn authorization_rule_message_has_the_docs_url() {
    let w = world();
    w.deps.protections.add(
        RepoId::new(REPO).unwrap(),
        BranchProtection {
            authorized_actors: Some([3].into()),
            ..protect("main")
        },
    );
    let r = write(
        &w,
        "PATCH",
        "/repositories/42/git/refs/heads/main",
        "writer",
        json!({"sha": w.c1}),
    )
    .await;
    assert_eq!(r.status, 422);
    assert_eq!(
        r.body,
        protected_error(&format!(
            "You're not authorized to push to this branch. Visit {DOCS}/repositories/configuring-branches-and-merges-in-your-repository/managing-protected-branches/about-protected-branches for more information."
        ))
    );
}

#[tokio::test]
async fn protected_create_is_reference_update_failed() {
    // Legacy create has no ProtectedBranchUpdateError rescue.
    let w = world();
    w.deps.protections.add(
        RepoId::new(REPO).unwrap(),
        BranchProtection {
            create_protected: true,
            lock_branch: Some(Enforcement::Everyone),
            ..protect("locked")
        },
    );
    let r = write(
        &w,
        "POST",
        "/repositories/42/git/refs",
        "writer",
        json!({"ref": "refs/heads/locked", "sha": w.c0}),
    )
    .await;
    assert_eq!(
        (r.status, r.body),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            error(422, "Reference update failed")
        )
    );
}

#[tokio::test]
async fn hook_rejection_on_create() {
    let w = world();
    w.deps
        .hooks
        .reject_when_name_contains("blocked", "remote: no thanks");
    let r = write(
        &w,
        "POST",
        "/repositories/42/git/refs",
        "writer",
        json!({"ref": "refs/heads/blocked", "sha": w.c0}),
    )
    .await;
    assert_eq!(r.status, 422);
    assert_eq!(
        r.body,
        error(
            422,
            "Could not create ref because a Git pre-receive hook failed.\n\nremote: no thanks"
        )
    );
    assert_eq!(
        read(&w, "/repositories/42/git/ref/heads/blocked")
            .await
            .status,
        404
    );
}

#[tokio::test]
async fn hook_rejection_on_update_and_delete() {
    let w = world();
    w.deps
        .hooks
        .reject_when_name_contains("feature", "remote: no thanks");
    let r = write(
        &w,
        "PATCH",
        "/repositories/42/git/refs/heads/feature/x",
        "writer",
        json!({"sha": w.c1}),
    )
    .await;
    assert_eq!(
        r.body,
        error(422, "Custom Hook Failed:\n\nremote: no thanks")
    );
    let d = call(
        &w,
        "DELETE",
        "/repositories/42/git/refs/heads/feature/x",
        Some("writer"),
        None,
    )
    .await;
    assert_eq!(
        d.body,
        error(422, "Custom Hook Failed:\n\nremote: no thanks")
    );
}

#[tokio::test]
async fn create_rejects_sha_like_and_head_names() {
    let w = world();
    let sha_name = format!("refs/heads/{}", "a".repeat(40));
    let r = write(
        &w,
        "POST",
        "/repositories/42/git/refs",
        "writer",
        json!({"ref": sha_name, "sha": w.c0}),
    )
    .await;
    assert_eq!(
        r.body,
        error(
            422,
            "Sorry, branch or tag names consisting of 40 or 64 hex characters are not allowed."
        )
    );
    let r = write(
        &w,
        "POST",
        "/repositories/42/git/refs",
        "writer",
        json!({"ref": "refs/heads/HEAD", "sha": w.c0}),
    )
    .await;
    assert_eq!(
        r.body,
        error(422, "Sorry, branches named 'HEAD' are not allowed.")
    );
    // Name guards run before protection rules and hooks.
    assert_eq!(w.deps.hooks.calls(), 0);
}

// ------------------------------------------------------------------ rulesets

fn branch_ruleset(id: u64, include: &str, rules: Vec<Rule>) -> Ruleset {
    Ruleset {
        id,
        name: format!("rs{id}"),
        source: Source::Repository,
        target: Target::Branch,
        enforcement: RulesetEnforcement::Active,
        ref_name: Some(RefNameCondition {
            include: vec![include.into()],
            exclude: vec![],
        }),
        bypass_actors: vec![],
        rules,
    }
}

#[tokio::test]
async fn ruleset_violation_on_update_and_delete_is_422_with_detailed_message() {
    let w = world();
    let repo = RepoId::new(REPO).unwrap();
    w.deps.rulesets.set_default_branch(repo, "main");
    w.deps.rulesets.add(
        repo,
        branch_ruleset(1, "~DEFAULT_BRANCH", vec![Rule::NonFastForward]),
    );
    w.deps
        .rulesets
        .add(repo, branch_ruleset(2, "refs/heads/feature/*", vec![Rule::Deletion]));
    let r = write(
        &w,
        "PATCH",
        "/repositories/42/git/refs/heads/main",
        "writer",
        json!({"sha": w.c2, "force": true}),
    )
    .await;
    assert_eq!(r.status, 422);
    assert_eq!(
        r.body,
        error(
            422,
            "Repository rule violations found\n\nCannot force-push to this branch\n\n"
        )
    );
    let r = call(
        &w,
        "DELETE",
        "/repositories/42/git/refs/heads/feature/x",
        Some("writer"),
        None,
    )
    .await;
    assert_eq!(r.status, 422);
    assert_eq!(
        r.body,
        error(
            422,
            "Repository rule violations found\n\nCannot delete this branch\n\n"
        )
    );
    assert_eq!(
        read(&w, "/repositories/42/git/ref/heads/main").await.body["object"]["sha"],
        json!(w.c0)
    );
}

#[tokio::test]
async fn ruleset_violation_on_create_is_reference_update_failed() {
    let w = world();
    w.deps.rulesets.add(
        RepoId::new(REPO).unwrap(),
        branch_ruleset(1, "~ALL", vec![Rule::Creation]),
    );
    let r = write(
        &w,
        "POST",
        "/repositories/42/git/refs",
        "writer",
        json!({"ref": "refs/heads/new", "sha": w.c0}),
    )
    .await;
    assert_eq!(
        (r.status, r.body),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            error(422, "Reference update failed")
        )
    );
}

#[tokio::test]
async fn ruleset_bypass_actor_may_write() {
    let w = world();
    let mut rs = branch_ruleset(1, "refs/heads/main", vec![Rule::Update]);
    rs.bypass_actors = vec![BypassActor {
        kind: BypassActorKind::RepositoryRole(RepoRole::Admin),
        mode: BypassMode::Always,
    }];
    w.deps.rulesets.add(RepoId::new(REPO).unwrap(), rs);
    let body = json!({"sha": w.c1});
    let r = write(&w, "PATCH", "/repositories/42/git/refs/heads/main", "writer", body.clone()).await;
    assert_eq!(
        r.body,
        error(
            422,
            "Repository rule violations found\n\nCannot update this protected ref.\n\n"
        )
    );
    let ok = write(&w, "PATCH", "/repositories/42/git/refs/heads/main", "admin", body).await;
    assert_eq!(ok.status, 200);
}

