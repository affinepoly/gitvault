//! The collab group mounted in the full application: one request per crate
//! through public URLs, the shared issue/pull/discussion numbers and the
//! pull request review policy read from the protection stores.

mod common;

use axum::http::StatusCode;
use serde_json::json;

use common::*;
use gitvault_app::Full;
use gitvault_auth::format::{generate_oauth, TokenKind};
use gitvault_auth::token::{FineGrantedAccess, Grant, PermissionLevel, RepositorySelection, StoredToken, Target, TokenAccess};
use gitvault_auth::TokenStore;
use gitvault_authz::{RepoRole, RoleRef};
use gitvault_core::ids::RepoId;
use gitvault_repos::model::Account;

const HUBOT: u64 = 2;

/// A classic token for `actor` with `scopes`.
fn token_for(full: &Full, id: u64, actor: u64, scopes: &[&str]) -> String {
    let t = generate_oauth(TokenKind::ClassicPat);
    full.core
        .tokens
        .store()
        .insert(StoredToken {
            id,
            actor_id: actor,
            kind: TokenKind::ClassicPat,
            hashed_token: t.hashed.clone(),
            token_last_eight: t.last_eight.clone(),
            access: TokenAccess::Scopes(scopes.iter().map(|s| s.to_string()).collect()),
            expires_at: None,
            accessed_at: None,
            created_at: 1_600_000_000,
            app_token_expiration_enabled: false,
        })
        .unwrap();
    t.raw
}

/// [`world`] plus `hubot` (id 2), a collaborator with write access, and
/// his `repo` token.
fn collab_world() -> (World, String) {
    let mut hubot_token = String::new();
    let w = world_with(|full| {
        full.core.accounts.insert(Account::user(HUBOT, "hubot"));
        full.core.abilities.grant_user(HUBOT, RepoId::new(REPO).unwrap(), RoleRef::Preset(RepoRole::Write));
        hubot_token = token_for(full, 2, HUBOT, &["repo"]);
    });
    (w, hubot_token)
}

#[tokio::test]
async fn issues_are_served() {
    let (w, _) = collab_world();
    let r = w.send("POST", "/repos/octo/hello/issues", Some(json!({"title": "Bug"}))).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
    assert_eq!(r.body["number"], 1);
    let r = w.send("GET", "/repos/octo/hello/issues/1", None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(r.body["title"], "Bug");
    let r = w.send("GET", "/repos/octo/hello/issues/99", None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    let r = w.send("GET", "/repos/octo/hello/labels", None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    // Unknown paths under a dispatched segment are the JSON 404.
    let r = w.send("GET", "/repos/octo/hello/issues/1/nope/nope", None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    assert_eq!(r.body["message"], "Not Found");
}

/// A classic token without `public_repo` / `repo` may read a public
/// repository's issues but not write them (`oauth_allows_access?`).
#[tokio::test]
async fn classic_tokens_need_repo_scope_to_write_issues() {
    let mut weak = String::new();
    let w = world_with(|full| weak = token_for(full, 3, OCTO, &["user"]));
    let r = w.send_as("GET", "/repos/octo/hello/issues", Some(&weak), None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    let r = w.send_as("POST", "/repos/octo/hello/issues", Some(&weak), Some(json!({"title": "x"}))).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND, "{}", r.raw);
    let r = w.send("POST", "/repos/octo/hello/issues", Some(json!({"title": "x"}))).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
}

#[tokio::test]
async fn pulls_are_served_and_back_onto_issues() {
    let (w, _) = collab_world();
    let r = w
        .send("POST", "/repos/octo/hello/pulls", Some(json!({"title": "Feature", "head": "feature", "base": "main"})))
        .await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
    assert_eq!(r.body["number"], 1);
    let r = w.send("GET", "/repos/octo/hello/pulls/1", None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(r.body["head"]["sha"], w.feature_sha);
    // The backing issue is a pull request.
    let r = w.send("GET", "/repos/octo/hello/issues/1", None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert!(r.body.get("pull_request").is_some_and(|v| !v.is_null()), "{}", r.raw);
}

/// Classic protection requiring one approval: the merge is refused until
/// a collaborator approves, then it goes through.
#[tokio::test]
async fn merges_follow_the_protection_review_policy() {
    let (w, hubot) = collab_world();
    let r = w
        .send(
            "PUT",
            "/repos/octo/hello/branches/main/protection",
            Some(json!({
                "required_status_checks": null,
                "enforce_admins": true,
                "required_pull_request_reviews": {"required_approving_review_count": 1},
                "restrictions": null
            })),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    let r = w
        .send("POST", "/repos/octo/hello/pulls", Some(json!({"title": "Feature", "head": "feature", "base": "main"})))
        .await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);

    let r = w.send("PUT", "/repos/octo/hello/pulls/1/merge", Some(json!({}))).await;
    assert_ne!(r.status, StatusCode::OK, "{}", r.raw);
    let r = w.send("GET", "/repos/octo/hello/pulls/1/merge", None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND, "not merged: {}", r.raw);

    let r = w
        .send_as("POST", "/repos/octo/hello/pulls/1/reviews", Some(&hubot), Some(json!({"event": "APPROVE"})))
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(r.body["state"], "APPROVED");

    let r = w.send("PUT", "/repos/octo/hello/pulls/1/merge", Some(json!({}))).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(r.body["merged"], true);
    let r = w.send("GET", "/repos/octo/hello/pulls/1/merge", None).await;
    assert_eq!(r.status, StatusCode::NO_CONTENT, "{}", r.raw);
}

/// Issues, pull requests and discussions take their numbers from one
/// per-repository sequence.
#[tokio::test]
async fn issues_pulls_and_discussions_share_numbers() {
    use gitvault_discussions::ids::UserId;
    use gitvault_discussions::{Access, NewDiscussion};

    let (w, _) = collab_world();
    let r = w.send("POST", "/repos/octo/hello/issues", Some(json!({"title": "Bug"}))).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
    assert_eq!(r.body["number"], 1);
    let r = w
        .send("POST", "/repos/octo/hello/pulls", Some(json!({"title": "Feature", "head": "feature", "base": "main"})))
        .await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
    assert_eq!(r.body["number"], 2);

    // The REST API has no discussion writes: create one through the domain
    // service the backend serves from.
    let repo = RepoId::new(REPO).unwrap();
    let svc = &w.full.collab.discussions;
    let r = w.send("GET", "/repos/octo/hello/discussions", None).await;
    assert_eq!(r.status, StatusCode::GONE, "discussions are off until enabled: {}", r.raw);
    let r = w.send("PATCH", "/repos/octo/hello", Some(json!({"has_discussions": true}))).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(r.body["has_discussions"], true, "{}", r.raw);
    let categories = svc.enable(repo, 1_700_000_000).await.unwrap();
    let access = Access::new(UserId(OCTO), Some(RepoRole::Admin));
    let new = NewDiscussion {
        repo,
        category: categories[0].id,
        author: UserId(OCTO),
        title: "Ideas".into(),
        body: "Let's talk".into(),
    };
    let (d, _) = svc.create_discussion(&access, new, None, 1_700_000_000).await.unwrap();
    assert_eq!(d.number.0, 3);

    let r = w.send("GET", "/repos/octo/hello/discussions/3", None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(r.body["number"], 3);
    assert_eq!(r.body["title"], "Ideas");
    let r = w.send("GET", "/repos/octo/hello/discussions/3/comments", None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    // A fourth issue continues the sequence.
    let r = w.send("POST", "/repos/octo/hello/issues", Some(json!({"title": "Next"}))).await;
    assert_eq!(r.body["number"], 4, "{}", r.raw);
}

/// Issue comments, reactions and events (gitvault-api-timeline).
#[tokio::test]
async fn issue_comments_are_served() {
    let (w, _) = collab_world();
    let r = w.send("POST", "/repos/octo/hello/issues", Some(json!({"title": "Bug"}))).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
    let r = w.send("POST", "/repos/octo/hello/issues/1/comments", Some(json!({"body": "Me too"}))).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
    let id = r.body["id"].as_u64().unwrap();
    let r = w.send("GET", "/repos/octo/hello/issues/1/comments", None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(r.body.as_array().map(Vec::len), Some(1));
    let r = w.send("GET", &format!("/repos/octo/hello/issues/comments/{id}"), None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(r.body["body"], "Me too");
    let r = w.send("POST", &format!("/repos/octo/hello/issues/comments/{id}/reactions"), Some(json!({"content": "heart"}))).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
    let r = w.send("GET", "/repos/octo/hello/issues/1/events", None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    // An anonymous caller may read but not comment.
    let r = w.send_as("POST", "/repos/octo/hello/issues/1/comments", None, Some(json!({"body": "x"}))).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED, "{}", r.raw);
}

/// Pull request review comments (gitvault-api-review-comments).
#[tokio::test]
async fn review_comments_are_served() {
    let (w, _) = collab_world();
    let r = w
        .send("POST", "/repos/octo/hello/pulls", Some(json!({"title": "Feature", "head": "feature", "base": "main"})))
        .await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
    let r = w
        .send(
            "POST",
            "/repos/octo/hello/pulls/1/comments",
            Some(json!({"body": "Nice", "commit_id": w.feature_sha, "path": "feature.txt", "line": 1, "side": "RIGHT"})),
        )
        .await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
    let r = w.send("GET", "/repos/octo/hello/pulls/1/comments", None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(r.body.as_array().map(Vec::len), Some(1));
    let r = w.send("GET", "/repos/octo/hello/pulls/comments", None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
}

/// Commit comments: per-commit list and create through the commits splat,
/// the rest through the crate's own routes.
#[tokio::test]
async fn commit_comments_are_served() {
    let mut weak = String::new();
    let w = world_with(|full| weak = token_for(full, 3, OCTO, &["user"]));
    let r = w.send("POST", "/repos/octo/hello/commits/main/comments", Some(json!({"body": "Great"}))).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
    assert_eq!(r.body["commit_id"], w.main_sha);
    let id = r.body["id"].as_u64().unwrap();
    let r = w.send("GET", "/repos/octo/hello/commits/main/comments", None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(r.body.as_array().map(Vec::len), Some(1));
    let r = w.send("GET", "/repos/octo/hello/comments", None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    let r = w.send("GET", &format!("/repos/octo/hello/comments/{id}"), None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(r.body["body"], "Great");
    // A splat POST that is not `<ref>/comments` is no route.
    let r = w.send("POST", "/repos/octo/hello/commits/main", Some(json!({"body": "x"}))).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND, "{}", r.raw);
    // A token without `public_repo` cannot comment (`repo_contents_reader`
    // needs `oauth_allows_access?`), but can read.
    let r = w
        .send_as("POST", "/repos/octo/hello/commits/main/comments", Some(&weak), Some(json!({"body": "x"})))
        .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND, "{}", r.raw);
    let r = w.send_as("GET", "/repos/octo/hello/commits/main/comments", Some(&weak), None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
}

/// Notifications (gitvault-api-notify): the roles' classic scopes apply.
#[tokio::test]
async fn notifications_are_served() {
    let mut weak = String::new();
    let w = world_with(|full| weak = token_for(full, 3, OCTO, &["user"]));
    let r = w.send("GET", "/notifications", None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(r.body, json!([]));
    let r = w.send_as("GET", "/notifications", Some(&weak), None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND, "no notifications or repo scope: {}", r.raw);
    let r = w.send("PUT", "/repos/octo/hello/subscription", Some(json!({"subscribed": true}))).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    let r = w.send("GET", "/repos/octo/hello/subscription", None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(r.body["subscribed"], true);
    let r = w.send_as("GET", "/repos/octo/hello/subscription", Some(&weak), None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND, "{}", r.raw);
    // The watchers list is public.
    let r = w.send_as("GET", "/repos/octo/hello/subscribers", None, None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
}

/// Events (gitvault-api-activity).
#[tokio::test]
async fn events_are_served() {
    let w = world();
    let r = w.send("GET", "/repos/octo/hello/events", None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(r.body, json!([]));
    let r = w.send_as("GET", "/events", None, None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    let r = w.send("GET", "/users/octo/events", None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
}

/// Search (gitvault-api-search): repositories are not indexed yet (issue
/// search is covered in `search.rs`).
#[tokio::test]
async fn search_is_served() {
    let w = world();
    let r = w.send("GET", "/search/repositories?q=hello", None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(r.body["total_count"], 0);
    let r = w.send("GET", "/search/issues", None).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.raw);
}

/// Projects (gitvault-api-projects): narrowed credentials are refused
/// until grants carry project permissions.
#[tokio::test]
async fn projects_are_served() {
    let w = world();
    let r = w.send_as("GET", "/users/octo/projectsV2", None, None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(r.body, json!([]));
    let r = w.send_as("GET", "/users/octo/projectsV2/1", None, None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND, "{}", r.raw);
}

/// A fine-grained token for `actor` on all of octo's repositories with
/// `permissions`.
fn fine_grained_for(full: &Full, id: u64, actor: u64, permissions: &[(&str, PermissionLevel)]) -> String {
    let t = gitvault_auth::format::generate_fine_grained();
    let grant = Grant {
        target: Target::User(OCTO),
        repository_selection: RepositorySelection::All,
        repository_ids: Vec::new(),
        permissions: permissions.iter().map(|(k, v)| (k.to_string(), *v)).collect(),
    };
    full.core
        .tokens
        .store()
        .insert(StoredToken {
            id,
            actor_id: actor,
            kind: TokenKind::FineGrained,
            hashed_token: t.hashed.clone(),
            token_last_eight: t.last_eight.clone(),
            access: TokenAccess::FineGrained(FineGrantedAccess { grants: vec![grant] }),
            expires_at: None,
            accessed_at: None,
            created_at: 1_600_000_000,
            app_token_expiration_enabled: false,
        })
        .unwrap();
    t.raw
}

/// Core has no issue permission: the crates would read a fine-grained
/// token's `contents: write` as issue write. The credential layer reads
/// `issues` itself.
#[tokio::test]
async fn fine_grained_tokens_need_the_issues_permission() {
    let (mut contents, mut issues) = (String::new(), String::new());
    let w = world_with(|full| {
        contents = fine_grained_for(full, 3, OCTO, &[("contents", PermissionLevel::Write)]);
        issues = fine_grained_for(
            full,
            4,
            OCTO,
            &[("contents", PermissionLevel::Read), ("issues", PermissionLevel::Write)],
        );
    });
    let body = json!({"title": "Bug"});
    let r = w.send_as("POST", "/repos/octo/hello/issues", Some(&contents), Some(body.clone())).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "{}", r.raw);
    assert_eq!(r.body["message"], "Resource not accessible by personal access token");
    // Public repository: reads need no permission.
    let r = w.send_as("GET", "/repos/octo/hello/issues", Some(&contents), None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    let r = w.send_as("POST", "/repos/octo/hello/issues", Some(&issues), Some(body)).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
    // Pull requests are their own permission.
    let r = w
        .send_as(
            "POST",
            "/repos/octo/hello/pulls",
            Some(&issues),
            Some(json!({"title": "Feature", "head": "feature", "base": "main"})),
        )
        .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "{}", r.raw);
}

/// The review policy hook reads the protection stores.
#[tokio::test]
async fn the_review_policy_comes_from_the_protection_stores() {
    use gitvault_api_pulls::ReviewPolicyLookup;
    use gitvault_app::mount::collab::pulls::review_policy;

    let w = world();
    let repo = RepoId::new(REPO).unwrap();
    assert_eq!(review_policy(&w.full, repo, "main"), ReviewPolicyLookup::NotRequired);
    let r = w
        .send(
            "PUT",
            "/repos/octo/hello/branches/main/protection",
            Some(json!({
                "required_status_checks": null,
                "enforce_admins": false,
                "required_pull_request_reviews": {"required_approving_review_count": 2, "dismiss_stale_reviews": true},
                "restrictions": null
            })),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    match review_policy(&w.full, repo, "main") {
        ReviewPolicyLookup::Required(p) => {
            assert_eq!(p.required_approving_review_count, 2);
            assert!(p.dismiss_stale_reviews_on_push);
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(review_policy(&w.full, repo, "feature"), ReviewPolicyLookup::NotRequired);
}

/// Issue, comment and pull request bodies carry real comment counts,
/// timestamps and author associations (`CommentAuthorAssociation`).
#[tokio::test]
async fn bodies_carry_counts_timestamps_and_associations() {
    use gitvault_authz::OrgRole;
    use gitvault_repos::model::{NetworkId, Repository, Visibility};
    const ACME: u64 = 10;
    let (w, hubot) = {
        let mut hubot_token = String::new();
        let w = world_with(|full| {
            full.core.accounts.insert(Account::user(HUBOT, "hubot"));
            full.core.abilities.grant_user(HUBOT, RepoId::new(REPO).unwrap(), RoleRef::Preset(RepoRole::Write));
            hubot_token = token_for(full, 2, HUBOT, &["repo"]);
            let acme = Account::org(ACME, "acme");
            full.core.accounts.insert(acme.clone());
            full.core.abilities.set_org_role(OCTO, ACME, OrgRole::Member);
            full.core.repos.put(Repository {
                id: RepoId::new(2).unwrap(),
                owner_id: ACME,
                owner_login: "acme".into(),
                owner_kind: acme.kind,
                name: "tools".into(),
                description: None,
                homepage: None,
                visibility: Visibility::Public,
                archived: false,
                locked: false,
                default_branch: "main".into(),
                parent_id: None,
                network_id: NetworkId(2),
                active: true,
                is_template: false,
                has_issues: true,
                has_projects: true,
                has_wiki: true,
                created_at: 1_600_000_000,
                updated_at: 1_600_000_000,
                pushed_at: None,
            });
        });
        (w, hubot_token)
    };
    let is_time = |v: &serde_json::Value| v.as_str().is_some_and(|s| s.len() == 20 && s.ends_with('Z'));

    // The owner of a user-owned repository is OWNER.
    let r = w.send("POST", "/repos/octo/hello/issues", Some(json!({"title": "Bug"}))).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
    assert_eq!(r.body["author_association"], "OWNER");
    assert_eq!(r.body["comments"], 0);
    assert!(is_time(&r.body["created_at"]) && is_time(&r.body["updated_at"]), "{}", r.raw);
    assert_eq!(r.body["closed_at"], serde_json::Value::Null);

    // A collaborator's comment: COLLABORATOR, with timestamps; the issue counts it.
    let r = w.send_as("POST", "/repos/octo/hello/issues/1/comments", Some(&hubot), Some(json!({"body": "Me too"}))).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
    assert_eq!(r.body["author_association"], "COLLABORATOR");
    assert!(is_time(&r.body["created_at"]) && is_time(&r.body["updated_at"]), "{}", r.raw);
    let r = w.send("GET", "/repos/octo/hello/issues/1", None).await;
    assert_eq!(r.body["comments"], 1, "{}", r.raw);
    let r = w.send("GET", "/repos/octo/hello/issues/1/comments", None).await;
    assert_eq!(r.body[0]["author_association"], "COLLABORATOR", "{}", r.raw);

    // Closing stamps closed_at.
    let r = w.send("PATCH", "/repos/octo/hello/issues/1", Some(json!({"state": "closed"}))).await;
    assert!(is_time(&r.body["closed_at"]), "{}", r.raw);

    // A pull request by the collaborator, with an issue comment from the owner.
    let r = w
        .send_as("POST", "/repos/octo/hello/pulls", Some(&hubot), Some(json!({"title": "Feature", "head": "feature", "base": "main"})))
        .await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
    assert_eq!(r.body["author_association"], "COLLABORATOR");
    assert_eq!(r.body["comments"], 0);
    let r = w.send("POST", "/repos/octo/hello/issues/2/comments", Some(json!({"body": "LGTM"}))).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
    assert_eq!(r.body["author_association"], "OWNER");
    let r = w.send("GET", "/repos/octo/hello/pulls/2", None).await;
    assert_eq!(r.body["comments"], 1, "{}", r.raw);
    assert_eq!(r.body["review_comments"], 0, "{}", r.raw);
    assert!(is_time(&r.body["created_at"]) && is_time(&r.body["updated_at"]), "{}", r.raw);
    let r = w.send("GET", "/repos/octo/hello/issues/2", None).await;
    assert_eq!(r.body["comments"], 1, "{}", r.raw);
    assert_eq!(r.body["author_association"], "COLLABORATOR", "{}", r.raw);

    // Organization repositories: never OWNER; a member is MEMBER to other
    // members, and (memberships being private) NONE to anonymous callers.
    let r = w.send("POST", "/repos/acme/tools/issues", Some(json!({"title": "Org bug"}))).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
    assert_eq!(r.body["author_association"], "MEMBER");
    let r = w.send_as("GET", "/repos/acme/tools/issues/1", None, None).await;
    assert_eq!(r.body["author_association"], "NONE", "{}", r.raw);
}
