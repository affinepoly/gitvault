//! Branch protection and rulesets enforced on every write path of the
//! assembled application (contents, git refs, merges, branch deletion),
//! with legacy's admin bypass: rules at the `non_admins` level (classic
//! protection without `enforce_admins`) are bypassed by repository admins;
//! force-push and deletion blocks never are.

mod common;

use axum::http::StatusCode;
use serde_json::{json, Value};

use common::*;
use gitvault_authz::{RepoRole, RoleRef};
use gitvault_core::ids::RepoId;
use gitvault_repos::model::Account;

const HUBOT: u64 = 2;

/// [`world`] plus `hubot` (id 2, write collaborator) and his `repo` token.
fn collab_world() -> (World, String) {
    let w = world_with(|full| {
        full.core.accounts.insert(Account::user(HUBOT, "hubot"));
        full.core.abilities.grant_user(HUBOT, RepoId::new(REPO).unwrap(), RoleRef::Preset(RepoRole::Write));
    });
    let t = classic_token(&w, 2, HUBOT, &["repo"]);
    (w, t)
}

async fn protect(w: &World, body: Value) {
    let r = w.send("PUT", "/repos/octo/hello/branches/main/protection", Some(body)).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    let r = w.send("GET", "/repos/octo/hello/branches/main/protection", None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
}

fn require_pr(enforce_admins: bool) -> Value {
    json!({
        "required_status_checks": null,
        "enforce_admins": enforce_admins,
        "required_pull_request_reviews": {"required_approving_review_count": 1},
        "restrictions": null
    })
}

async fn put_file(w: &World, token: &str, path: &str) -> Res {
    let body = json!({"message": "direct", "content": "aGk=", "branch": "main"});
    w.send_as("PUT", &format!("/repos/octo/hello/contents/{path}"), Some(token), Some(body)).await
}

#[tokio::test]
async fn require_pull_request_blocks_direct_contents_writes() {
    let (w, hubot) = collab_world();
    protect(&w, require_pr(false)).await;
    let r = put_file(&w, &hubot, "x.txt").await;
    assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.raw);
    assert_eq!(r.body["message"], "Could not create file: Changes must be made through a pull request.", "{}", r.raw);
    // An admin bypasses a rule enforced for non-admins only
    // (protected_branch_rule_provider.rb can_bypass?).
    let octo = w.token.clone();
    let r = put_file(&w, &octo, "y.txt").await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);

    // With enforce_admins the admin is refused too.
    protect(&w, require_pr(true)).await;
    let r = put_file(&w, &octo, "z.txt").await;
    assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.raw);
}

fn repo_dir(w: &World) -> std::path::PathBuf {
    gitvault_git::FlatLocator::new(w.tmp.path()).path_for(RepoId::new(REPO).unwrap())
}

/// A commit on top of `parent` (and `second`, making it a merge commit).
fn commit_on(w: &World, parent: &str, second: Option<&str>) -> String {
    let dir = repo_dir(w);
    let tree = git(&dir, &["rev-parse", &format!("{parent}^{{tree}}")], None);
    let mut args = vec!["commit-tree", tree.as_str(), "-p", parent];
    if let Some(s) = second {
        args.extend(["-p", s]);
    }
    args.extend(["-m", "next"]);
    git(&dir, &args, None)
}

async fn move_main(w: &World, token: &str, sha: &str, force: bool) -> Res {
    let body = json!({"sha": sha, "force": force});
    w.send_as("PATCH", "/repos/octo/hello/git/refs/heads/main", Some(token), Some(body)).await
}

#[tokio::test]
async fn git_ref_updates_follow_classic_protection() {
    let (w, hubot) = collab_world();
    let octo = w.token.clone();
    protect(&w, require_pr(false)).await;
    let next = commit_on(&w, &w.main_sha, None);

    // Require a pull request: refused for a writer (422, git_refs.rb:267),
    // bypassed by the admin.
    let r = move_main(&w, &hubot, &next, false).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.raw);
    assert_eq!(r.body["message"], "Changes must be made through a pull request.", "{}", r.raw);
    let r = w
        .send_as("POST", "/repos/octo/hello/git/refs", Some(&hubot), Some(json!({"ref": "refs/heads/other", "sha": next})))
        .await;
    assert_eq!(r.status, StatusCode::CREATED, "an unprotected branch: {}", r.raw);
    let r = move_main(&w, &octo, &next, false).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);

    // Force pushes and deletions are blocked by default and never
    // bypassed by admins (protected_branch_rule_provider.rb:89).
    let r = move_main(&w, &octo, &w.main_sha, true).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.raw);
    // One unbypassable failure reports every failed rule (rule_suite.rb).
    assert_eq!(r.body["message"], "Changes must be made through a pull request. Cannot force-push to this branch", "{}", r.raw);
    // (main is the default branch, which is never deleted: protect feature.)
    let r = w.send("PUT", "/repos/octo/hello/branches/feature/protection", Some(require_pr(false))).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    let r = w.send("DELETE", "/repos/octo/hello/git/refs/heads/feature", None).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.raw);
    assert_eq!(r.body["message"], "Cannot delete this branch", "{}", r.raw);
    let r = w.send("GET", "/repos/octo/hello/git/refs/heads/main", None).await;
    assert_eq!(r.body["object"]["sha"], next, "{}", r.raw);

    // allow_force_pushes / allow_deletions lift them.
    let mut body = require_pr(false);
    body["allow_force_pushes"] = json!(true);
    body["allow_deletions"] = json!(true);
    protect(&w, body.clone()).await;
    let r = move_main(&w, &octo, &w.main_sha, true).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    let r = w.send("PUT", "/repos/octo/hello/branches/feature/protection", Some(body)).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    let r = w.send("DELETE", "/repos/octo/hello/git/refs/heads/feature", None).await;
    assert_eq!(r.status, StatusCode::NO_CONTENT, "{}", r.raw);
}

#[tokio::test]
async fn linear_history_status_checks_and_signatures() {
    let (w, hubot) = collab_world();
    let octo = w.token.clone();

    // Linear history: a merge commit is refused, a plain one accepted.
    protect(
        &w,
        json!({"required_status_checks": null, "enforce_admins": false, "required_pull_request_reviews": null,
               "restrictions": null, "required_linear_history": true}),
    )
    .await;
    let merge = commit_on(&w, &w.main_sha, Some(&w.feature_sha));
    let r = move_main(&w, &hubot, &merge, false).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.raw);
    assert_eq!(r.body["message"], "This branch must not contain merge commits.", "{}", r.raw);
    let r = put_file(&w, &hubot, "linear.txt").await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);

    // Required status checks: nothing has reported, so a writer is refused;
    // the admin bypasses without enforce_admins.
    protect(
        &w,
        json!({"required_status_checks": {"strict": false, "contexts": ["ci"]}, "enforce_admins": false,
               "required_pull_request_reviews": null, "restrictions": null}),
    )
    .await;
    let r = put_file(&w, &hubot, "checks.txt").await;
    assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.raw);
    let r = put_file(&w, &octo, "checks.txt").await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);

    // Required signatures: unsigned commits are refused.
    protect(&w, json!({"required_status_checks": null, "enforce_admins": true, "required_pull_request_reviews": null, "restrictions": null}))
        .await;
    let r = w.send("POST", "/repos/octo/hello/branches/main/protection/required_signatures", None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    let head = w.send("GET", "/repos/octo/hello/git/refs/heads/main", None).await.body["object"]["sha"].as_str().unwrap().to_owned();
    let next = commit_on(&w, &head, None);
    let r = move_main(&w, &octo, &next, false).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.raw);
    assert_eq!(r.body["message"], "Commits must have verified signatures.", "{}", r.raw);
}

/// Without approvals a writer cannot merge; the admin can (bypass without
/// enforce_admins).
#[tokio::test]
async fn merges_and_admin_bypass_of_required_reviews() {
    let (w, hubot) = collab_world();
    protect(&w, require_pr(false)).await;
    let r = w
        .send_as("POST", "/repos/octo/hello/pulls", Some(&hubot), Some(json!({"title": "F", "head": "feature", "base": "main"})))
        .await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
    let r = w.send_as("PUT", "/repos/octo/hello/pulls/1/merge", Some(&hubot), Some(json!({}))).await;
    assert_eq!(r.status, StatusCode::METHOD_NOT_ALLOWED, "{}", r.raw);
    let r = w.send("PUT", "/repos/octo/hello/pulls/1/merge", Some(json!({}))).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
}

/// Rulesets have no implicit admin bypass: only listed bypass actors.
#[tokio::test]
async fn rulesets_bind_admins_too() {
    let (w, hubot) = collab_world();
    let octo = w.token.clone();
    let r = w
        .send(
            "POST",
            "/repos/octo/hello/rulesets",
            Some(json!({
                "name": "main",
                "target": "branch",
                "enforcement": "active",
                "conditions": {"ref_name": {"include": ["~DEFAULT_BRANCH", "refs/heads/feature"], "exclude": []}},
                "rules": [{"type": "update"}, {"type": "deletion"}]
            })),
        )
        .await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
    for t in [&hubot, &octo] {
        let r = put_file(&w, t, "rules.txt").await;
        assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.raw);
        assert!(r.raw.contains("Repository rule violations found"), "{}", r.raw);
    }
    let next = commit_on(&w, &w.main_sha, None);
    let r = move_main(&w, &octo, &next, false).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.raw);
    let r = w.send("DELETE", "/repos/octo/hello/git/refs/heads/feature", None).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.raw);
    assert!(r.raw.contains("Repository rule violations found"), "{}", r.raw);
    // Other branches are not targeted.
    let r = w.send("POST", "/repos/octo/hello/git/refs", Some(json!({"ref": "refs/heads/other", "sha": next}))).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
    let r = w.send("DELETE", "/repos/octo/hello/git/refs/heads/other", None).await;
    assert_eq!(r.status, StatusCode::NO_CONTENT, "{}", r.raw);
}

/// The settings form sent wildcard patterns to the classic protection
/// endpoint. Legacy looks the name up as a branch (`repo.heads.find`), so
/// a pattern is a branch that does not exist: after the access check,
/// `ensure_branch_exists!` answers 404 "Branch not found"
/// (repository_branches.rb:276-290, 1355-1359). Patterns belong to
/// rulesets; nothing is stored.
#[tokio::test]
async fn classic_protection_takes_branch_names_not_patterns() {
    let (w, hubot) = collab_world();
    for path in ["release/*", "feat-*", "release%2F%2A", "*", "**/*"] {
        for method in ["PUT", "GET", "DELETE"] {
            let uri = format!("/repos/octo/hello/branches/{path}/protection");
            let body = (method == "PUT").then(|| require_pr(false));
            let r = w.send(method, &uri, body).await;
            assert_eq!(r.status, StatusCode::NOT_FOUND, "{method} {path}: {}", r.raw);
            assert_eq!(r.body["message"], "Branch not found", "{method} {path}: {}", r.raw);
            assert!(r.body["documentation_url"].is_string(), "{}", r.raw);
        }
    }
    // A writer who is not an admin fails the access check first, as in legacy.
    let r = w.send_as("PUT", "/repos/octo/hello/branches/feat-*/protection", Some(&hubot), Some(require_pr(false))).await;
    let expected = w.send_as("PUT", "/repos/octo/hello/branches/main/protection", Some(&hubot), Some(require_pr(false))).await;
    assert_eq!(r.status, expected.status, "{}", r.raw);
    assert_eq!(r.body["message"], expected.body["message"], "{}", r.raw);
    // Nothing was protected.
    let r = w.send("GET", "/repos/octo/hello/branches/main/protection", None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND, "{}", r.raw);
    assert_eq!(r.body["message"], "Branch not protected", "{}", r.raw);
}
