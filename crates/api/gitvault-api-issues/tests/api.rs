//! Issue, label, milestone, assignee and sub-issue endpoints end to end over
//! the in-memory stores. Expected bodies and messages come from the legacy
//! files cited in the handlers.

use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt;

use gitvault_api::{ApiConfig, Deps};
use gitvault_api_issues::{routes, WithIssues};
use gitvault_core::auth::{Action, CredentialAuthorizer, CredentialGrant, CredentialKind, Principal, RepoFacts};
use gitvault_core::ids::RepoId;
use gitvault_core::memory::{
    MemDb, MemDirectory, MemGrants, MemHooks, MemProtections, MemReconcile, MemRefs, MemRepoFacts, MemRulesets, MemTokens,
};
use gitvault_core::ports::RepoInfo;
use gitvault_issues::MemIssueStore;

type Authz = CredentialAuthorizer<MemGrants, MemRepoFacts>;
type TestDeps = WithIssues<
    Deps<MemRefs, MemDb, MemReconcile, Authz, MemTokens, MemDirectory, MemProtections, MemHooks, MemRulesets>,
    MemIssueStore,
>;

const API: &str = "https://api.gitvault.test";
const DOCS: &str = "https://docs.gitvault.test";
/// Public repository.
const PUB: u64 = 42;
/// Private repository.
const PRIV: u64 = 43;
/// Archived public repository.
const ARCH: u64 = 44;

/// A token that only permits reads.
#[derive(Debug)]
struct ReadOnly;
impl CredentialGrant for ReadOnly {
    fn kind(&self) -> CredentialKind {
        CredentialKind::FineGrainedToken
    }
    fn permits(&self, action: Action, _repo: &RepoFacts) -> bool {
        action == Action::ReadRefs
    }
}

fn rid(n: u64) -> RepoId {
    RepoId::new(n).unwrap()
}

/// Users: 1 alice (admin on 42, 43, 44), 2 bob (read on 42), 3 carol (write
/// on 42), 4 dave (nothing). Tokens are the logins; `alice-ro` is alice
/// through a read-only credential.
fn app() -> (axum::Router, Arc<TestDeps>) {
    let directory = MemDirectory::default();
    let facts = MemRepoFacts::default();
    for (id, name, archived) in [(PUB, "hello", false), (PRIV, "secret", false), (ARCH, "old", true)] {
        directory.insert(RepoInfo {
            id: rid(id),
            owner_login: "octo".into(),
            name: name.into(),
            default_branch: "main".into(),
            archived,
            locked: false,
            merge_queue_enabled: false,
        });
        facts.insert(RepoFacts { id: rid(id), public: id != PRIV, owner_id: 1, owner_is_org: false });
    }
    let grants = MemGrants::default();
    grants.make_public(rid(PUB));
    grants.make_public(rid(ARCH));
    for r in [PUB, PRIV, ARCH] {
        grants.grant(1, Action::AdminRepo, rid(r));
    }
    grants.grant(2, Action::ReadRefs, rid(PUB));
    grants.grant(3, Action::WriteRef, rid(PUB));
    let tokens = MemTokens::default();
    for (t, id) in [("alice", 1), ("bob", 2), ("carol", 3), ("dave", 4)] {
        tokens.insert(t, id);
    }
    tokens.insert_principal("alice-ro", Principal::with_grant(1, Arc::new(ReadOnly)));

    let deps = Arc::new(WithIssues::new(
        Deps {
            refs: MemRefs::default(),
            tx: MemDb::default(),
            reconcile: MemReconcile::default(),
            authz: CredentialAuthorizer::new(grants, facts),
            authn: tokens,
            directory,
            protections: MemProtections::default(),
            hooks: MemHooks::default(),
            rulesets: MemRulesets::default(),
            config: ApiConfig { api_base: API.into(), docs_base: DOCS.into() },
        },
        MemIssueStore::new(),
    ));
    for (id, login) in [(1, "alice"), (2, "bob"), (3, "carol"), (4, "dave")] {
        deps.users.insert(id, login);
    }
    deps.users.make_assignable(rid(PUB), 1);
    deps.users.make_assignable(rid(PUB), 3);
    (routes::<TestDeps>().with_state(Arc::clone(&deps)), deps)
}

struct Res {
    status: StatusCode,
    headers: axum::http::HeaderMap,
    body: Value,
}

async fn call(app: &axum::Router, method: &str, uri: &str, token: Option<&str>, body: Option<Value>) -> Res {
    let mut req = Request::builder().method(method).uri(uri);
    if let Some(t) = token {
        req = req.header("authorization", format!("token {t}"));
    }
    let body = body.map(|v| v.to_string()).unwrap_or_default();
    let res = app.clone().oneshot(req.body(Body::from(body)).unwrap()).await.unwrap();
    let status = res.status();
    let headers = res.headers().clone();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let body = if bytes.is_empty() { Value::Null } else { serde_json::from_slice(&bytes).unwrap() };
    Res { status, headers, body }
}

fn link(r: &Res) -> String {
    r.headers.get("link").map(|v| v.to_str().unwrap().to_owned()).unwrap_or_default()
}

async fn new_issue(app: &axum::Router, token: &str, title: &str) -> Value {
    let r = call(app, "POST", "/repositories/42/issues", Some(token), Some(json!({ "title": title }))).await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    r.body
}

fn error_message(r: &Res) -> &str {
    r.body["message"].as_str().unwrap()
}

// ------------------------------------------------------------- issues

#[tokio::test]
async fn create_issue_with_labels_milestone_and_assignees() {
    let (app, _) = app();
    let m = call(&app, "POST", "/repositories/42/milestones", Some("alice"), Some(json!({"title": "v1"}))).await;
    assert_eq!(m.status, StatusCode::CREATED);

    let r = call(
        &app,
        "POST",
        "/repositories/42/issues",
        Some("carol"),
        Some(json!({"title": "Found a bug", "body": "details", "labels": ["bug", {"name": "ui"}], "milestone": 1, "assignees": ["alice"]})),
    )
    .await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    let b = &r.body;
    assert_eq!(b["url"], "https://api.gitvault.test/repos/octo/hello/issues/1");
    assert_eq!(b["html_url"], "https://gitvault.test/octo/hello/issues/1");
    assert_eq!(b["labels_url"], "https://api.gitvault.test/repos/octo/hello/issues/1/labels{/name}");
    assert!(b["node_id"].as_str().unwrap().starts_with("I_"));
    assert_eq!(b["number"], 1);
    assert_eq!(b["state"], "open");
    assert_eq!(b["user"]["login"], "carol");
    assert_eq!(b["labels"].as_array().unwrap().len(), 2);
    assert_eq!(b["labels"][0]["name"], "bug");
    assert_eq!(b["labels"][0]["default"], true);
    assert_eq!(b["labels"][1]["color"], "ededed");
    assert_eq!(b["milestone"]["number"], 1);
    assert_eq!(b["milestone"]["open_issues"], 1);
    assert_eq!(b["assignees"][0]["login"], "alice");
    assert_eq!(b["assignee"]["login"], "alice");
    assert_eq!(b["body"], "details");
    assert_eq!(b["state_reason"], Value::Null);
    assert_eq!(b["closed_by"], Value::Null);
    assert!(b.as_object().unwrap().contains_key("closed_by"));
    assert_eq!(b["sub_issues_summary"], json!({"total": 0, "completed": 0, "percent_completed": 0}));
    assert_eq!(b["reactions"]["+1"], 0);
    assert_eq!(b["author_association"], "COLLABORATOR");

    // Field order follows issue_hash; serde_json maps sort keys, so check the raw body.
    let raw = app
        .clone()
        .oneshot(Request::get("/repositories/42/issues/1").header("authorization", "token bob").body(Body::empty()).unwrap())
        .await
        .unwrap();
    let text = String::from_utf8(raw.into_body().collect().await.unwrap().to_bytes().to_vec()).unwrap();
    let pos = |k: &str| text.find(&format!("\"{k}\":")).unwrap();
    assert!(pos("url") < pos("repository_url"));
    assert!(pos("html_url") < pos("id"));
    assert!(pos("closed_at") < pos("assignee"));
    assert!(pos("body") < pos("closed_by"));
    assert!(pos("timeline_url") < pos("state_reason"));
}

#[tokio::test]
async fn reader_cannot_set_collaborator_attributes_on_create() {
    let (app, _) = app();
    let r = call(&app, "POST", "/repositories/42/issues", Some("bob"), Some(json!({"title": "x", "labels": ["bug"], "assignees": ["alice"]}))).await;
    assert_eq!(r.status, StatusCode::CREATED);
    assert_eq!(r.body["labels"], json!([]));
    assert_eq!(r.body["assignees"], json!([]));
    assert_eq!(r.body["author_association"], "NONE");
}

#[tokio::test]
async fn create_issue_validation() {
    let (app, _) = app();
    let r = call(&app, "POST", "/repositories/42/issues", Some("carol"), Some(json!({"title": "  "}))).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(r.body["message"], "Validation Failed");
    assert_eq!(
        r.body["errors"],
        json!([{"message": "title can't be blank", "value": null, "resource": "Issue", "field": "title", "code": "invalid"}])
    );
    assert_eq!(r.body["status"], "422");
    assert_eq!(r.body["documentation_url"], "https://docs.gitvault.test/rest");

    let r = call(&app, "POST", "/repositories/42/issues", Some("carol"), Some(json!({}))).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(error_message(&r), "Invalid request.\n\n\"title\" wasn't supplied.");

    let r = call(&app, "POST", "/repositories/42/issues", Some("carol"), Some(json!({"title": "t", "assignee": "alice", "assignees": ["alice"]}))).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(error_message(&r), "You cannot pass both `assignee` and `assignees`. Only one may be provided.");

    let r = call(&app, "POST", "/repositories/42/issues", Some("carol"), Some(json!({"title": "t", "milestone": 9}))).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(r.body["errors"], json!([{"value": 9, "resource": "Issue", "field": "milestone", "code": "invalid"}]));

    let r = call(&app, "POST", "/repositories/42/issues", Some("carol"), Some(json!({"title": "t", "assignees": ["nobody"]}))).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(r.body["errors"][0]["field"], "assignees");

    let r = call(&app, "POST", "/repositories/42/issues", Some("carol"), Some(json!({"title": "t", "labels": [""]}))).await;
    assert_eq!(r.body["errors"], json!([{"resource": "Label", "field": "name", "code": "missing_field"}]));

    let r = call(&app, "POST", "/repositories/42/issues", Some("carol"), None).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    let req = Request::post("/repositories/42/issues").header("authorization", "token carol").body(Body::from("{")).unwrap();
    assert_eq!(app.clone().oneshot(req).await.unwrap().status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn create_issue_access() {
    let (app, _) = app();
    // Anonymous on a public repository: control_access :open_issue is a 404.
    let r = call(&app, "POST", "/repositories/42/issues", None, Some(json!({"title": "t"}))).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    // Private repository the caller cannot see: 404, not 403.
    let r = call(&app, "POST", "/repositories/43/issues", Some("dave"), Some(json!({"title": "t"}))).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    assert_eq!(error_message(&r), "Not Found");
    // Bad credentials.
    let r = call(&app, "POST", "/repositories/42/issues", Some("nope"), Some(json!({"title": "t"}))).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    assert_eq!(error_message(&r), "Bad credentials");
    // Archived.
    let r = call(&app, "POST", "/repositories/44/issues", Some("alice"), Some(json!({"title": "t"}))).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    assert_eq!(error_message(&r), "Repository was archived so is read-only.");
    // Unknown repository.
    let r = call(&app, "GET", "/repositories/999/issues", Some("alice"), None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn get_issue_and_hidden_repositories() {
    let (app, _) = app();
    new_issue(&app, "carol", "one").await;
    let r = call(&app, "GET", "/repositories/42/issues/1", None, None).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.body["title"], "one");
    let r = call(&app, "GET", "/repositories/42/issues/2", None, None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    let r = call(&app, "GET", "/repositories/42/issues/abc", None, None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);

    let c = call(&app, "POST", "/repositories/43/issues", Some("alice"), Some(json!({"title": "s"}))).await;
    assert_eq!(c.status, StatusCode::CREATED);
    assert_eq!(call(&app, "GET", "/repositories/43/issues/1", Some("bob"), None).await.status, StatusCode::NOT_FOUND);
    assert_eq!(call(&app, "GET", "/repositories/43/issues/1", None, None).await.status, StatusCode::NOT_FOUND);
    assert_eq!(call(&app, "GET", "/repositories/43/issues/1", Some("alice"), None).await.status, StatusCode::OK);
}

#[tokio::test]
async fn list_issues_filters_and_pagination() {
    let (app, _) = app();
    for t in ["a", "b", "c"] {
        new_issue(&app, "carol", t).await;
    }
    call(&app, "PATCH", "/repositories/42/issues/2", Some("carol"), Some(json!({"state": "closed"}))).await;

    let r = call(&app, "GET", "/repositories/42/issues", None, None).await;
    assert_eq!(r.status, StatusCode::OK);
    let numbers: Vec<u64> = r.body.as_array().unwrap().iter().map(|i| i["number"].as_u64().unwrap()).collect();
    assert_eq!(numbers, vec![3, 1]);

    let r = call(&app, "GET", "/repositories/42/issues?state=all&direction=asc&per_page=2", None, None).await;
    let numbers: Vec<u64> = r.body.as_array().unwrap().iter().map(|i| i["number"].as_u64().unwrap()).collect();
    assert_eq!(numbers, vec![1, 2]);
    assert_eq!(
        link(&r),
        "<https://api.gitvault.test/repositories/42/issues?state=all&direction=asc&per_page=2&page=2>; rel=\"next\", \
         <https://api.gitvault.test/repositories/42/issues?state=all&direction=asc&per_page=2&page=2>; rel=\"last\""
    );
    let r = call(&app, "GET", "/repositories/42/issues?state=all&direction=asc&per_page=2&page=2", None, None).await;
    assert_eq!(r.body.as_array().unwrap().len(), 1);
    assert!(link(&r).contains("rel=\"prev\""));
    assert!(link(&r).contains("rel=\"first\""));

    let r = call(&app, "GET", "/repositories/42/issues?state=closed", None, None).await;
    assert_eq!(r.body.as_array().unwrap().len(), 1);
    assert_eq!(r.body[0]["state_reason"], "completed");

    let r = call(&app, "GET", "/repositories/42/issues?state=bogus", None, None).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(r.body["errors"], json!([{"value": "bogus", "resource": "Issue", "field": "state", "code": "invalid"}]));

    call(&app, "POST", "/repositories/42/issues/3/labels", Some("carol"), Some(json!(["bug"]))).await;
    let r = call(&app, "GET", "/repositories/42/issues?labels=BUG", None, None).await;
    assert_eq!(r.body.as_array().unwrap().len(), 1);
    let r = call(&app, "GET", "/repositories/42/issues?creator=carol&assignee=none", None, None).await;
    assert_eq!(r.body.as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn update_issue_state_and_fields() {
    let (app, _) = app();
    new_issue(&app, "bob", "mine").await;

    let r = call(
        &app,
        "PATCH",
        "/repositories/42/issues/1",
        Some("carol"),
        Some(json!({"state": "closed", "state_reason": "not_planned", "title": "renamed"})),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(r.body["state"], "closed");
    assert_eq!(r.body["state_reason"], "not_planned");
    assert_eq!(r.body["title"], "renamed");
    assert_eq!(r.body["closed_by"]["login"], "carol");

    let r = call(&app, "POST", "/repositories/42/issues/1", Some("carol"), Some(json!({"state": {"value": "open"}}))).await;
    assert_eq!(r.body["state"], "open");
    assert_eq!(r.body["state_reason"], "reopened");

    let r = call(&app, "PATCH", "/repositories/42/issues/1", Some("carol"), Some(json!({"state_reason": "bogus"}))).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(error_message(&r), "Please specify a valid state reason.");

    let r = call(&app, "PATCH", "/repositories/42/issues/1", Some("carol"), Some(json!({"state": {}}))).await;
    assert_eq!(error_message(&r), "state.value is required when state is provided as an object.");

    let r = call(&app, "PATCH", "/repositories/42/issues/1", Some("carol"), Some(json!({"title": ""}))).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(r.body["errors"], json!([{"resource": "Issue", "code": "missing_field", "field": "title"}]));

    // The author (a reader) may edit the title, but collaborator-only keys are dropped.
    let r = call(&app, "PATCH", "/repositories/42/issues/1", Some("bob"), Some(json!({"title": "by bob", "labels": ["bug"]}))).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.body["title"], "by bob");
    assert_eq!(r.body["labels"], json!([]));

    // Milestone set and cleared.
    call(&app, "POST", "/repositories/42/milestones", Some("alice"), Some(json!({"title": "v1"}))).await;
    let r = call(&app, "PATCH", "/repositories/42/issues/1", Some("carol"), Some(json!({"milestone": "1"}))).await;
    assert_eq!(r.body["milestone"]["title"], "v1");
    let r = call(&app, "PATCH", "/repositories/42/issues/1", Some("carol"), Some(json!({"milestone": null}))).await;
    assert_eq!(r.body["milestone"], Value::Null);
}

#[tokio::test]
async fn update_issue_access() {
    let (app, _) = app();
    new_issue(&app, "carol", "theirs").await;
    // A reader who is not the author: forbid (403) with the default message.
    let r = call(&app, "PATCH", "/repositories/42/issues/1", Some("bob"), Some(json!({"title": "x"}))).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    assert_eq!(error_message(&r), "Must have admin rights to Repository.");
    // Anonymous on a public repository: challenged (401).
    let r = call(&app, "PATCH", "/repositories/42/issues/1", None, Some(json!({"title": "x"}))).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    assert_eq!(error_message(&r), "Requires authentication");
    // A read-only credential narrows alice (admin) to read.
    let r = call(&app, "PATCH", "/repositories/42/issues/1", Some("alice-ro"), Some(json!({"title": "x"}))).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    // On a private repository the read-only token still reads.
    call(&app, "POST", "/repositories/43/issues", Some("alice"), Some(json!({"title": "s"}))).await;
    assert_eq!(call(&app, "GET", "/repositories/43/issues/1", Some("alice-ro"), None).await.status, StatusCode::OK);
    assert_eq!(
        call(&app, "PATCH", "/repositories/43/issues/1", Some("dave"), Some(json!({"title": "x"}))).await.status,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn lock_and_unlock() {
    let (app, _) = app();
    new_issue(&app, "carol", "hot").await;
    let r = call(&app, "PUT", "/repositories/42/issues/1/lock", Some("carol"), Some(json!({"lock_reason": "too heated"}))).await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
    let r = call(&app, "GET", "/repositories/42/issues/1", None, None).await;
    assert_eq!(r.body["locked"], true);
    assert_eq!(r.body["active_lock_reason"], "too heated");

    let r = call(&app, "PUT", "/repositories/42/issues/1/lock", Some("bob"), None).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    let r = call(&app, "PUT", "/repositories/42/issues/1/lock", None, None).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    let r = call(&app, "PUT", "/repositories/42/issues/9/lock", Some("carol"), None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);

    let r = call(&app, "DELETE", "/repositories/42/issues/1/lock", Some("carol"), None).await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
    let r = call(&app, "GET", "/repositories/42/issues/1", None, None).await;
    assert_eq!(r.body["locked"], false);
    assert_eq!(r.body["active_lock_reason"], Value::Null);
}

// ------------------------------------------------------------- labels

#[tokio::test]
async fn repository_labels_crud() {
    let (app, _) = app();
    let r = call(&app, "POST", "/repositories/42/labels", Some("carol"), Some(json!({"name": "needs review.v2", "color": "#abc", "description": "d"}))).await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    assert_eq!(r.body["name"], "needs review.v2");
    assert_eq!(r.body["color"], "aabbcc");
    assert_eq!(r.body["default"], false);
    assert_eq!(r.body["url"], "https://api.gitvault.test/repos/octo/hello/labels/needs%20review.v2");
    assert!(r.body["node_id"].as_str().unwrap().starts_with("LA_"));

    let r = call(&app, "POST", "/repositories/42/labels", Some("carol"), Some(json!({"name": "Needs Review.v2"}))).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(r.body["errors"], json!([{"resource": "Label", "code": "already_exists", "field": "name"}]));

    let r = call(&app, "POST", "/repositories/42/labels", Some("carol"), Some(json!({"name": "x", "color": "zzzzzz"}))).await;
    assert_eq!(r.body["errors"], json!([{"resource": "Label", "code": "invalid", "field": "color"}]));

    // Reader: control_access without forbid is a 404.
    let r = call(&app, "POST", "/repositories/42/labels", Some("bob"), Some(json!({"name": "x"}))).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);

    let r = call(&app, "GET", "/repositories/42/labels/needs%20review.v2", None, None).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.body["description"], "d");
    assert_eq!(call(&app, "GET", "/repositories/42/labels/missing", None, None).await.status, StatusCode::NOT_FOUND);

    let r = call(&app, "PATCH", "/repositories/42/labels/needs%20review.v2", Some("carol"), Some(json!({"new_name": "reviewed"}))).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.body["name"], "reviewed");
    assert_eq!(r.body["color"], "aabbcc");

    for n in 0..3 {
        call(&app, "POST", "/repositories/42/labels", Some("carol"), Some(json!({"name": format!("l{n}")}))).await;
    }
    let r = call(&app, "GET", "/repositories/42/labels?per_page=3", None, None).await;
    assert_eq!(r.body.as_array().unwrap().len(), 3);
    assert!(link(&r).contains("page=2>; rel=\"next\""));

    // Delete needs write (carol); a reader gets 404.
    assert_eq!(call(&app, "DELETE", "/repositories/42/labels/reviewed", Some("bob"), None).await.status, StatusCode::NOT_FOUND);
    assert_eq!(call(&app, "DELETE", "/repositories/42/labels/reviewed", Some("carol"), None).await.status, StatusCode::NO_CONTENT);
    assert_eq!(call(&app, "GET", "/repositories/42/labels/reviewed", None, None).await.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn issue_labels() {
    let (app, _) = app();
    new_issue(&app, "carol", "t").await;
    let r = call(&app, "POST", "/repositories/42/issues/1/labels", Some("carol"), Some(json!({"labels": ["bug", "ui"]}))).await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(r.body.as_array().unwrap().len(), 2);

    let r = call(&app, "GET", "/repositories/42/issues/1/labels?per_page=1", None, None).await;
    assert_eq!(r.body.as_array().unwrap().len(), 1);
    assert!(link(&r).contains("rel=\"last\""));

    let r = call(&app, "PUT", "/repositories/42/issues/1/labels", Some("carol"), Some(json!(["docs"]))).await;
    assert_eq!(r.body.as_array().unwrap().iter().map(|l| l["name"].clone()).collect::<Vec<_>>(), vec![json!("docs")]);

    let r = call(&app, "DELETE", "/repositories/42/issues/1/labels/nope", Some("carol"), None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    assert_eq!(error_message(&r), "Label does not exist");
    let r = call(&app, "DELETE", "/repositories/42/issues/1/labels/DOCS", Some("carol"), None).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.body, json!([]));

    let r = call(&app, "POST", "/repositories/42/issues/1/labels", Some("carol"), Some(json!([" "]))).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(r.body["errors"], json!([{"value": "<empty_label>", "resource": "Label", "field": "name", "code": "invalid"}]));

    let many: Vec<String> = (0..101).map(|i| format!("x{i}")).collect();
    let r = call(&app, "POST", "/repositories/42/issues/1/labels", Some("carol"), Some(json!(many))).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(error_message(&r), "Validation Failed. Issues cannot have more than 100 labels");

    let r = call(&app, "POST", "/repositories/42/issues/1/labels", Some("bob"), Some(json!(["bug"]))).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    let r = call(&app, "POST", "/repositories/42/issues/1/labels", None, Some(json!(["bug"]))).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);

    call(&app, "POST", "/repositories/42/issues/1/labels", Some("carol"), Some(json!(["bug"]))).await;
    assert_eq!(call(&app, "DELETE", "/repositories/42/issues/1/labels", Some("carol"), None).await.status, StatusCode::NO_CONTENT);
    assert_eq!(call(&app, "GET", "/repositories/42/issues/1/labels", None, None).await.body, json!([]));
}

// ------------------------------------------------------------- milestones

#[tokio::test]
async fn milestones_crud() {
    let (app, _) = app();
    let r = call(&app, "POST", "/repositories/42/milestones", Some("carol"), Some(json!({"title": "v1", "due_on": "2030-01-02T08:00:00Z", "description": "first"}))).await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    let b = &r.body;
    assert_eq!(b["url"], "https://api.gitvault.test/repos/octo/hello/milestones/1");
    assert_eq!(b["html_url"], "https://gitvault.test/octo/hello/milestone/1");
    assert_eq!(b["labels_url"], "https://api.gitvault.test/repos/octo/hello/milestones/1/labels");
    assert!(b["node_id"].as_str().unwrap().starts_with("MI_"));
    assert_eq!(b["due_on"], "2030-01-02T00:00:00Z");
    assert_eq!(b["state"], "open");
    assert_eq!(b["creator"]["login"], "carol");

    let r = call(&app, "POST", "/repositories/42/milestones", Some("carol"), Some(json!({"title": "v1"}))).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(r.body["errors"][0]["code"], "already_exists");
    let r = call(&app, "POST", "/repositories/42/milestones", Some("bob"), Some(json!({"title": "v2"}))).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);

    call(&app, "POST", "/repositories/42/milestones", Some("carol"), Some(json!({"title": "v2", "state": "closed"}))).await;
    call(&app, "POST", "/repositories/42/milestones", Some("carol"), Some(json!({"title": "v3"}))).await;
    let r = call(&app, "GET", "/repositories/42/milestones", None, None).await;
    let titles: Vec<&str> = r.body.as_array().unwrap().iter().map(|m| m["title"].as_str().unwrap()).collect();
    assert_eq!(titles, vec!["v1", "v3"]);
    let r = call(&app, "GET", "/repositories/42/milestones?state=all&per_page=1", None, None).await;
    assert_eq!(r.body.as_array().unwrap().len(), 1);
    assert!(link(&r).contains("page=3>; rel=\"last\""));

    let r = call(&app, "PATCH", "/repositories/42/milestones/1", Some("carol"), Some(json!({"state": "closed", "title": "v1.0"}))).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.body["state"], "closed");
    assert_eq!(r.body["title"], "v1.0");
    assert_eq!(r.body["description"], "first");

    assert_eq!(call(&app, "GET", "/repositories/42/milestones/99", None, None).await.status, StatusCode::NOT_FOUND);
    assert_eq!(call(&app, "DELETE", "/repositories/42/milestones/1", Some("bob"), None).await.status, StatusCode::NOT_FOUND);
    assert_eq!(call(&app, "DELETE", "/repositories/42/milestones/1", Some("carol"), None).await.status, StatusCode::NO_CONTENT);
    assert_eq!(call(&app, "GET", "/repositories/42/milestones/1", None, None).await.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn milestone_labels() {
    let (app, _) = app();
    call(&app, "POST", "/repositories/42/milestones", Some("carol"), Some(json!({"title": "v1"}))).await;
    call(&app, "POST", "/repositories/42/issues", Some("carol"), Some(json!({"title": "a", "milestone": 1, "labels": ["bug"]}))).await;
    call(&app, "POST", "/repositories/42/issues", Some("carol"), Some(json!({"title": "b", "labels": ["ui"]}))).await;
    let r = call(&app, "GET", "/repositories/42/milestones/1/labels", None, None).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.body.as_array().unwrap().len(), 1);
    assert_eq!(r.body[0]["name"], "bug");
    assert_eq!(call(&app, "GET", "/repositories/42/milestones/5/labels", None, None).await.status, StatusCode::NOT_FOUND);
}

// ------------------------------------------------------------- assignees

#[tokio::test]
async fn assignees() {
    let (app, _) = app();
    let r = call(&app, "GET", "/repositories/42/assignees?per_page=1", None, None).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.body[0]["login"], "alice");
    assert!(link(&r).contains("rel=\"next\""));
    assert_eq!(call(&app, "GET", "/repositories/42/assignees/Carol", None, None).await.status, StatusCode::NO_CONTENT);
    let r = call(&app, "GET", "/repositories/42/assignees/bob", None, None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    assert_eq!(error_message(&r), "Not Found");

    new_issue(&app, "carol", "t").await;
    let r = call(&app, "GET", "/repositories/42/issues/1/assignees/bob", None, None).await;
    assert_eq!(error_message(&r), "User cannot be assigned to this issue.");
    assert_eq!(call(&app, "GET", "/repositories/42/issues/1/assignees/alice", None, None).await.status, StatusCode::NO_CONTENT);

    let r = call(&app, "POST", "/repositories/42/issues/1/assignees", Some("carol"), Some(json!({"assignees": ["alice", "bob", "ghost"]}))).await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    let logins: Vec<&str> = r.body["assignees"].as_array().unwrap().iter().map(|u| u["login"].as_str().unwrap()).collect();
    assert_eq!(logins, vec!["alice"]);

    let r = call(&app, "DELETE", "/repositories/42/issues/1/assignees", Some("carol"), Some(json!({"assignees": ["alice"]}))).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.body["assignees"], json!([]));

    let r = call(&app, "POST", "/repositories/42/issues/1/assignees", Some("bob"), Some(json!({"assignees": ["alice"]}))).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    let r = call(&app, "POST", "/repositories/42/issues/1/assignees", None, Some(json!({"assignees": ["alice"]}))).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
}

// ------------------------------------------------------------- sub-issues

#[tokio::test]
async fn sub_issues() {
    let (app, _) = app();
    let parent = new_issue(&app, "carol", "parent").await;
    let child = new_issue(&app, "carol", "child").await;
    let child_id = child["id"].clone();

    let r = call(&app, "GET", "/repositories/42/issues/2/parent", None, None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    assert_eq!(error_message(&r), "No parent issue found");

    let r = call(&app, "POST", "/repositories/42/issues/1/sub_issues", Some("carol"), Some(json!({"sub_issue_id": child_id}))).await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    assert_eq!(r.body["number"], 1);
    assert_eq!(r.body["sub_issues_summary"]["total"], 1);
    assert!(r.body.as_object().unwrap().contains_key("repository"));

    let r = call(&app, "GET", "/repositories/42/issues/2/parent", None, None).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.body["id"], parent["id"]);
    let r = call(&app, "GET", "/repositories/42/issues/2", None, None).await;
    assert_eq!(r.body["parent_issue_url"], "https://api.gitvault.test/repos/octo/hello/issues/1");

    let r = call(&app, "GET", "/repositories/42/issues/1/sub_issues", None, None).await;
    assert_eq!(r.body.as_array().unwrap().len(), 1);
    assert_eq!(r.body[0]["number"], 2);

    // Duplicate and self.
    let r = call(&app, "POST", "/repositories/42/issues/1/sub_issues", Some("carol"), Some(json!({"sub_issue_id": child_id}))).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        error_message(&r),
        "An error occurred while adding the sub-issue to the parent issue. Issue may not contain duplicate sub-issues and Sub issue may only have one parent"
    );
    let r = call(&app, "POST", "/repositories/42/issues/1/sub_issues", Some("carol"), Some(json!({"sub_issue_id": parent["id"]}))).await;
    assert!(error_message(&r).contains("Sub issue cannot be the same as the parent issue"));

    let r = call(&app, "POST", "/repositories/42/issues/1/sub_issues", Some("carol"), Some(json!({"sub_issue_id": 9999}))).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    let r = call(&app, "POST", "/repositories/42/issues/1/sub_issues", Some("bob"), Some(json!({"sub_issue_id": child_id}))).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);

    let r = call(&app, "DELETE", "/repositories/42/issues/1/sub_issue", Some("carol"), Some(json!({"sub_issue_id": child_id}))).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.body["sub_issues_summary"]["total"], 0);
    let r = call(&app, "DELETE", "/repositories/42/issues/1/sub_issue", Some("carol"), Some(json!({"sub_issue_id": child_id}))).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn timestamps_comment_count_and_sorting() {
    use gitvault_issues::ids::{IssueNumber, IssueId};
    use gitvault_issues::IssueStore;
    let (app, deps) = app();
    let repo = rid(PUB);
    // 2026-01-01T00:00:00Z, then later.
    deps.issues.set_now(Some(1_767_225_600));
    let a = new_issue(&app, "carol", "a").await;
    assert_eq!(a["created_at"], "2026-01-01T00:00:00Z");
    assert_eq!(a["updated_at"], "2026-01-01T00:00:00Z");
    assert_eq!(a["closed_at"], Value::Null);
    assert_eq!(a["comments"], 0);
    deps.issues.set_now(Some(1_767_225_700));
    new_issue(&app, "carol", "b").await;

    // Closing sets closed_at and updated_at on the rendered (stored) row.
    deps.issues.set_now(Some(1_767_225_800));
    let r = call(&app, "PATCH", "/repositories/42/issues/1", Some("carol"), Some(json!({"state": "closed"}))).await;
    assert_eq!(r.body["created_at"], "2026-01-01T00:00:00Z");
    assert_eq!(r.body["updated_at"], "2026-01-01T00:03:20Z");
    assert_eq!(r.body["closed_at"], "2026-01-01T00:03:20Z");

    // The counter is the store's.
    let first = deps.issues.issue(repo, IssueNumber(1)).await.unwrap().unwrap().id;
    deps.issues.set_now(Some(1_767_225_900));
    deps.issues.update_comment_count(first, 3).await.unwrap();
    let r = call(&app, "GET", "/repositories/42/issues/1", None, None).await;
    assert_eq!(r.body["comments"], 3);
    assert_eq!(r.body["updated_at"], "2026-01-01T00:05:00Z");
    assert_ne!(first, IssueId(0));

    let numbers = |r: &Res| r.body.as_array().unwrap().iter().map(|i| i["number"].as_u64().unwrap()).collect::<Vec<_>>();
    let r = call(&app, "GET", "/repositories/42/issues?state=all&sort=updated", None, None).await;
    assert_eq!(numbers(&r), vec![1, 2]);
    let r = call(&app, "GET", "/repositories/42/issues?state=all&sort=comments&direction=asc", None, None).await;
    assert_eq!(numbers(&r), vec![2, 1]);
    let r = call(&app, "GET", "/repositories/42/issues?state=all", None, None).await;
    assert_eq!(numbers(&r), vec![2, 1]);
}
