use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt;

use gitvault_api::{ApiConfig, Deps};
use gitvault_api_review_comments::memory::MemReviewComments;
use gitvault_api_review_comments::routes;
use gitvault_core::auth::{Action, CredentialGrant, CredentialKind, Grant, Principal, RepoFacts};
use gitvault_core::ids::RepoId;
use gitvault_core::memory::{MemDb, MemDirectory, MemGrants, MemHooks, MemProtections, MemReconcile, MemRefs, MemTokens};
use gitvault_core::ports::RepoInfo;
use gitvault_core::refs::Oid;
use gitvault_issues::ids::{IssueId, IssueNumber, PullRequestId, UserId};
use gitvault_pulls::model::{BranchSide, PullRequest, ReviewableState};
use gitvault_pulls::ports::PullStore;
use gitvault_review_comments::diff::{Diff, DiffEntry};

type Api = Deps<MemRefs, MemDb, MemReconcile, MemGrants, MemTokens, MemDirectory, MemProtections, MemHooks>;
type B = MemReviewComments<Api>;

const MONA: u64 = 1; // writer on both repositories
const HUBOT: u64 = 2; // reader of the private repository
const EVE: u64 = 3; // no grants
const T0: i64 = 1_700_000_000;
const DOCS: &str = "https://docs.example.com/rest";

const PATCH: &str = "@@ -1,4 +1,5 @@\n one\n-two\n+TWO\n+2b\n three\n four\n@@ -10,2 +11,2 @@\n ten\n-eleven\n+ELEVEN\n";

fn repo(n: u64) -> RepoId {
    RepoId::new(n).unwrap()
}

fn oid(c: char) -> Oid {
    Oid::new(&c.to_string().repeat(40)).unwrap()
}

#[derive(Debug)]
struct Kind(CredentialKind);
impl CredentialGrant for Kind {
    fn kind(&self) -> CredentialKind {
        self.0
    }
    fn permits(&self, _: Action, _: &RepoFacts) -> bool {
        true
    }
}

fn pull(repo_id: u64, id: u64, number: u64) -> PullRequest {
    let side = |sha, r: &str| BranchSide {
        repo: Some(repo(repo_id)),
        owner_login: Some("octo".into()),
        ref_name: r.into(),
        sha,
    };
    PullRequest {
        id: PullRequestId(id),
        issue_id: IssueId(id * 10),
        number: IssueNumber(number),
        repo: repo(repo_id),
        author: UserId(MONA),
        title: "t".into(),
        body: None,
        base: side(oid('a'), "main"),
        head: side(oid('c'), "topic"),
        reviewable_state: ReviewableState::Ready,
        issue_open: true,
        merged: None,
        fork_collab_allowed: false,
        mergeable: None,
        merge_commit_sha: None,
    }
}

fn setup() -> (Arc<B>, Router) {
    let api = Api {
        refs: MemRefs::default(),
        tx: MemDb::default(),
        reconcile: MemReconcile::default(),
        authz: MemGrants::default(),
        authn: MemTokens::default(),
        directory: MemDirectory::default(),
        protections: MemProtections::default(),
        hooks: MemHooks::default(),
        rulesets: Default::default(),
        config: ApiConfig { api_base: "https://api.example.com".into(), docs_base: "https://docs.example.com".into() },
    };
    api.authn.insert("mona", MONA);
    api.authn.insert("hubot", HUBOT);
    api.authn.insert("eve", EVE);
    api.authn.insert_principal("fg", Principal::with_grant(HUBOT, Arc::new(Kind(CredentialKind::FineGrainedToken))));
    api.authn.insert_principal(
        "inst",
        Principal::Installation { installation_id: 9, bot_id: 99, grant: Grant::new(Kind(CredentialKind::App)) },
    );
    for (id, name, archived) in [(10, "app", false), (11, "secret", false), (12, "old", true)] {
        api.directory.insert(RepoInfo {
            id: repo(id),
            owner_login: "octo".into(),
            name: name.into(),
            default_branch: "main".into(),
            archived,
            locked: false,
            merge_queue_enabled: false,
        });
    }
    api.authz.make_public(repo(10));
    api.authz.make_public(repo(12));
    for r in [10, 11, 12] {
        api.authz.grant(MONA, Action::WriteRef, repo(r));
    }
    api.authz.grant(HUBOT, Action::ReadRefs, repo(11));

    let b = Arc::new(MemReviewComments::new(Arc::new(api), T0));
    for (r, id) in [(10, 7), (11, 8), (12, 9)] {
        let p = pull(r, id, 3);
        b.pulls.put(p);
        b.diffs.set_commits(repo(r), &oid('a'), &oid('c'), vec![oid('b'), oid('c')]);
        b.diffs.set_merge_base(repo(r), &oid('a'), &oid('c'), oid('a'));
        b.diffs.set_merge_base(repo(r), &oid('a'), &oid('b'), oid('a'));
        b.diffs.set_diff(repo(r), Diff {
            base: oid('a'),
            head: oid('c'),
            entries: vec![
                DiffEntry::from_patch("a.txt", None, Some(PATCH)),
                DiffEntry::from_patch("logo.png", None, None),
            ],
        });
    }
    for (id, login) in [(MONA, "mona"), (HUBOT, "hubot"), (EVE, "eve"), (99, "app[bot]")] {
        b.lookups.users.lock().unwrap().insert(UserId(id), json!({"login": login, "id": id}));
    }
    b.lookups.associations.lock().unwrap().insert((repo(10), UserId(MONA)), "OWNER".into());
    let router = routes::<B>().with_state(b.clone());
    (b, router)
}

struct Res {
    status: StatusCode,
    headers: axum::http::HeaderMap,
    text: String,
}

impl Res {
    fn json(&self) -> Value {
        serde_json::from_str(&self.text).unwrap_or(Value::Null)
    }
}

async fn call(router: &Router, method: &str, path: &str, token: Option<&str>, body: Option<Value>) -> Res {
    let mut req = Request::builder().method(method).uri(path);
    if let Some(t) = token {
        req = req.header("authorization", format!("token {t}"));
    }
    let body = body.map(|b| Body::from(b.to_string())).unwrap_or_else(Body::empty);
    let res = router.clone().oneshot(req.body(body).unwrap()).await.unwrap();
    let status = res.status();
    let headers = res.headers().clone();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    Res { status, headers, text: String::from_utf8(bytes.to_vec()).unwrap() }
}

fn error(status: u16, message: &str) -> Value {
    json!({"message": message, "documentation_url": DOCS, "status": status.to_string()})
}

fn line_comment(line: i64) -> Value {
    json!({"body": "nit", "commit_id": "c".repeat(40), "path": "a.txt", "line": line})
}

const C: &str = "/repositories/10/pulls/3/comments";

#[tokio::test]
async fn create_line_comment_body_and_field_order() {
    let (_, r) = setup();
    let res = call(&r, "POST", C, Some("mona"), Some(line_comment(2))).await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.text);
    let v = res.json();
    let url = "https://api.example.com/repos/octo/app/pulls/comments/1";
    let html = "https://example.com/octo/app/pull/3#discussion_r1";
    let pull_url = "https://api.example.com/repos/octo/app/pulls/3";
    assert_eq!(
        v,
        json!({
            "url": url,
            "pull_request_review_id": 1001,
            "id": 1,
            "node_id": v["node_id"],
            "diff_hunk": "@@ -1,4 +1,5 @@\n one\n-two\n+TWO",
            "path": "a.txt",
            "commit_id": "c".repeat(40),
            "original_commit_id": "c".repeat(40),
            "user": {"login": "mona", "id": 1},
            "body": "nit",
            "created_at": "2023-11-14T22:13:20Z",
            "updated_at": "2023-11-14T22:13:20Z",
            "html_url": html,
            "pull_request_url": pull_url,
            "_links": {"self": {"href": url}, "html": {"href": html}, "pull_request": {"href": pull_url}},
            "reactions": {"url": format!("{url}/reactions"), "total_count": 0, "+1": 0, "-1": 0, "laugh": 0,
                "hooray": 0, "confused": 0, "heart": 0, "rocket": 0, "eyes": 0},
            "start_line": null,
            "original_start_line": null,
            "start_side": null,
            "line": 2,
            "original_line": 2,
            "side": "RIGHT",
            "author_association": "OWNER",
            "original_position": 3,
            "position": 3,
            "subject_type": "line"
        })
    );
    assert!(v["node_id"].as_str().unwrap().starts_with("PRRC_"));
    let keys = [
        "\"url\"", "\"pull_request_review_id\"", "\"id\"", "\"node_id\"", "\"diff_hunk\"", "\"path\"", "\"commit_id\"",
        "\"original_commit_id\"", "\"user\"", "\"body\"", "\"created_at\"", "\"updated_at\"", "\"html_url\"",
        "\"pull_request_url\"", "\"_links\"", "\"reactions\"", "\"start_line\"", "\"original_start_line\"",
        "\"start_side\"", "\"line\"", "\"original_line\"", "\"side\"", "\"author_association\"",
        "\"original_position\"", "\"position\"", "\"subject_type\"",
    ];
    let pos: Vec<usize> = keys.iter().map(|k| res.text.find(&format!("{k}:")).unwrap()).collect();
    assert!(pos.windows(2).all(|w| w[0] < w[1]), "field order: {}", res.text);
}

#[tokio::test]
async fn create_range_file_and_legacy_position() {
    let (b, r) = setup();
    let mut range = line_comment(3);
    range["start_line"] = json!(1);
    let v = call(&r, "POST", C, Some("mona"), Some(range)).await.json();
    assert_eq!((v["start_line"].clone(), v["start_side"].clone(), v["line"].clone()), (json!(1), json!("RIGHT"), json!(3)));
    assert_eq!(v["diff_hunk"], "@@ -1,4 +1,5 @@\n one\n-two\n+TWO\n+2b");

    let left = json!({"body": "gone", "commit_id": "c".repeat(40), "path": "a.txt", "line": 11, "side": "LEFT"});
    let v = call(&r, "POST", C, Some("mona"), Some(left)).await.json();
    assert_eq!((v["side"].clone(), v["position"].clone()), (json!("LEFT"), json!(9)));

    let file = json!({"body": "f", "commit_id": "c".repeat(40), "path": "logo.png", "subject_type": "file"});
    let res = call(&r, "POST", C, Some("mona"), Some(file)).await;
    assert_eq!(res.status, StatusCode::CREATED);
    let v = res.json();
    assert_eq!((v["subject_type"].clone(), v["line"].clone(), v["position"].clone(), v["diff_hunk"].clone()), (
        json!("file"),
        json!(1),
        json!(1),
        json!("")
    ));

    b.diffs.set_diff(repo(10), Diff { base: oid('a'), head: oid('b'), entries: vec![DiffEntry::from_patch("a.txt", None, Some(PATCH))] });
    let legacy = json!({"body": "old", "commit_id": "b".repeat(40), "path": "a.txt", "position": 2});
    let v = call(&r, "POST", C, Some("mona"), Some(legacy)).await.json();
    assert_eq!((v["line"].clone(), v["side"].clone(), v["commit_id"].clone()), (json!(2), json!("LEFT"), json!("b".repeat(40))));
}

#[tokio::test]
async fn create_validation_errors() {
    let (_, r) = setup();
    let res = call(&r, "POST", C, Some("mona"), Some(line_comment(7))).await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        res.json(),
        json!({"message": "Validation Failed", "errors": [
            {"resource": "PullRequestReviewThread", "code": "custom", "field": "line", "message": "line must be part of the diff"},
            {"resource": "PullRequestReviewThread", "code": "missing_field", "field": "diff_hunk"}
        ], "documentation_url": DOCS, "status": "422"})
    );
    assert!(res.text.starts_with("{\"message\":\"Validation Failed\",\"errors\":"));

    let mut bad_commit = line_comment(2);
    bad_commit["commit_id"] = json!("d".repeat(40));
    assert_eq!(
        call(&r, "POST", C, Some("mona"), Some(bad_commit)).await.json(),
        json!({"message": "Validation Failed", "errors": [
            {"message": "commit_id is not part of the pull request", "resource": "PullRequestReviewComment", "field": "commit_id", "code": "invalid"}
        ], "documentation_url": DOCS, "status": "422"})
    );

    let mut blank = line_comment(7);
    blank["body"] = json!("  ");
    assert_eq!(call(&r, "POST", C, Some("mona"), Some(blank)).await.json()["errors"], json!([
        {"resource": "PullRequestReviewComment", "code": "missing_field", "field": "body"}
    ]));

    let pos = json!({"body": "x", "commit_id": "c".repeat(40), "path": "a.txt", "position": 99});
    assert_eq!(call(&r, "POST", C, Some("mona"), Some(pos)).await.json()["errors"], json!([
        {"resource": "PullRequestReviewThread", "code": "invalid", "field": "position"},
        {"resource": "PullRequestReviewThread", "code": "missing_field", "field": "diff_hunk"}
    ]));

    let res = call(&r, "POST", C, Some("mona"), Some(json!({"body": "x", "commit_id": "c", "path": "a.txt", "line": 1, "side": "UP"}))).await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
    let m = res.json()["message"].as_str().unwrap().to_owned();
    assert!(m.starts_with("Invalid request.\n\nNo subschema in \"oneOf\" matched.\n"), "{m}");
    assert!(m.contains("UP is not a member of [\"LEFT\", \"RIGHT\"]."));

    let res = call(&r, "POST", C, Some("mona"), None).await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
    let res = call(&r, "POST", C, Some("mona"), Some(json!("{"))).await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn problems_parsing_json() {
    let (_, r) = setup();
    let req = Request::builder()
        .method("POST")
        .uri(C)
        .header("authorization", "token mona")
        .body(Body::from("{nope"))
        .unwrap();
    let res = r.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let v: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(v, error(400, "Problems parsing JSON"));
}

#[tokio::test]
async fn one_pending_review_per_user() {
    let (b, r) = setup();
    b.pulls
        .save_review(&gitvault_pulls::reviews::Review {
            id: gitvault_pulls::reviews::ReviewId(5),
            pull: PullRequestId(7),
            user: UserId(MONA),
            state: gitvault_pulls::reviews::ReviewState::Pending,
            body: None,
            head_sha: oid('c'),
            merge_base_sha: None,
            comment_count: 0,
        })
        .await
        .unwrap();
    assert_eq!(call(&r, "POST", C, Some("mona"), Some(line_comment(2))).await.json()["errors"], json!([
        {"resource": "PullRequestReview", "code": "custom", "field": "user_id", "message": "user_id can only have one pending review per pull request"}
    ]));
}

#[tokio::test]
async fn replies() {
    let (_, r) = setup();
    call(&r, "POST", C, Some("mona"), Some(line_comment(2))).await;
    let res = call(&r, "POST", C, Some("eve"), Some(json!({"body": "agreed", "in_reply_to": 1}))).await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.text);
    let v = res.json();
    assert_eq!((v["in_reply_to_id"].clone(), v["line"].clone(), v["author_association"].clone()), (json!(1), json!(2), json!("NONE")));
    assert!(res.text.find("\"in_reply_to_id\"").unwrap() < res.text.find("\"author_association\"").unwrap());

    // A reply to a reply still points at the thread's first comment.
    let res = call(&r, "POST", &format!("{C}/2/replies"), Some("mona"), Some(json!({"body": "ok"}))).await;
    assert_eq!(res.status, StatusCode::CREATED);
    assert_eq!(res.json()["in_reply_to_id"], 1);

    assert_eq!(
        call(&r, "POST", C, Some("mona"), Some(json!({"body": "x", "in_reply_to": 42}))).await.json(),
        json!({"message": "Validation Failed", "errors": [
            {"resource": "PullRequestReviewComment", "field": "in_reply_to", "code": "invalid"}
        ], "documentation_url": DOCS, "status": "422"})
    );
    assert_eq!(
        call(&r, "POST", &format!("{C}/42/replies"), Some("mona"), Some(json!({"body": "x"}))).await.json(),
        error(404, "Parent comment not found")
    );
    assert_eq!(
        call(&r, "POST", &format!("{C}/1/replies"), Some("mona"), Some(json!({"body": "x", "path": "a"}))).await.json()["message"],
        "Invalid request.\n\n\"path\" is not a permitted key."
    );
}

#[tokio::test]
async fn create_access() {
    let (_, r) = setup();
    // Anonymous and readers without access are hidden.
    assert_eq!(call(&r, "POST", C, None, Some(line_comment(2))).await.json(), error(404, "Not Found"));
    let private = "/repositories/11/pulls/3/comments";
    assert_eq!(call(&r, "POST", private, Some("eve"), Some(line_comment(2))).await.status, StatusCode::NOT_FOUND);
    assert_eq!(call(&r, "POST", private, Some("hubot"), Some(line_comment(2))).await.status, StatusCode::CREATED);
    // A token narrows: its user could comment, the token cannot.
    assert_eq!(
        call(&r, "POST", private, Some("fg"), Some(line_comment(2))).await.json(),
        error(403, "Resource not accessible by personal access token")
    );
    // Granular actors need pull requests write.
    assert_eq!(
        call(&r, "POST", C, Some("inst"), Some(line_comment(2))).await.json(),
        error(403, "Resource not accessible by integration")
    );
    assert_eq!(call(&r, "POST", "/repositories/10/pulls/4/comments", Some("mona"), Some(line_comment(2))).await.status, StatusCode::NOT_FOUND);
    assert_eq!(call(&r, "POST", "/repositories/99/pulls/3/comments", Some("mona"), Some(line_comment(2))).await.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn lists_get_and_pagination() {
    let (b, r) = setup();
    for (i, line) in [2, 3, 4].into_iter().enumerate() {
        b.set_now(T0 + i as i64 * 10);
        assert_eq!(call(&r, "POST", C, Some("mona"), Some(line_comment(line))).await.status, StatusCode::CREATED);
    }
    let ids = |v: Value| v.as_array().unwrap().iter().map(|c| c["id"].as_u64().unwrap()).collect::<Vec<_>>();
    assert_eq!(ids(call(&r, "GET", C, None, None).await.json()), vec![1, 2, 3]);
    assert_eq!(ids(call(&r, "GET", "/repositories/10/pulls/comments", None, None).await.json()), vec![1, 2, 3]);
    assert_eq!(ids(call(&r, "GET", &format!("{C}?sort=created&direction=desc"), None, None).await.json()), vec![3, 2, 1]);
    assert_eq!(ids(call(&r, "GET", &format!("{C}?since=2023-11-14T22:13:30Z"), None, None).await.json()), vec![2, 3]);
    let res = call(&r, "GET", "/repositories/10/pulls/comments?per_page=2", None, None).await;
    assert_eq!(ids(res.json()), vec![1, 2]);
    let link = res.headers.get("link").unwrap().to_str().unwrap().to_owned();
    assert!(link.contains("https://api.example.com/repositories/10/pulls/comments?per_page=2&page=2>; rel=\"next\""), "{link}");
    let res = call(&r, "GET", &format!("{C}?since=yesterday"), None, None).await;
    assert_eq!(res.json(), json!({"message": "Time values must be in ISO 8601 format: YYYY-MM-DDTHH:MM:SSZ",
        "documentation_url": "https://docs.example.com/v3/#schema", "status": "422"}));

    let res = call(&r, "GET", "/repositories/10/pulls/comments/2", None, None).await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(res.json()["line"], 3);
    assert_eq!(res.headers.get("last-modified").unwrap(), "Tue, 14 Nov 2023 22:13:30 GMT");
    assert_eq!(call(&r, "GET", "/repositories/10/pulls/comments/9", None, None).await.json(), error(404, "Not Found"));
    assert_eq!(call(&r, "GET", "/repositories/10/pulls/comments/abc", None, None).await.status, StatusCode::NOT_FOUND);

    // The private repository is hidden from anonymous callers.
    call(&r, "POST", "/repositories/11/pulls/3/comments", Some("hubot"), Some(line_comment(2))).await;
    assert_eq!(call(&r, "GET", "/repositories/11/pulls/comments", None, None).await.status, StatusCode::NOT_FOUND);
    assert_eq!(call(&r, "GET", "/repositories/11/pulls/comments/4", Some("eve"), None).await.status, StatusCode::NOT_FOUND);
    assert_eq!(ids(call(&r, "GET", "/repositories/11/pulls/comments", Some("hubot"), None).await.json()), vec![4]);
}

#[tokio::test]
async fn update_and_delete() {
    let (b, r) = setup();
    call(&r, "POST", C, Some("eve"), Some(line_comment(2))).await;
    let one = "/repositories/10/pulls/comments/1";
    b.set_now(T0 + 60);
    // Another reader may not edit; the author and writers may.
    assert_eq!(call(&r, "PATCH", one, Some("hubot"), Some(json!({"body": "x"}))).await.status, StatusCode::NOT_FOUND);
    let res = call(&r, "PATCH", one, Some("eve"), Some(json!({"body": "edited"}))).await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!((res.json()["body"].clone(), res.json()["updated_at"].clone()), (json!("edited"), json!("2023-11-14T22:14:20Z")));
    assert_eq!(call(&r, "POST", one, Some("mona"), Some(json!({"body": "by writer"}))).await.json()["body"], "by writer");
    assert_eq!(
        call(&r, "PATCH", one, Some("mona"), Some(json!({"body": ""}))).await.json(),
        json!({"message": "Validation Failed", "errors": [
            {"resource": "PullRequestReviewComment", "code": "missing_field", "field": "body"}
        ], "documentation_url": DOCS, "status": "422"})
    );
    assert_eq!(call(&r, "PATCH", one, Some("mona"), Some(json!({}))).await.json()["message"], "Invalid request.\n\n\"body\" wasn't supplied.");

    assert_eq!(call(&r, "DELETE", one, Some("hubot"), None).await.status, StatusCode::NOT_FOUND);
    let req = Request::builder().method("DELETE").uri(one).header("authorization", "token eve").body(Body::from("{x")).unwrap();
    assert_eq!(r.clone().oneshot(req).await.unwrap().status(), StatusCode::BAD_REQUEST);
    let res = call(&r, "DELETE", one, Some("eve"), None).await;
    assert_eq!((res.status, res.text.as_str()), (StatusCode::NO_CONTENT, ""));
    assert_eq!(call(&r, "GET", one, None, None).await.status, StatusCode::NOT_FOUND);
    assert!(b.comments.threads().is_empty());

    call(&r, "POST", "/repositories/12/pulls/3/comments", Some("mona"), Some(line_comment(2))).await;
    assert_eq!(
        call(&r, "DELETE", "/repositories/12/pulls/comments/2", Some("mona"), None).await.json(),
        error(403, "Repository was archived so is read-only.")
    );
}

#[tokio::test]
async fn reactions() {
    let (_, r) = setup();
    call(&r, "POST", C, Some("mona"), Some(line_comment(2))).await;
    let rx = "/repositories/10/pulls/comments/1/reactions";
    let res = call(&r, "POST", rx, Some("eve"), Some(json!({"content": "heart"}))).await;
    assert_eq!(res.status, StatusCode::CREATED);
    let v = res.json();
    assert_eq!(v, json!({"id": 1, "node_id": v["node_id"], "user": {"login": "eve", "id": 3}, "content": "heart",
        "created_at": "2023-11-14T22:13:20Z"}));
    assert!(v["node_id"].as_str().unwrap().starts_with("REA_"));
    assert_eq!(call(&r, "POST", rx, Some("eve"), Some(json!({"content": "heart"}))).await.status, StatusCode::OK);
    call(&r, "POST", rx, Some("mona"), Some(json!({"content": "+1"}))).await;
    assert_eq!(
        call(&r, "POST", rx, Some("mona"), Some(json!({"content": "smile"}))).await.json()["message"],
        "Invalid request.\n\nsmile is not a member of [\"+1\", \"-1\", \"laugh\", \"confused\", \"heart\", \"hooray\", \"rocket\", \"eyes\"]."
    );
    assert_eq!(call(&r, "POST", rx, None, Some(json!({"content": "+1"}))).await.json(), error(401, "Requires authentication"));
    assert_eq!(
        call(&r, "POST", "/repositories/10/pulls/comments/9/reactions", Some("eve"), Some(json!({"content": "+1"}))).await.json(),
        error(403, "Insufficient scopes for reacting to this Pull Request Review Comment.")
    );

    let list = call(&r, "GET", rx, None, None).await.json();
    assert_eq!(list.as_array().unwrap().len(), 2);
    assert_eq!(call(&r, "GET", &format!("{rx}?content=%2B1"), None, None).await.json().as_array().unwrap().len(), 1);
    assert_eq!(call(&r, "GET", &format!("{rx}?content=bogus"), None, None).await.json().as_array().unwrap().len(), 2);
    let c = call(&r, "GET", "/repositories/10/pulls/comments/1", None, None).await.json();
    assert_eq!((c["reactions"]["total_count"].clone(), c["reactions"]["heart"].clone(), c["reactions"]["+1"].clone()), (json!(2), json!(1), json!(1)));

    assert_eq!(call(&r, "DELETE", &format!("{rx}/1"), None, None).await.json(), error(401, "Requires authentication"));
    assert_eq!(call(&r, "DELETE", &format!("{rx}/1"), Some("mona"), None).await.json(), error(403, "Must have admin rights to Repository."));
    assert_eq!(call(&r, "DELETE", &format!("{rx}/9"), Some("eve"), None).await.status, StatusCode::NOT_FOUND);
    assert_eq!(call(&r, "DELETE", &format!("{rx}/1"), Some("eve"), Some(json!({"x": 1}))).await.json()["message"], "Invalid request.\n\n\"x\" is not a permitted key.");
    assert_eq!(call(&r, "DELETE", &format!("{rx}/1"), Some("eve"), None).await.status, StatusCode::NO_CONTENT);
    assert_eq!(call(&r, "GET", rx, None, None).await.json().as_array().unwrap().len(), 1);

    // Private repositories stay hidden.
    assert_eq!(call(&r, "GET", "/repositories/11/pulls/comments/1/reactions", None, None).await.status, StatusCode::NOT_FOUND);
    assert_eq!(call(&r, "POST", "/repositories/11/pulls/comments/1/reactions", Some("eve"), Some(json!({"content": "+1"}))).await.status, StatusCode::NOT_FOUND);
}
