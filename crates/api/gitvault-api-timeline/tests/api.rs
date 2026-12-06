//! Endpoint tests over the in-memory backend.

use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt;

use gitvault_api::{ApiConfig, Deps};
use gitvault_api_timeline::memory::MemTimeline;
use gitvault_api_timeline::{routes, RepoSettings, TimelineBackend, UserKind, UserView};
use gitvault_authz::RepoRole;
use gitvault_core::auth::{Action, CredentialAuthorizer, CredentialGrant, CredentialKind, Principal, RepoFacts};
use gitvault_core::ids::RepoId;
use gitvault_core::memory::{MemDb, MemDirectory, MemGrants, MemHooks, MemProtections, MemReconcile, MemRefs, MemRepoFacts, MemTokens};
use gitvault_core::ports::RepoInfo;
use gitvault_issues::issue::{IssueKind, NewIssue};
use gitvault_issues::ids::{PullRequestId, UserId as IUserId};
use gitvault_issues::IssueStore;
use gitvault_timeline::event::{EventPayload, EventType, NewEvent};
use gitvault_timeline::ids::{IssueId, Timestamp, UserId};
use gitvault_timeline::ports::EventStore;

type Authz = CredentialAuthorizer<MemGrants, MemRepoFacts>;
type Api = Deps<MemRefs, MemDb, MemReconcile, Authz, MemTokens, MemDirectory, MemProtections, MemHooks>;
type B = MemTimeline<Api>;

const PRIV: u64 = 42;
const PUB: u64 = 43;
const OWNER: u64 = 1;
const READER: u64 = 2;
const WRITER: u64 = 3;
const STRANGER: u64 = 4;

#[derive(Debug)]
struct PatGrant;
impl CredentialGrant for PatGrant {
    fn kind(&self) -> CredentialKind {
        CredentialKind::FineGrainedToken
    }
    fn permits(&self, _: Action, _: &RepoFacts) -> bool {
        true
    }
}

fn rid(n: u64) -> RepoId {
    RepoId::new(n).unwrap()
}

struct W {
    b: Arc<B>,
    app: axum::Router,
    issue: IssueId,
    pr: IssueId,
}

async fn world() -> W {
    let directory = MemDirectory::default();
    for (id, name) in [(PRIV, "hello"), (PUB, "open")] {
        directory.insert(RepoInfo {
            id: rid(id),
            owner_login: "octo".into(),
            name: name.into(),
            default_branch: "main".into(),
            archived: false,
            locked: false,
            merge_queue_enabled: false,
        });
    }
    let grants = MemGrants::default();
    grants.grant(OWNER, Action::AdminRepo, rid(PRIV));
    grants.grant(READER, Action::ReadRefs, rid(PRIV));
    grants.grant(WRITER, Action::WriteRef, rid(PRIV));
    grants.make_public(rid(PUB));
    let facts = MemRepoFacts::default();
    for (id, public) in [(PRIV, false), (PUB, true)] {
        facts.insert(RepoFacts { id: rid(id), public, owner_id: OWNER, owner_is_org: false });
    }
    let tokens = MemTokens::default();
    for (t, u) in [("owner", OWNER), ("reader", READER), ("writer", WRITER), ("stranger", STRANGER)] {
        tokens.insert(t, u);
    }
    tokens.insert_principal("pat", Principal::with_grant(READER, Arc::new(PatGrant)));
    let api = Deps {
        refs: MemRefs::default(),
        tx: MemDb::default(),
        reconcile: MemReconcile::default(),
        authz: CredentialAuthorizer::new(grants, facts),
        authn: tokens,
        directory,
        protections: MemProtections::default(),
        hooks: MemHooks::default(),
        rulesets: gitvault_core::memory::MemRulesets::default(),
        config: ApiConfig { api_base: "https://api.gitvault.test".into(), docs_base: "https://docs.gitvault.test".into() },
    };
    let b = Arc::new(MemTimeline::new(api));
    for (id, login) in [(OWNER, "octo"), (READER, "rita"), (WRITER, "will"), (STRANGER, "sam")] {
        b.add_user(UserView { id, login: login.into(), kind: UserKind::User });
    }
    b.set_role(READER, rid(PRIV), RepoRole::Read);
    b.set_role(WRITER, rid(PRIV), RepoRole::Write);
    b.set_role(OWNER, rid(PRIV), RepoRole::Admin);
    b.set_settings(rid(PRIV), RepoSettings { owner_id: OWNER, ..RepoSettings::default() });
    b.set_settings(rid(PUB), RepoSettings { public: true, owner_id: OWNER, ..RepoSettings::default() });
    let issue = b.issues.create_issue(NewIssue::new(rid(PRIV), IUserId(READER), "bug"), 10).await.unwrap();
    let mut pr = NewIssue::new(rid(PRIV), IUserId(WRITER), "fix");
    pr.kind = IssueKind::PullRequest(PullRequestId(7));
    let pr = b.issues.create_issue(pr, 10).await.unwrap();
    b.issues.create_issue(NewIssue::new(rid(PUB), IUserId(OWNER), "public bug"), 10).await.unwrap();
    let app = routes::<B>().with_state(b.clone());
    W { b, app, issue: issue.id, pr: pr.id }
}

struct Res {
    status: StatusCode,
    link: Option<String>,
    body: Value,
    raw: String,
}

async fn call(w: &W, method: &str, uri: &str, token: Option<&str>, body: Option<Value>) -> Res {
    let mut req = Request::builder().method(method).uri(uri);
    if let Some(t) = token {
        req = req.header("authorization", format!("token {t}"));
    }
    let body = body.map_or(Body::empty(), |v| Body::from(v.to_string()));
    let res = w.app.clone().oneshot(req.body(body).unwrap()).await.unwrap();
    let status = res.status();
    let link = res.headers().get("link").map(|v| v.to_str().unwrap().to_owned());
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let raw = String::from_utf8(bytes.to_vec()).unwrap();
    let body = if bytes.is_empty() { Value::Null } else { serde_json::from_slice(&bytes).unwrap() };
    Res { status, link, body, raw }
}

fn err(status: u16, msg: &str) -> Value {
    json!({"message": msg, "documentation_url": "https://docs.gitvault.test/rest", "status": status.to_string()})
}

async fn comment(w: &W, number: u64, token: &str, body: &str) -> Value {
    let r = call(w, "POST", &format!("/repositories/42/issues/{number}/comments"), Some(token), Some(json!({"body": body}))).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
    w.b.advance(10);
    r.body
}

#[tokio::test]
async fn create_and_get_comment() {
    let w = world().await;
    let c = comment(&w, 1, "reader", "Hello").await;
    let id = c["id"].as_u64().unwrap();
    assert_eq!(c["url"], format!("https://api.gitvault.test/repos/octo/hello/issues/comments/{id}"));
    assert_eq!(c["html_url"], format!("https://gitvault.test/octo/hello/issues/1#issuecomment-{id}"));
    assert_eq!(c["issue_url"], "https://api.gitvault.test/repos/octo/hello/issues/1");
    assert!(c["node_id"].as_str().unwrap().starts_with("IC_"));
    assert_eq!(c["user"]["login"], "rita");
    assert_eq!(c["created_at"], "2023-11-14T22:13:20Z");
    assert_eq!(c["author_association"], "COLLABORATOR");
    assert_eq!(c["body"], "Hello");
    assert_eq!(c["pin"], Value::Null);
    assert_eq!(c["minimized"], Value::Null);
    assert_eq!(c["performed_via_gitvault_app"], Value::Null);
    assert_eq!(c["reactions"]["total_count"], 0);

    // graphql_issue_comment_hash key order (issues_dependency.rb:120-139).
    let r = call(&w, "GET", &format!("/repositories/42/issues/comments/{id}"), Some("reader"), None).await;
    assert_eq!(r.status, StatusCode::OK);
    let order = ["\"issue_url\"", "\"user\"", "\"created_at\"", "\"updated_at\"", "\"author_association\"",
        "\"body\"", "\"reactions\"", "\"performed_via_gitvault_app\"", "\"minimized\"", "\"pin\""];
    assert!(r.raw.starts_with("{\"url\":"));
    let pos: Vec<usize> = order.iter().map(|k| r.raw.find(k).unwrap()).collect();
    assert!(pos.windows(2).all(|p| p[0] < p[1]), "{}", r.raw);
    let reactions = r.body["reactions"].to_string();
    assert!(r.raw.contains("\"reactions\":{\"url\":"));
    assert!(reactions.contains("\"+1\":0"));
    assert!(r.raw.contains("\"total_count\":0,\"+1\":0,\"-1\":0,\"laugh\":0,\"hooray\":0,\"confused\":0,\"heart\":0,\"rocket\":0,\"eyes\":0}"));

    // Not in this repository.
    let r = call(&w, "GET", &format!("/repositories/43/issues/comments/{id}"), Some("reader"), None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn create_comment_errors() {
    let w = world().await;
    let uri = "/repositories/42/issues/1/comments";
    let r = call(&w, "POST", uri, Some("reader"), Some(json!({}))).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(r.body["message"], "Invalid request.\n\n\"body\" wasn't supplied.");
    let r = call(&w, "POST", uri, Some("reader"), Some(json!({"body": "  "}))).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        r.body,
        json!({"message": "Validation Failed",
               "errors": [{"resource": "IssueComment", "code": "custom", "field": "body", "message": "body cannot be blank"}],
               "documentation_url": "https://docs.gitvault.test/rest", "status": "422"})
    );
    // Private repository: anonymous and strangers see 404.
    let r = call(&w, "POST", uri, None, Some(json!({"body": "x"}))).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    let r = call(&w, "POST", uri, Some("stranger"), Some(json!({"body": "x"}))).await;
    assert_eq!(r.body, err(404, "Not Found"));
    // Unknown issue.
    let r = call(&w, "POST", "/repositories/42/issues/99/comments", Some("reader"), Some(json!({"body": "x"}))).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    // Public repository: anonymous is challenged.
    let r = call(&w, "POST", "/repositories/43/issues/1/comments", None, Some(json!({"body": "x"}))).await;
    assert_eq!(r.body, err(401, "Requires authentication"));
    // A fine-grained token: forbidden (credential narrows).
    let r = call(&w, "POST", uri, Some("pat"), Some(json!({"body": "x"}))).await;
    assert_eq!(r.body, err(403, "Resource not accessible by personal access token"));
    // Bad credentials.
    let r = call(&w, "POST", uri, Some("nope"), Some(json!({"body": "x"}))).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn issues_disabled() {
    let w = world().await;
    w.b.set_settings(rid(PRIV), RepoSettings { has_issues: false, owner_id: OWNER, ..RepoSettings::default() });
    let r = call(&w, "GET", "/repositories/42/issues/1/comments", Some("reader"), None).await;
    assert_eq!(r.status, StatusCode::GONE);
    assert_eq!(r.body["message"], "Issues are disabled for this repo");
    // Pull requests still work.
    let r = call(&w, "GET", "/repositories/42/issues/2/comments", Some("reader"), None).await;
    assert_eq!(r.status, StatusCode::OK);
}

#[tokio::test]
async fn list_comments_pagination_sort_since() {
    let w = world().await;
    for i in 0..5 {
        comment(&w, 1, "reader", &format!("c{i}")).await;
    }
    comment(&w, 2, "writer", "on pr").await;

    let r = call(&w, "GET", "/repositories/42/issues/1/comments?per_page=2&page=2", Some("reader"), None).await;
    assert_eq!(r.status, StatusCode::OK);
    let bodies: Vec<&str> = r.body.as_array().unwrap().iter().map(|c| c["body"].as_str().unwrap()).collect();
    assert_eq!(bodies, ["c2", "c3"]);
    assert_eq!(r.body[0]["pin"], Value::Null);
    let base = "https://api.gitvault.test/repositories/42/issues/1/comments";
    assert_eq!(
        r.link.unwrap(),
        format!(
            "<{base}?per_page=2&page=1>; rel=\"prev\", <{base}?per_page=2&page=3>; rel=\"next\", \
             <{base}?per_page=2&page=3>; rel=\"last\", <{base}?per_page=2&page=1>; rel=\"first\""
        )
    );

    let r = call(&w, "GET", "/repositories/42/issues/1/comments?direction=desc", Some("reader"), None).await;
    assert_eq!(r.body[0]["body"], "c4");
    assert!(r.link.is_none());

    // since: updated_at >= 2023-11-14T22:13:40Z keeps c2.. (created every 10s).
    let r = call(&w, "GET", "/repositories/42/issues/1/comments?since=2023-11-14T22:13:40Z", Some("reader"), None).await;
    assert_eq!(r.body.as_array().unwrap().len(), 3);
    let r = call(&w, "GET", "/repositories/42/issues/1/comments?since=yesterday", Some("reader"), None).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(r.body["message"], "The since parameter needs to be in ISO 8601 format: YYYY-MM-DDTHH:MM:SSZ");

    // Repository-wide list: issues and PRs; PR comments have no `pin`.
    let r = call(&w, "GET", "/repositories/42/issues/comments", Some("reader"), None).await;
    assert_eq!(r.body.as_array().unwrap().len(), 6);
    assert!(r.body[5].get("pin").is_none());
    let r = call(&w, "GET", "/repositories/42/issues/comments?page=301&per_page=100", Some("reader"), None).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    let r = call(&w, "GET", "/repositories/42/issues/comments", Some("stranger"), None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    // Issues disabled: only PR comments.
    w.b.set_settings(rid(PRIV), RepoSettings { has_issues: false, owner_id: OWNER, ..RepoSettings::default() });
    let r = call(&w, "GET", "/repositories/42/issues/comments", Some("reader"), None).await;
    assert_eq!(r.body.as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn spammy_comments_are_hidden() {
    let w = world().await;
    let c = comment(&w, 1, "reader", "spam").await;
    w.b.mark_spammy(READER);
    let r = call(&w, "GET", "/repositories/42/issues/1/comments", Some("writer"), None).await;
    assert_eq!(r.body, json!([]));
    let r = call(&w, "GET", "/repositories/42/issues/1/comments", Some("reader"), None).await;
    assert_eq!(r.body.as_array().unwrap().len(), 1);
    let r = call(&w, "GET", &format!("/repositories/42/issues/comments/{}", c["id"]), Some("writer"), None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn update_and_delete_comment() {
    let w = world().await;
    let c = comment(&w, 1, "reader", "v1").await;
    let uri = format!("/repositories/42/issues/comments/{}", c["id"]);

    // Another reader-level user cannot edit: forbidden (repo readable).
    w.b.add_user(UserView { id: 9, login: "ann".into(), kind: UserKind::User });
    let r = call(&w, "PATCH", &uri, Some("stranger"), Some(json!({"body": "x"}))).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);

    let r = call(&w, "PATCH", &uri, Some("reader"), Some(json!({"body": "v2"}))).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.body["body"], "v2");
    // issue_comment_hash order: body before author_association, then pin.
    assert!(r.raw.find("\"body\"").unwrap() < r.raw.find("\"author_association\"").unwrap());
    assert!(r.raw.find("\"pin\"").unwrap() < r.raw.find("\"reactions\"").unwrap());

    let r = call(&w, "POST", &uri, Some("writer"), Some(json!({"body": "v3"}))).await;
    assert_eq!(r.status, StatusCode::OK);
    let r = call(&w, "PATCH", &uri, Some("reader"), Some(json!({"body": ""}))).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    let r = call(&w, "PATCH", &uri, Some("reader"), Some(json!({"body": 5}))).await;
    assert_eq!(r.body["message"], "Invalid request.\n\nFor 'properties/body', 5 is not a string.");

    // A writer's comment cannot be deleted by a reader: 403.
    let wc = comment(&w, 1, "writer", "mine").await;
    let r = call(&w, "DELETE", &format!("/repositories/42/issues/comments/{}", wc["id"]), Some("reader"), None).await;
    assert_eq!(r.body, err(403, "Must have admin rights to Repository."));

    let r = call(&w, "DELETE", &uri, Some("writer"), None).await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
    assert_eq!(r.raw, "");
    let r = call(&w, "GET", &uri, Some("reader"), None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn reactions_on_issues_and_comments() {
    let w = world().await;
    let uri = "/repositories/42/issues/1/reactions";
    let r = call(&w, "POST", uri, Some("reader"), Some(json!({"content": "heart"}))).await;
    assert_eq!(r.status, StatusCode::CREATED);
    assert_eq!(r.body["content"], "heart");
    assert_eq!(r.body["user"]["login"], "rita");
    assert!(r.body["node_id"].as_str().unwrap().starts_with("REA_"));
    let id = r.body["id"].as_u64().unwrap();
    let r = call(&w, "POST", uri, Some("reader"), Some(json!({"content": "heart"}))).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.body["id"], id);
    call(&w, "POST", uri, Some("writer"), Some(json!({"content": "+1"}))).await;
    call(&w, "POST", uri, Some("owner"), Some(json!({"content": "laugh"}))).await;

    let r = call(&w, "POST", uri, Some("reader"), Some(json!({"content": "smile"}))).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        r.body["message"],
        "Invalid request.\n\nFor 'properties/content', \"smile\" is not a member of [\"+1\", \"-1\", \"laugh\", \"confused\", \"heart\", \"hooray\", \"rocket\", \"eyes\"]."
    );
    let r = call(&w, "POST", uri, Some("reader"), Some(json!({}))).await;
    assert_eq!(r.body["message"], "Invalid request.\n\n\"content\" wasn't supplied.");
    let r = call(&w, "POST", uri, Some("stranger"), Some(json!({"content": "heart"}))).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    let r = call(&w, "POST", "/repositories/43/issues/1/reactions", None, Some(json!({"content": "heart"}))).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);

    // List with pagination and content filter.
    let r = call(&w, "GET", &format!("{uri}?per_page=2"), Some("reader"), None).await;
    assert_eq!(r.body.as_array().unwrap().len(), 2);
    assert!(r.link.unwrap().contains("rel=\"next\""));
    let r = call(&w, "GET", &format!("{uri}?content=LAUGH"), Some("reader"), None).await;
    assert_eq!(r.body.as_array().unwrap().len(), 1);
    assert_eq!(r.body[0]["content"], "laugh");
    let r = call(&w, "GET", &format!("{uri}?content=bogus"), Some("reader"), None).await;
    assert_eq!(r.body.as_array().unwrap().len(), 3);

    // Delete: only one's own (403 otherwise), anonymous is challenged.
    let r = call(&w, "DELETE", &format!("{uri}/{id}"), Some("writer"), None).await;
    assert_eq!(r.body, err(403, "Must have admin rights to Repository."));
    let r = call(&w, "DELETE", &format!("{uri}/{id}"), None, None).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    let r = call(&w, "DELETE", &format!("{uri}/999"), Some("reader"), None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    let r = call(&w, "DELETE", &format!("{uri}/{id}"), Some("reader"), None).await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);

    // Comment reactions show in the comment rollup.
    let c = comment(&w, 1, "reader", "hi").await;
    let curi = format!("/repositories/42/issues/comments/{}/reactions", c["id"]);
    let r = call(&w, "POST", &curi, Some("writer"), Some(json!({"content": "rocket"}))).await;
    assert_eq!(r.status, StatusCode::CREATED);
    let rid_ = r.body["id"].as_u64().unwrap();
    let r = call(&w, "GET", &format!("/repositories/42/issues/comments/{}", c["id"]), Some("reader"), None).await;
    assert_eq!(r.body["reactions"]["rocket"], 1);
    assert_eq!(r.body["reactions"]["total_count"], 1);
    let r = call(&w, "GET", &curi, Some("reader"), None).await;
    assert_eq!(r.body[0]["content"], "rocket");
    let r = call(&w, "DELETE", &format!("{curi}/{rid_}"), Some("writer"), None).await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn locked_issue_refuses_reactions_from_readers() {
    let w = world().await;
    let mut issue = w.b.issues.issue_by_id(gitvault_issues::ids::IssueId(w.issue.0)).await.unwrap().unwrap();
    issue.locked = true;
    w.b.issues.save_issue(&issue).await.unwrap();
    let r = call(&w, "POST", "/repositories/42/issues/1/reactions", Some("reader"), Some(json!({"content": "eyes"}))).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(r.body["errors"], json!([]));
    let r = call(&w, "POST", "/repositories/42/issues/1/reactions", Some("writer"), Some(json!({"content": "eyes"}))).await;
    assert_eq!(r.status, StatusCode::CREATED);
}

async fn event(w: &W, issue: IssueId, ty: EventType, actor: u64, payload: EventPayload) -> u64 {
    let at = w.b.now();
    w.b.advance(10);
    let e = NewEvent {
        issue_id: issue,
        repo_id: rid(PRIV),
        actor_id: Some(UserId(actor)),
        event: ty,
        commit_id: None,
        commit_repo_id: None,
        at: Timestamp(at.0),
        payload,
    };
    w.b.events.append(&e).await.unwrap().id.0
}

#[tokio::test]
async fn issue_events() {
    let w = world().await;
    let label = EventPayload::Label { label_id: None, name: "bug".into(), color: "d73a4a".into(), text_color: None };
    let e1 = event(&w, w.issue, EventType::Labeled, WRITER, label).await;
    let assign = EventPayload::Assignment { assignee: UserId(READER), assigner: Some(UserId(WRITER)) };
    event(&w, w.issue, EventType::Assigned, READER, assign).await;
    event(&w, w.issue, EventType::ReadyForReview, WRITER, EventPayload::None).await;
    event(&w, w.pr, EventType::ReadyForReview, WRITER, EventPayload::None).await;

    let r = call(&w, "GET", "/repositories/42/issues/1/events", Some("reader"), None).await;
    assert_eq!(r.status, StatusCode::OK);
    let list = r.body.as_array().unwrap();
    // The PR-only event on an issue is left out.
    assert_eq!(list.len(), 2);
    assert_eq!(list[0]["event"], "labeled");
    assert_eq!(list[0]["label"], json!({"name": "bug", "color": "d73a4a"}));
    assert!(list[0]["node_id"].as_str().unwrap().starts_with("LE_"));
    assert_eq!(list[0]["url"], format!("https://api.gitvault.test/repos/octo/hello/issues/events/{e1}"));
    assert_eq!(list[0]["commit_id"], Value::Null);
    assert!(list[0].get("issue").is_none());
    assert!(r.raw.find("\"label\"").unwrap() < r.raw.find("\"performed_via_gitvault_app\"").unwrap());
    // Assigned: actor is the assignee (legacy flip), plus assignee/assigner.
    assert_eq!(list[1]["actor"]["login"], "rita");
    assert_eq!(list[1]["assignee"]["login"], "rita");
    assert_eq!(list[1]["assigner"]["login"], "will");

    let r = call(&w, "GET", "/repositories/42/issues/events?per_page=2", Some("reader"), None).await;
    let list = r.body.as_array().unwrap();
    assert_eq!(list.len(), 2);
    assert!(r.link.unwrap().contains("page=2"));
    // Newest first.
    assert_eq!(list[0]["event"], "ready_for_review");
    assert!(list[0].as_object().unwrap().contains_key("issue"));

    let r = call(&w, "GET", &format!("/repositories/42/issues/events/{e1}"), Some("reader"), None).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.body["id"], e1);
    let r = call(&w, "GET", "/repositories/42/issues/events/999", Some("reader"), None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    let r = call(&w, "GET", &format!("/repositories/42/issues/events/{e1}"), Some("stranger"), None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    let r = call(&w, "GET", "/repositories/42/issues/events", None, None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn timeline() {
    let w = world().await;
    comment(&w, 1, "reader", "first").await;
    let assign = EventPayload::Assignment { assignee: UserId(READER), assigner: Some(UserId(WRITER)) };
    event(&w, w.issue, EventType::Assigned, READER, assign).await;
    comment(&w, 1, "writer", "second").await;

    let r = call(&w, "GET", "/repositories/42/issues/1/timeline", Some("reader"), None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    let list = r.body.as_array().unwrap();
    let kinds: Vec<&str> = list.iter().map(|i| i["event"].as_str().unwrap()).collect();
    assert_eq!(kinds, ["commented", "assigned", "commented"]);
    assert_eq!(list[0]["actor"]["login"], "rita");
    // Timeline (un)assigned: actor is the assigner, no assigner key.
    assert_eq!(list[1]["actor"]["login"], "will");
    assert!(list[1].get("assigner").is_none());

    let r = call(&w, "GET", "/repositories/42/issues/1/timeline?exclude=commented", Some("reader"), None).await;
    assert_eq!(r.body.as_array().unwrap().len(), 1);
    let r = call(&w, "GET", "/repositories/42/issues/1/timeline?exclude=Assigned,%20commented", Some("reader"), None).await;
    assert_eq!(r.body, json!([]));
    let r = call(&w, "GET", "/repositories/42/issues/1/timeline?exclude=bogus", Some("reader"), None).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    assert_eq!(r.body["message"], "Unsupported exclude event 'bogus' passed");

    let r = call(&w, "GET", "/repositories/42/issues/1/timeline?per_page=1&page=2", Some("reader"), None).await;
    assert_eq!(r.body[0]["event"], "assigned");
    assert!(r.link.unwrap().contains("rel=\"last\""));
    let r = call(&w, "GET", "/repositories/42/issues/1/timeline", Some("stranger"), None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
}

#[test]
fn mem_backend_implements_the_trait() {
    fn takes<T: TimelineBackend>() {}
    takes::<B>();
}

#[tokio::test]
async fn comments_keep_the_issue_counter() {
    let w = world().await;
    async fn count(w: &W) -> u64 {
        w.b.issues.issue_by_id(w.issue).await.unwrap().unwrap().comments
    }
    assert_eq!(count(&w).await, 0);
    let a = comment(&w, 1, "reader", "one").await;
    comment(&w, 1, "writer", "two").await;
    assert_eq!(count(&w).await, 2);
    // Edits do not change it; deletes do.
    call(&w, "PATCH", &format!("/repositories/42/issues/comments/{}", a["id"]), Some("reader"), Some(json!({"body": "1"}))).await;
    assert_eq!(count(&w).await, 2);
    let r = call(&w, "DELETE", &format!("/repositories/42/issues/comments/{}", a["id"]), Some("writer"), None).await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
    assert_eq!(count(&w).await, 1);
    // Spammy authors' comments are not counted (`comments.not_spammy`).
    w.b.mark_spammy(READER);
    comment(&w, 1, "reader", "spam").await;
    assert_eq!(count(&w).await, 1);
}
