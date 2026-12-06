use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::Value;
use tower::ServiceExt;

use gitvault_core::auth::Principal;
use gitvault_core::ids::RepoId;
use gitvault_discussions::ids::{IssueNumber, UserId};
use gitvault_discussions::{
    initial_categories, Category, CategoryId, Comment, CommentEvent, CommentEventAction, CommentId, Discussion,
    DiscussionEvent, DiscussionEventAction, DiscussionId, DiscussionState, DiscussionStore, EditChanges,
    MAX_CATEGORIES_PER_REPO,
};

use crate::webhook::{comment_payload, discussion_payload, Extras};
use crate::*;

fn rid(n: u64) -> RepoId {
    RepoId::new(n).unwrap()
}

fn discussion(repo: RepoId, number: u64, cat: CategoryId) -> Discussion {
    Discussion {
        id: DiscussionId(0),
        repo,
        number: IssueNumber(number),
        category: cat,
        author: Some(UserId(1)),
        title: format!("D{number}"),
        body: "body".into(),
        state: DiscussionState::Open,
        state_reason: None,
        closed_by: None,
        locked_at: None,
        allow_reactions: false,
        chosen_comment: None,
        chosen_by: None,
        chosen_at: None,
        issue: None,
        comment_count: 0,
        upvote_count: 0,
        created_at: 1_700_000_000 + number as i64,
        updated_at: 1_700_000_000 + number as i64,
    }
}

async fn comment(b: &MemBackend, d: &Discussion, parent: Option<CommentId>) -> Comment {
    b.store
        .insert_comment(Comment {
            id: CommentId(0),
            repo: d.repo,
            discussion: d.id,
            author: Some(UserId(2)),
            parent,
            body: "hi".into(),
            hidden: false,
            wiped: false,
            reply_count: 0,
            upvote_count: 0,
            created_at: 1_700_000_100,
            updated_at: 1_700_000_100,
        })
        .await
        .unwrap()
}

/// Public repo 1 with discussions 1..=3 (Q&A), private repo 2 with one,
/// repo 3 with discussions disabled. Token "reader" reads repo 2.
async fn setup() -> (Arc<MemBackend>, Vec<Category>) {
    let b = MemBackend::default();
    for (id, public, on) in [(1, true, true), (2, false, true), (3, true, false)] {
        b.repos.lock().unwrap().insert(
            rid(id),
            DiscussionRepo { id: rid(id), full_name: format!("octo/r{id}"), public, discussions_enabled: on },
        );
    }
    b.users.lock().unwrap().insert(UserId(1), UserView { id: 1, login: "alice".into(), bot: false });
    b.users.lock().unwrap().insert(UserId(2), UserView { id: 2, login: "bob".into(), bot: false });
    b.authn.0.lock().unwrap().insert("reader".into(), Principal::actor(7));
    b.authn.0.lock().unwrap().insert("outsider".into(), Principal::actor(8));
    b.authz.0.lock().unwrap().insert((7, rid(2)));
    let mut cats = Vec::new();
    for repo in [rid(1), rid(2)] {
        for spec in initial_categories() {
            cats.push(b.store.create_category(repo, spec, MAX_CATEGORIES_PER_REPO, 1_600_000_000).await.unwrap());
        }
    }
    let qa = cats[2].clone();
    for n in 1..=3 {
        b.store.insert_discussion(discussion(rid(1), n, qa.id)).await.unwrap();
    }
    b.store.insert_discussion(discussion(rid(2), 1, cats[7].id)).await.unwrap();
    (Arc::new(b), cats)
}

async fn get(b: &Arc<MemBackend>, path: &str, token: Option<&str>) -> (StatusCode, Option<String>, Value) {
    let mut req = Request::get(path);
    if let Some(t) = token {
        req = req.header("authorization", format!("token {t}"));
    }
    let res = routes::<MemBackend>().with_state(b.clone()).oneshot(req.body(Body::empty()).unwrap()).await.unwrap();
    let status = res.status();
    let link = res.headers().get("link").map(|v| v.to_str().unwrap().to_owned());
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (status, link, serde_json::from_slice(&bytes).unwrap())
}

#[tokio::test]
async fn get_discussion_shape_and_order() {
    let (b, _) = setup().await;
    let (s, _, v) = get(&b, "/repositories/1/discussions/2", None).await;
    assert_eq!(s, StatusCode::OK);
    let keys: Vec<&str> = v.as_object().unwrap().keys().map(String::as_str).collect();
    let mut sorted = vec![
        "repository_url", "category", "answer_html_url", "answer_chosen_at", "answer_chosen_by", "html_url", "id",
        "node_id", "number", "title", "user", "labels", "state", "state_reason", "locked", "comments", "created_at",
        "updated_at", "author_association", "active_lock_reason", "body", "reactions", "timeline_url",
    ];
    sorted.sort();
    assert_eq!(keys, sorted); // serde_json::Value sorts keys; order is checked on the raw text below
    assert_eq!(v["number"], 2);
    assert_eq!(v["state"], "open");
    assert_eq!(v["category"]["slug"], "q-a");
    assert_eq!(v["category"]["is_answerable"], true);
    assert_eq!(v["category"]["created_at"], "2020-09-13T12:26:40.000Z");
    assert_eq!(v["html_url"], "https://gitvault.test/octo/r1/discussions/2");
    assert_eq!(v["timeline_url"], "https://api.gitvault.test/repos/octo/r1/discussions/2/timeline");
    assert_eq!(v["user"]["login"], "alice");
    assert_eq!(v["reactions"]["total_count"], 0);
    assert_eq!(v["created_at"], "2023-11-14T22:13:22Z");

    let d = b.store.discussion(rid(1), IssueNumber(2)).await.unwrap().unwrap();
    let cat = b.store.category(d.category).await.unwrap().unwrap();
    let repo = b.repo(rid(1)).await.unwrap();
    let raw = serde_json::to_string(&serial::discussion_body(&*b, &repo, &d, &cat).await).unwrap();
    assert!(raw.starts_with("{\"repository_url\":\"https://api.gitvault.test/repos/octo/r1\",\"category\":{\"id\":"));
    assert!(raw.contains("\"reactions\":{\"url\":\"https://api.gitvault.test/repos/octo/r1/discussions/2/reactions\",\"total_count\":0,\"+1\":0,\"-1\":0,"));
    assert!(raw.ends_with("\"timeline_url\":\"https://api.gitvault.test/repos/octo/r1/discussions/2/timeline\"}"));
}

#[tokio::test]
async fn locked_and_answered() {
    let (b, _) = setup().await;
    let mut d = b.store.discussion(rid(1), IssueNumber(1)).await.unwrap().unwrap();
    let c = comment(&b, &d, None).await;
    d.locked_at = Some(1);
    d.chosen_comment = Some(c.id);
    d.chosen_by = Some(UserId(1));
    d.chosen_at = Some(1_700_000_200);
    b.store.save_discussion(&d).await.unwrap();
    let (_, _, v) = get(&b, "/repositories/1/discussions/1", None).await;
    assert_eq!(v["state"], "locked");
    assert_eq!(v["locked"], true);
    assert_eq!(v["active_lock_reason"], "resolved");
    assert_eq!(v["answer_html_url"], format!("https://gitvault.test/octo/r1/discussions/1#discussioncomment-{}", c.id.0));
    assert_eq!(v["answer_chosen_by"]["login"], "alice");
}

#[tokio::test]
async fn list_paginates_oldest_first() {
    let (b, _) = setup().await;
    let (s, link, v) = get(&b, "/repositories/1/discussions?per_page=2", None).await;
    assert_eq!(s, StatusCode::OK);
    let nums: Vec<u64> = v.as_array().unwrap().iter().map(|d| d["number"].as_u64().unwrap()).collect();
    assert_eq!(nums, [1, 2]);
    let link = link.unwrap();
    assert!(link.contains("<https://api.gitvault.test/repositories/1/discussions?per_page=2&page=2>; rel=\"next\""), "{link}");
    let (_, _, v) = get(&b, "/repositories/1/discussions?per_page=2&page=2", None).await;
    assert_eq!(v.as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn comments_include_replies() {
    let (b, _) = setup().await;
    let d = b.store.discussion(rid(1), IssueNumber(3)).await.unwrap().unwrap();
    let top = comment(&b, &d, None).await;
    let reply = comment(&b, &d, Some(top.id)).await;
    let (s, _, v) = get(&b, "/repositories/1/discussions/3/comments", None).await;
    assert_eq!(s, StatusCode::OK);
    let a = v.as_array().unwrap();
    assert_eq!(a.len(), 2);
    assert_eq!(a[0]["child_comment_count"], 1);
    assert_eq!(a[0]["parent_id"], Value::Null);
    assert_eq!(a[1]["parent_id"], top.id.0);
    assert_eq!(a[1]["id"], reply.id.0);
    assert_eq!(a[1]["repository_url"], "octo/r1");
    assert_eq!(a[1]["discussion_id"], d.id.0);
    assert_eq!(a[1]["user"]["login"], "bob");
    assert_eq!(
        a[1]["reactions"]["url"],
        format!("https://api.gitvault.test/repos/octo/r1/discussions/comments/{}/reactions", reply.id.0)
    );
    let (s, _, v) = get(&b, "/repositories/1/discussions/99/comments", None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    assert_eq!(v["message"], "Not Found");
}

#[tokio::test]
async fn errors() {
    let (b, _) = setup().await;
    // bad token
    let (s, _, v) = get(&b, "/repositories/1/discussions", Some("nope")).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    assert_eq!(v["message"], "Bad credentials");
    // private repo: anonymous and outsiders see 404, readers see it
    assert_eq!(get(&b, "/repositories/2/discussions/1", None).await.0, StatusCode::NOT_FOUND);
    assert_eq!(get(&b, "/repositories/2/discussions/1", Some("outsider")).await.0, StatusCode::NOT_FOUND);
    assert_eq!(get(&b, "/repositories/2/discussions/1", Some("reader")).await.0, StatusCode::OK);
    // unknown repo, discussion, bad number
    assert_eq!(get(&b, "/repositories/9/discussions", None).await.0, StatusCode::NOT_FOUND);
    assert_eq!(get(&b, "/repositories/1/discussions/42", None).await.0, StatusCode::NOT_FOUND);
    assert_eq!(get(&b, "/repositories/1/discussions/x", None).await.0, StatusCode::NOT_FOUND);
    // disabled
    let (s, _, v) = get(&b, "/repositories/3/discussions", None).await;
    assert_eq!(s, StatusCode::GONE);
    assert_eq!(v["message"], "Discussions are disabled for this repo");
    assert_eq!(v["status"], "410");
    assert_eq!(v["documentation_url"], "https://docs.gitvault.test/rest");
}

#[tokio::test]
async fn webhook_payloads() {
    let (b, cats) = setup().await;
    let repo = b.repo(rid(1)).await.unwrap();
    let d = b.store.discussion(rid(1), IssueNumber(1)).await.unwrap().unwrap();
    let cat = b.store.category(d.category).await.unwrap().unwrap();
    let mut e = DiscussionEvent::new(DiscussionEventAction::Edited, d.id, UserId(1));
    e.changes = Some(EditChanges { title: Some("old".into()), ..Default::default() });
    let p = discussion_payload(&*b, &repo, &e, &d, &cat, Extras::default()).await;
    let raw = serde_json::to_string(&p).unwrap();
    assert!(raw.starts_with("{\"action\":\"edited\",\"discussion\":{"));
    assert!(raw.ends_with(",\"changes\":{\"title\":{\"from\":\"old\"}}}"));

    let e = DiscussionEvent::new(DiscussionEventAction::CategoryChanged, d.id, UserId(1));
    let p = discussion_payload(&*b, &repo, &e, &d, &cat, Extras { old_category: Some(&cats[1]), ..Default::default() }).await;
    let v = serde_json::to_value(&p).unwrap();
    assert_eq!(v["action"], "category_changed");
    assert_eq!(v["changes"]["category"]["from"]["slug"], "general");

    let c = comment(&b, &d, None).await;
    let e = DiscussionEvent::new(DiscussionEventAction::Answered, d.id, UserId(1));
    let v = serde_json::to_value(discussion_payload(&*b, &repo, &e, &d, &cat, Extras { answer: Some(&c), ..Default::default() }).await).unwrap();
    assert_eq!(v["answer"]["id"], c.id.0);

    let ce = CommentEvent { action: CommentEventAction::Edited, comment: c.id, discussion: d.id, actor: UserId(2), old_body: Some("x".into()) };
    let raw = serde_json::to_string(&comment_payload(&*b, &repo, &ce, &c, &d, &cat).await).unwrap();
    assert!(raw.starts_with("{\"action\":\"edited\",\"comment\":{\"id\":"));
    assert!(raw.ends_with(",\"changes\":{\"body\":{\"from\":\"x\"}}}"));
}
