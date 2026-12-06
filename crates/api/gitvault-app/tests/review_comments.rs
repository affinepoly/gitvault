//! Reviews with inline comments through the assembled application (the
//! live report: `POST /pulls/{n}/reviews` with `comments` answered 422
//! "comments are not supported"): pending reviews hold pending comments
//! until submitted, and every review comment route answers.

mod common;

use axum::http::StatusCode;
use serde_json::{json, Value};

use common::*;
use gitvault_authz::{RepoRole, RoleRef};
use gitvault_core::ids::RepoId;
use gitvault_repos::model::Account;

const HUBOT: u64 = 2;

fn collab_world() -> (World, String) {
    let w = world_with(|full| {
        full.core.accounts.insert(Account::user(HUBOT, "hubot"));
        full.core.abilities.grant_user(HUBOT, RepoId::new(REPO).unwrap(), RoleRef::Preset(RepoRole::Write));
    });
    let t = classic_token(&w, 2, HUBOT, &["repo"]);
    (w, t)
}

fn len(v: &Value) -> usize {
    v.as_array().map_or(usize::MAX, Vec::len)
}

#[tokio::test]
async fn pending_reviews_with_comments_are_submitted_through_events() {
    let (w, hubot) = collab_world();
    let r = w
        .send_as("POST", "/repos/octo/hello/pulls", Some(&hubot), Some(json!({"title": "F", "head": "feature", "base": "main"})))
        .await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);

    // An invalid comment saves nothing.
    let r = w
        .send(
            "POST",
            "/repos/octo/hello/pulls/1/reviews",
            Some(json!({"comments": [{"path": "nope.txt", "line": 1, "body": "x"}]})),
        )
        .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.raw);
    let r = w.send("GET", "/repos/octo/hello/pulls/1/reviews", None).await;
    assert_eq!(len(&r.body), 0, "{}", r.raw);

    // A pending review with a comment.
    let r = w
        .send(
            "POST",
            "/repos/octo/hello/pulls/1/reviews",
            Some(json!({"body": "Overall fine", "comments": [{"path": "feature.txt", "line": 1, "body": "pending note"}]})),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(r.body["state"], "PENDING", "{}", r.raw);
    let review = r.body["id"].as_u64().unwrap();

    // Pending comments are the author's only.
    let r = w.send("GET", "/repos/octo/hello/pulls/1/comments", None).await;
    assert_eq!(len(&r.body), 0, "{}", r.raw);
    let r = w.send("GET", &format!("/repos/octo/hello/pulls/1/reviews/{review}/comments"), None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(len(&r.body), 1, "{}", r.raw);
    assert_eq!(r.body[0]["body"], "pending note");
    assert_eq!(r.body[0]["pull_request_review_id"], review);
    assert!(r.body[0].get("line").is_none(), "without positioning: {}", r.raw);
    let r = w.send_as("GET", &format!("/repos/octo/hello/pulls/1/reviews/{review}/comments"), Some(&hubot), None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND, "{}", r.raw);

    // Submitting publishes them.
    let r = w.send("POST", &format!("/repos/octo/hello/pulls/1/reviews/{review}/events"), Some(json!({"event": "COMMENT"}))).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(r.body["state"], "COMMENTED", "{}", r.raw);
    let r = w.send_as("GET", "/repos/octo/hello/pulls/1/comments", Some(&hubot), None).await;
    assert_eq!(len(&r.body), 1, "{}", r.raw);
    assert_eq!(r.body[0]["line"], 1, "{}", r.raw);
    let comment = r.body[0]["id"].as_u64().unwrap();

    // The conversation shows the review and its thread.
    let r = w.send_as("GET", "/repos/octo/hello/issues/1/timeline", Some(&hubot), None).await;
    let kinds: Vec<&str> = r.body.as_array().unwrap().iter().filter_map(|e| e["event"].as_str()).collect();
    assert!(kinds.contains(&"reviewed") && kinds.contains(&"line-commented"), "{}", r.raw);

    // Replies, edits and deletion.
    let r = w
        .send_as(
            "POST",
            &format!("/repos/octo/hello/pulls/1/comments/{comment}/replies"),
            Some(&hubot),
            Some(json!({"body": "agreed"})),
        )
        .await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
    assert_eq!(r.body["in_reply_to_id"], comment, "{}", r.raw);
    let reply = r.body["id"].as_u64().unwrap();
    let r = w.send("PATCH", &format!("/repos/octo/hello/pulls/comments/{comment}"), Some(json!({"body": "edited"}))).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(r.body["body"], "edited");
    let r = w.send("GET", &format!("/repos/octo/hello/pulls/comments/{reply}"), None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    let r = w.send_as("DELETE", &format!("/repos/octo/hello/pulls/comments/{reply}"), Some(&hubot), None).await;
    assert_eq!(r.status, StatusCode::NO_CONTENT, "{}", r.raw);
    let r = w.send("GET", "/repos/octo/hello/pulls/comments", None).await;
    assert_eq!(len(&r.body), 1, "{}", r.raw);
}

#[tokio::test]
async fn a_submitted_review_publishes_its_comments_at_once() {
    let (w, hubot) = collab_world();
    let r = w
        .send_as("POST", "/repos/octo/hello/pulls", Some(&hubot), Some(json!({"title": "F", "head": "feature", "base": "main"})))
        .await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
    let r = w
        .send(
            "POST",
            "/repos/octo/hello/pulls/1/reviews",
            Some(json!({"event": "APPROVE", "comments": [
                {"path": "feature.txt", "line": 1, "body": "one"},
                {"path": "feature.txt", "position": 1, "body": "two"}
            ]})),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(r.body["state"], "APPROVED", "{}", r.raw);
    let r = w.send_as("GET", "/repos/octo/hello/pulls/1/comments", Some(&hubot), None).await;
    assert_eq!(len(&r.body), 2, "{}", r.raw);
}

#[tokio::test]
async fn submitted_reviews_carry_submitted_at() {
    let (w, hubot) = collab_world();
    let r = w
        .send_as("POST", "/repos/octo/hello/pulls", Some(&hubot), Some(json!({"title": "F", "head": "feature", "base": "main"})))
        .await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
    // A single inline comment creates a COMMENTED review.
    let r = w
        .send(
            "POST",
            "/repos/octo/hello/pulls/1/comments",
            Some(json!({"body": "nit", "path": "feature.txt", "line": 1, "commit_id": w.feature_sha})),
        )
        .await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
    // A pending review submitted through /events.
    let r = w.send("POST", "/repos/octo/hello/pulls/1/reviews", Some(json!({"body": "later"}))).await;
    let pending = r.body["id"].as_u64().unwrap();
    assert!(r.body["submitted_at"].is_null(), "{}", r.raw);
    let r = w
        .send("POST", &format!("/repos/octo/hello/pulls/1/reviews/{pending}/events"), Some(json!({"event": "COMMENT"})))
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert!(r.body["submitted_at"].is_string(), "{}", r.raw);

    let r = w.send("GET", "/repos/octo/hello/pulls/1/reviews", None).await;
    let reviews = r.body.as_array().unwrap();
    assert_eq!(reviews.len(), 2, "{}", r.raw);
    for review in reviews {
        assert!(review["submitted_at"].is_string(), "{}", r.raw);
    }
}
