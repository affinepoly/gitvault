//! Issue and pull request timelines through the assembled application:
//! the issue events each write records, cross references, closing
//! keywords on merge, and a pull request's commits, reviews and review
//! threads (the live report: timelines held comments only, and "Closes #2"
//! did not close issue #2).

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

fn kinds(v: &Value) -> Vec<String> {
    v.as_array().unwrap().iter().map(|e| e["event"].as_str().unwrap_or("?").to_owned()).collect()
}

async fn ok(w: &World, method: &str, path: &str, body: Option<Value>) -> Value {
    let r = w.send(method, path, body).await;
    assert!(r.status.is_success(), "{method} {path}: {} {}", r.status, r.raw);
    r.body
}

#[tokio::test]
async fn issue_writes_record_timeline_events() {
    let w = world();
    ok(&w, "POST", "/repos/octo/hello/issues", Some(json!({"title": "Bug"}))).await;
    ok(&w, "POST", "/repos/octo/hello/labels", Some(json!({"name": "bug", "color": "ff0000"}))).await;
    ok(&w, "POST", "/repos/octo/hello/milestones", Some(json!({"title": "v1"}))).await;
    ok(&w, "POST", "/repos/octo/hello/issues/1/labels", Some(json!({"labels": ["bug"]}))).await;
    ok(&w, "POST", "/repos/octo/hello/issues/1/comments", Some(json!({"body": "Me too"}))).await;
    ok(&w, "DELETE", "/repos/octo/hello/issues/1/labels/bug", None).await;
    ok(&w, "POST", "/repos/octo/hello/issues/1/assignees", Some(json!({"assignees": ["octo"]}))).await;
    ok(&w, "DELETE", "/repos/octo/hello/issues/1/assignees", Some(json!({"assignees": ["octo"]}))).await;
    ok(&w, "PATCH", "/repos/octo/hello/issues/1", Some(json!({"milestone": 1}))).await;
    ok(&w, "PATCH", "/repos/octo/hello/issues/1", Some(json!({"state": "closed", "state_reason": "not_planned"}))).await;
    ok(&w, "PATCH", "/repos/octo/hello/issues/1", Some(json!({"state": "open"}))).await;
    ok(&w, "PATCH", "/repos/octo/hello/issues/1", Some(json!({"title": "Bad bug"}))).await;
    ok(&w, "PUT", "/repos/octo/hello/issues/1/lock", Some(json!({"lock_reason": "resolved"}))).await;

    let tl = ok(&w, "GET", "/repos/octo/hello/issues/1/timeline", None).await;
    assert_eq!(
        kinds(&tl),
        [
            "labeled", "commented", "unlabeled", "assigned", "unassigned", "milestoned", "closed", "reopened",
            "renamed", "locked"
        ],
        "{tl}"
    );
    let ev = |name: &str| tl.as_array().unwrap().iter().find(|e| e["event"] == name).unwrap().clone();
    assert_eq!(ev("labeled")["label"], json!({"name": "bug", "color": "ff0000"}));
    assert_eq!(ev("labeled")["actor"]["login"], "octo");
    // The timeline shows the assigner as the actor (issue_timeline.rb).
    assert_eq!(ev("assigned")["assignee"]["login"], "octo");
    assert_eq!(ev("milestoned")["milestone"], json!({"title": "v1"}));
    assert_eq!(ev("closed")["state_reason"], "not_planned");
    assert_eq!(ev("reopened")["state_reason"], "reopened");
    assert_eq!(ev("renamed")["rename"], json!({"from": "Bug", "to": "Bad bug"}));
    assert_eq!(ev("locked")["lock_reason"], "resolved");

    // issues/list-events: the events without comments.
    let events = ok(&w, "GET", "/repos/octo/hello/issues/1/events", None).await;
    assert_eq!(events.as_array().unwrap().len(), 9, "{events}");
    assert!(!kinds(&events).contains(&"commented".to_owned()));
    let repo_events = ok(&w, "GET", "/repos/octo/hello/issues/events", None).await;
    assert_eq!(repo_events.as_array().unwrap().len(), 9, "{repo_events}");
    assert_eq!(repo_events[0]["issue"]["number"], 1, "{repo_events}");
}

#[tokio::test]
async fn closing_keywords_close_issues_on_merge_and_link_the_pull_request() {
    let (w, hubot) = collab_world();
    ok(&w, "POST", "/repos/octo/hello/issues", Some(json!({"title": "Bug"}))).await;
    ok(&w, "POST", "/repos/octo/hello/issues", Some(json!({"title": "Mentioned only"}))).await;
    let r = w
        .send_as(
            "POST",
            "/repos/octo/hello/pulls",
            Some(&hubot),
            Some(json!({"title": "Fix", "head": "feature", "base": "main", "body": "Closes #1, see #2"})),
        )
        .await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
    let pr = r.body["number"].as_u64().unwrap();
    assert_eq!(pr, 3);

    // Before the merge the issue shows the reference already.
    let tl = ok(&w, "GET", "/repos/octo/hello/issues/1/timeline", None).await;
    assert_eq!(kinds(&tl), ["cross-referenced"], "{tl}");
    assert_eq!(tl[0]["source"]["type"], "issue");
    assert_eq!(tl[0]["source"]["issue"]["number"], 3);
    assert_eq!(tl[0]["source"]["issue"]["repository"]["full_name"], "octo/hello");
    assert_eq!(tl[0]["actor"]["login"], "hubot");

    ok(&w, "PUT", "/repos/octo/hello/pulls/3/merge", Some(json!({}))).await;
    let issue = ok(&w, "GET", "/repos/octo/hello/issues/1", None).await;
    assert_eq!(issue["state"], "closed", "{issue}");
    let issue2 = ok(&w, "GET", "/repos/octo/hello/issues/2", None).await;
    assert_eq!(issue2["state"], "open", "a mention without a keyword does not close");
    let tl = ok(&w, "GET", "/repos/octo/hello/issues/1/timeline", None).await;
    assert_eq!(kinds(&tl), ["cross-referenced", "closed"], "{tl}");
    assert_eq!(tl[1]["actor"]["login"], "octo");

    // The pull request: its commit, then merged and closed.
    let tl = ok(&w, "GET", "/repos/octo/hello/issues/3/timeline", None).await;
    assert_eq!(kinds(&tl), ["committed", "merged", "closed"], "{tl}");
    assert_eq!(tl[0]["sha"], w.feature_sha);
    assert_eq!(tl[0]["message"], "feature");
    assert!(tl[1]["commit_id"].is_string(), "{tl}");
}

#[tokio::test]
async fn closing_keywords_in_commit_messages_and_other_branches() {
    let (w, hubot) = collab_world();
    ok(&w, "POST", "/repos/octo/hello/issues", Some(json!({"title": "Bug"}))).await;
    // A commit "Fixes #1" on a branch.
    let dir = gitvault_git::FlatLocator::new(w.tmp.path()).path_for(RepoId::new(REPO).unwrap());
    let tree = git(&dir, &["rev-parse", &format!("{}^{{tree}}", w.feature_sha)], None);
    let c = git(&dir, &["commit-tree", &tree, "-p", &w.main_sha, "-m", "Tidy up\n\nFixes #1"], None);
    git(&dir, &["update-ref", "refs/heads/fix", &c], None);
    git(&dir, &["update-ref", "refs/heads/dev", &w.main_sha], None);

    // Into a branch other than the default one: nothing closes.
    let r = w
        .send_as("POST", "/repos/octo/hello/pulls", Some(&hubot), Some(json!({"title": "To dev", "head": "fix", "base": "dev"})))
        .await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
    ok(&w, "PUT", "/repos/octo/hello/pulls/2/merge", Some(json!({}))).await;
    assert_eq!(ok(&w, "GET", "/repos/octo/hello/issues/1", None).await["state"], "open");

    let r = w
        .send_as("POST", "/repos/octo/hello/pulls", Some(&hubot), Some(json!({"title": "To main", "head": "fix", "base": "main"})))
        .await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
    ok(&w, "PUT", "/repos/octo/hello/pulls/3/merge", Some(json!({}))).await;
    assert_eq!(ok(&w, "GET", "/repos/octo/hello/issues/1", None).await["state"], "closed");
}

#[tokio::test]
async fn pull_request_timeline_shows_reviews_threads_and_review_requests() {
    let (w, hubot) = collab_world();
    let r = w
        .send_as("POST", "/repos/octo/hello/pulls", Some(&hubot), Some(json!({"title": "F", "head": "feature", "base": "main"})))
        .await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
    ok(&w, "POST", "/repos/octo/hello/pulls/1/requested_reviewers", Some(json!({"reviewers": ["octo"]}))).await;
    let r = w
        .send(
            "POST",
            "/repos/octo/hello/pulls/1/comments",
            Some(json!({"body": "inline note", "commit_id": w.feature_sha, "path": "feature.txt", "line": 1, "side": "RIGHT"})),
        )
        .await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
    let r = w.send("POST", "/repos/octo/hello/pulls/1/reviews", Some(json!({"event": "COMMENT", "body": "Looks fine"}))).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);

    let tl = ok(&w, "GET", "/repos/octo/hello/issues/1/timeline", None).await;
    let k = kinds(&tl);
    for want in ["committed", "review_requested", "line-commented", "reviewed"] {
        assert!(k.contains(&want.to_owned()), "{want} missing: {tl}");
    }
    let find = |name: &str| tl.as_array().unwrap().iter().find(|e| e["event"] == name).unwrap().clone();
    assert_eq!(find("review_requested")["requested_reviewer"]["login"], "octo");
    assert_eq!(find("review_requested")["review_requester"]["login"], "octo");
    assert_eq!(find("line-commented")["comments"][0]["body"], "inline note");
    // The single inline comment made a review of its own (body ""), then
    // the submitted one.
    let reviews: Vec<&Value> = tl.as_array().unwrap().iter().filter(|e| e["event"] == "reviewed").collect();
    assert_eq!(reviews.len(), 2, "{tl}");
    // Both are dated (submitted_at); within one second they tie and sort by id.
    assert!(reviews.iter().all(|r| r["submitted_at"].is_string()), "{tl}");
    let submitted = reviews.iter().find(|r| r["body"] == "Looks fine").expect("the submitted review");
    assert_eq!(submitted["state"], "commented");
    assert_eq!(submitted["user"]["login"], "octo");
    assert!(reviews.iter().any(|r| r["body"] == ""), "{tl}");
    // `exclude` drops item types.
    let tl = ok(&w, "GET", "/repos/octo/hello/issues/1/timeline?exclude=committed,reviewed", None).await;
    let k = kinds(&tl);
    assert!(!k.contains(&"committed".to_owned()) && !k.contains(&"reviewed".to_owned()), "{tl}");
}
