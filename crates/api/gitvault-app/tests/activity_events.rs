//! Activity events through the assembled application (the live report:
//! the repository Activity page, the user's events and the dashboard feed
//! stayed empty after issues, comments, pull requests and pushes). The
//! outbox consumer records them; visibility follows the repository's.

mod common;

use axum::http::StatusCode;
use serde_json::{json, Value};

use common::*;
use gitvault_repos::model::Account;

const HUBOT: u64 = 2;

fn kinds(v: &Value) -> Vec<String> {
    v.as_array()
        .unwrap_or_else(|| panic!("not a list: {v}"))
        .iter()
        .map(|e| {
            let t = e["type"].as_str().unwrap_or_default();
            match e["payload"]["action"].as_str() {
                Some(a) => format!("{t}:{a}"),
                None => t.to_owned(),
            }
        })
        .collect()
}

#[tokio::test]
async fn writes_record_activity_events_with_repository_visibility() {
    let w = world_with(|full| {
        full.core.accounts.insert(Account::user(HUBOT, "hubot"));
    });
    let hubot = classic_token(&w, 2, HUBOT, &["repo", "notifications"]);

    // hubot watches the repository: its dashboard receives the events.
    let r = w.send_as("PUT", "/repos/octo/hello/subscription", Some(&hubot), Some(json!({"subscribed": true}))).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);

    let r = w.send("POST", "/repos/octo/hello/issues", Some(json!({"title": "Bug", "body": "broken"}))).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
    let r = w.send("POST", "/repos/octo/hello/issues/1/comments", Some(json!({"body": "looking"}))).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
    let r = w.send("PATCH", "/repos/octo/hello/issues/1", Some(json!({"state": "closed"}))).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    let r = w.send("POST", "/repos/octo/hello/pulls", Some(json!({"title": "F", "head": "feature", "base": "main"}))).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
    let r = w
        .send("PUT", "/repos/octo/hello/contents/new.txt", Some(json!({"message": "add new", "content": "bmV3Cg=="})))
        .await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
    let r = w
        .send("POST", "/repos/octo/hello/git/refs", Some(json!({"ref": "refs/heads/topic", "sha": w.main_sha})))
        .await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
    let r = w.send("DELETE", "/repos/octo/hello/git/refs/heads/topic", None).await;
    assert_eq!(r.status, StatusCode::NO_CONTENT, "{}", r.raw);

    let expected = [
        "DeleteEvent",
        "CreateEvent",
        "PushEvent",
        "PullRequestEvent:opened",
        "IssuesEvent:closed",
        "IssueCommentEvent:created",
        "IssuesEvent:opened",
    ];
    let r = w.send_as("GET", "/repos/octo/hello/events", None, None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(kinds(&r.body), expected, "{}", r.raw);
    let push = &r.body[2];
    assert_eq!(push["actor"]["login"], "octo");
    assert_eq!(push["repo"]["name"], "octo/hello");
    assert_eq!(push["public"], true);
    assert_eq!(push["payload"]["ref"], "refs/heads/main", "{}", push);
    assert_eq!(push["payload"]["commits"][0]["message"], "add new", "{}", push);
    assert_eq!(r.body[1]["payload"]["ref"], "topic");
    assert_eq!(r.body[3]["payload"]["pull_request"]["title"], "F");
    assert_eq!(r.body[5]["payload"]["comment"]["body"], "looking");

    let r = w.send_as("GET", "/users/octo/events/public", None, None).await;
    assert_eq!(kinds(&r.body), expected, "{}", r.raw);
    let r = w.send_as("GET", "/repos/octo/hello/issues/events", None, None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    let r = w.send_as("GET", "/users/hubot/received_events", Some(&hubot), None).await;
    assert_eq!(kinds(&r.body), expected, "{}", r.raw);
    let r = w.send_as("GET", "/events", None, None).await;
    assert_eq!(r.body.as_array().map(Vec::len), Some(expected.len()), "{}", r.raw);

    // Events of a private repository are its readers' only.
    let r = w.send("PATCH", "/repos/octo/hello", Some(json!({"private": true}))).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    let r = w.send("POST", "/repos/octo/hello/issues", Some(json!({"title": "Secret"}))).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);

    let r = w.send_as("GET", "/users/octo/events/public", None, None).await;
    assert_eq!(kinds(&r.body), expected, "the private event is not public: {}", r.raw);
    let r = w.send_as("GET", "/events", None, None).await;
    assert_eq!(r.body.as_array().map(Vec::len), Some(expected.len()), "{}", r.raw);
    let r = w.send_as("GET", "/repos/octo/hello/events", None, None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND, "{}", r.raw);
    let r = w.send("GET", "/repos/octo/hello/events", None).await;
    assert_eq!(kinds(&r.body)[0], "IssuesEvent:opened", "{}", r.raw);
    assert_eq!(r.body[0]["public"], false, "{}", r.raw);
    assert_eq!(r.body[0]["payload"]["issue"]["title"], "Secret", "{}", r.raw);
    // A token caller reads the public timeline of /users/{u}/events (its
    // scopes are not visible from the principal; see mount::collab::activity).
    let r = w.send("GET", "/users/octo/events", None).await;
    assert_eq!(kinds(&r.body), expected, "{}", r.raw);
    // hubot cannot read the private repository any more.
    let r = w.send_as("GET", "/users/hubot/received_events", Some(&hubot), None).await;
    assert_eq!(kinds(&r.body), expected, "{}", r.raw);
}
