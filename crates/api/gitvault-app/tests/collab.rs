//! The collab group mounted in the full application: one request per crate
//! through public URLs, the shared issue/pull/discussion numbers and the
//! pull request review policy read from the protection stores.

mod common;

use axum::http::StatusCode;
use serde_json::json;

use common::*;
use gitvault_app::Full;
use gitvault_auth::format::{generate_oauth, TokenKind};
use gitvault_auth::token::{StoredToken, TokenAccess};
use gitvault_auth::TokenStore;
use gitvault_authz::{RepoRole, RoleRef};
use gitvault_core::ids::RepoId;
use gitvault_git::FlatLocator;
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
/// his `repo` token; merges can build commits.
fn collab_world() -> (World, String) {
    let mut hubot_token = String::new();
    let w = world_with(|full| {
        full.core.accounts.insert(Account::user(HUBOT, "hubot"));
        full.core.abilities.grant_user(HUBOT, RepoId::new(REPO).unwrap(), RoleRef::Preset(RepoRole::Write));
        hubot_token = token_for(full, 2, HUBOT, &["repo"]);
    });
    w.full.collab.merger.set_locator(FlatLocator::new(w.tmp.path()));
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
    use gitvault_api_discussions::gitvault_discussions::ids::UserId;
    use gitvault_api_discussions::gitvault_discussions::{Access, NewDiscussion};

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
