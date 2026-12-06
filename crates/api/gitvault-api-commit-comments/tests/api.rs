//! Oneshot tests of the commit comment endpoints against the in-memory backend.

use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt;

use gitvault_api::{ApiConfig, Deps};
use gitvault_api_commit_comments::memory::MemCommitCommentsBackend;
use gitvault_api_commit_comments::routes;
use gitvault_commit_comments::model::{CommitComment, CommitCommentId, ContentDenial, WriteFacts};
use gitvault_commit_comments::reaction::{CommitCommentReaction, Emotion, ReactionId};
use gitvault_core::auth::{Action, CredentialAuthorizer, CredentialGrant, CredentialKind, Grant, Principal, RepoFacts};
use gitvault_core::ids::RepoId;
use gitvault_core::memory::{MemDb, MemDirectory, MemGrants, MemHooks, MemProtections, MemReconcile, MemRefs, MemRepoFacts, MemTokens};
use gitvault_core::ports::RepoInfo;
use gitvault_timeline::association::AuthorAssociation;
use gitvault_timeline::ids::UserId;

type Authz = CredentialAuthorizer<MemGrants, MemRepoFacts>;
type Api = Deps<MemRefs, MemDb, MemReconcile, Authz, MemTokens, MemDirectory, MemProtections, MemHooks>;
type B = MemCommitCommentsBackend<Api>;

const MONA: u64 = 1; // author, writer on app
const HUBOT: u64 = 2; // reader
const ADMIN: u64 = 3;
const T0: i64 = 1_700_000_000;
const SHA: &str = "6dcb09b5b57875f334f61aebed695e2e4193db5e";
const DOCS: &str = "https://docs.example.com/rest";

fn repo(n: u64) -> RepoId {
    RepoId::new(n).unwrap()
}

#[derive(Debug)]
struct Perm(CredentialKind, Vec<Action>);
impl CredentialGrant for Perm {
    fn kind(&self) -> CredentialKind {
        self.0
    }
    fn permits(&self, a: Action, _: &RepoFacts) -> bool {
        self.1.contains(&a)
    }
}

fn setup() -> (Arc<B>, Router) {
    let api = Api {
        refs: MemRefs::default(),
        tx: MemDb::default(),
        reconcile: MemReconcile::default(),
        authz: CredentialAuthorizer::new(MemGrants::default(), MemRepoFacts::default()),
        authn: MemTokens::default(),
        directory: MemDirectory::default(),
        protections: MemProtections::default(),
        hooks: MemHooks::default(),
        rulesets: Default::default(),
        config: ApiConfig { api_base: "https://api.example.com".into(), docs_base: "https://docs.example.com".into() },
    };
    api.authn.insert("mona", MONA);
    api.authn.insert("hubot", HUBOT);
    api.authn.insert("admin", ADMIN);
    api.authn.insert_principal("noscope", Principal::with_grant(HUBOT, Arc::new(Perm(CredentialKind::PersonalAccessToken, vec![]))));
    api.authn.insert_principal(
        "inst",
        Principal::Installation {
            installation_id: 9,
            bot_id: 99,
            grant: Grant::new(Perm(CredentialKind::App, vec![Action::ReadRefs])),
        },
    );
    for (id, name, public, archived) in [(10, "app", true, false), (11, "secret", false, false), (12, "old", true, true)] {
        api.directory.insert(RepoInfo {
            id: repo(id),
            owner_login: "octo".into(),
            name: name.into(),
            default_branch: "main".into(),
            archived,
            locked: false,
            merge_queue_enabled: false,
        });
        api.authz.facts.insert(RepoFacts { id: repo(id), public, owner_id: 50, owner_is_org: true });
        if public {
            api.authz.users.make_public(repo(id));
        }
        api.authz.users.grant(ADMIN, Action::AdminRepo, repo(id));
    }
    api.authz.users.grant(MONA, Action::WriteRef, repo(10));
    api.authz.users.grant(HUBOT, Action::ReadRefs, repo(11));

    let b = Arc::new(MemCommitCommentsBackend::new(Arc::new(api), T0 + 100));
    for (id, login) in [(MONA, "mona"), (HUBOT, "hubot"), (ADMIN, "admin"), (99, "bot")] {
        b.lookups.users.lock().unwrap().insert(UserId(id), format!(r#"{{"login":"{login}","id":{id}}}"#));
    }
    b.lookups.associations.lock().unwrap().insert(UserId(MONA), AuthorAssociation::Collaborator);
    b.commits.insert(repo(10), "main", SHA);
    b.commits.insert(repo(10), SHA, SHA);
    b.commits.insert(repo(11), "main", SHA);
    b.commits.insert(repo(12), "main", SHA);
    let router = routes::<B>().with_state(b.clone());
    (b, router)
}

fn comment(id: u64, repo_id: u64, user: u64) -> CommitComment {
    CommitComment {
        id: CommitCommentId(id),
        repo: repo(repo_id),
        user: Some(UserId(user)),
        commit_id: SHA.into(),
        body: format!("comment {id}"),
        path: None,
        position: None,
        line: None,
        created_at: T0,
        updated_at: T0,
        user_hidden: false,
    }
}

struct Res {
    status: StatusCode,
    headers: axum::http::HeaderMap,
    body: Value,
    raw: String,
}

async fn call(r: &Router, method: &str, uri: &str, token: Option<&str>, body: Option<&str>) -> Res {
    let mut req = Request::builder().method(method).uri(uri);
    if let Some(t) = token {
        req = req.header("authorization", format!("token {t}"));
    }
    let req = req.body(Body::from(body.unwrap_or("").to_owned())).unwrap();
    let res = r.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let headers = res.headers().clone();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let raw = String::from_utf8(bytes.to_vec()).unwrap();
    let body = serde_json::from_str(&raw).unwrap_or(Value::Null);
    Res { status, headers, body, raw }
}

fn error(status: u16, message: &str) -> Value {
    json!({"message": message, "documentation_url": DOCS, "status": status.to_string()})
}

#[tokio::test]
async fn get_renders_commit_comment_hash_in_legacy_order() {
    let (b, r) = setup();
    let mut c = comment(7, 10, MONA);
    c.path = Some("lib/a.rb".into());
    c.position = Some(4);
    c.line = Some(12);
    b.comments.put(c);
    b.comments.put_reaction(CommitCommentReaction {
        id: ReactionId(1),
        comment: CommitCommentId(7),
        user: UserId(HUBOT),
        emotion: Emotion::Heart,
        created_at: T0,
        user_hidden: false,
    });
    let res = call(&r, "GET", "/repositories/10/comments/7", None, None).await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(res.headers["last-modified"], "Tue, 14 Nov 2023 22:13:20 GMT");
    let expected = concat!(
        r#"{"url":"https://api.example.com/repos/octo/app/comments/7","#,
        r#""html_url":"https://example.com/octo/app/commit/6dcb09b5b57875f334f61aebed695e2e4193db5e#r7","#,
        r#""id":7,"node_id":"CC_kwAKBw","user":{"login":"mona","id":1},"position":4,"line":12,"path":"lib/a.rb","#,
        r#""commit_id":"6dcb09b5b57875f334f61aebed695e2e4193db5e","created_at":"2023-11-14T22:13:20Z","#,
        r#""updated_at":"2023-11-14T22:13:20Z","body":"comment 7","author_association":"COLLABORATOR","#,
        r#""reactions":{"url":"https://api.example.com/repos/octo/app/comments/7/reactions","total_count":1,"#,
        r#""+1":0,"-1":0,"laugh":0,"hooray":0,"confused":0,"heart":1,"rocket":0,"eyes":0}}"#
    );
    assert_eq!(res.raw, expected);
}

#[tokio::test]
async fn reads_hide_private_repositories_missing_and_spammy_comments() {
    let (b, r) = setup();
    b.comments.put(comment(1, 11, HUBOT));
    let mut spam = comment(2, 10, HUBOT);
    spam.user_hidden = true;
    b.comments.put(spam);
    b.comments.put(comment(3, 10, MONA));

    assert_eq!(call(&r, "GET", "/repositories/11/comments/1", None, None).await.body, error(404, "Not Found"));
    assert_eq!(call(&r, "GET", "/repositories/11/comments/1", Some("hubot"), None).await.status, StatusCode::OK);
    assert_eq!(call(&r, "GET", "/repositories/11/comments", Some("mona"), None).await.status, StatusCode::NOT_FOUND);
    // A comment of another repository is not found here.
    assert_eq!(call(&r, "GET", "/repositories/10/comments/1", Some("admin"), None).await.status, StatusCode::NOT_FOUND);
    assert_eq!(call(&r, "GET", "/repositories/99/comments", None, None).await.status, StatusCode::NOT_FOUND);
    // Spammy comments are visible to their author only.
    assert_eq!(call(&r, "GET", "/repositories/10/comments/2", Some("mona"), None).await.status, StatusCode::NOT_FOUND);
    assert_eq!(call(&r, "GET", "/repositories/10/comments/2", Some("hubot"), None).await.status, StatusCode::OK);
    let ids = |v: &Value| v.as_array().unwrap().iter().map(|c| c["id"].as_u64().unwrap()).collect::<Vec<_>>();
    assert_eq!(ids(&call(&r, "GET", "/repositories/10/comments", None, None).await.body), vec![3]);
    assert_eq!(ids(&call(&r, "GET", "/repositories/10/comments", Some("hubot"), None).await.body), vec![2, 3]);
    // `int_id_param!` reads leading digits.
    assert_eq!(call(&r, "GET", "/repositories/10/comments/3abc", None, None).await.status, StatusCode::OK);
}

#[tokio::test]
async fn lists_paginate_and_filter_by_commit() {
    let (b, r) = setup();
    for i in 1..=3 {
        b.comments.put(comment(i, 10, MONA));
    }
    let mut other = comment(4, 10, MONA);
    other.commit_id = "b".repeat(40);
    b.comments.put(other);
    let res = call(&r, "GET", "/repositories/10/comments?per_page=2&page=2", None, None).await;
    assert_eq!(res.body.as_array().unwrap().len(), 2);
    let link = res.headers["link"].to_str().unwrap();
    assert!(link.contains(r#"<https://api.example.com/repositories/10/comments?per_page=2&page=1>; rel="prev""#), "{link}");

    let res = call(&r, "GET", &format!("/repositories/10/commits/{SHA}/comments"), None, None).await;
    assert_eq!(res.body.as_array().unwrap().len(), 3);
    let res = call(&r, "GET", "/repositories/10/commits/main/comments", None, None).await;
    assert_eq!(res.body.as_array().unwrap().len(), 3);
    // Any 40 alphanumerics are taken as given.
    let res = call(&r, "GET", &format!("/repositories/10/commits/{}/comments", "z".repeat(40)), None, None).await;
    assert_eq!(res.body, json!([]));
    let res = call(&r, "GET", "/repositories/10/commits/nope/comments", None, None).await;
    assert_eq!(res.body, error(422, "No commit found for SHA: nope"));
}

#[tokio::test]
async fn create_on_commit() {
    let (b, r) = setup();
    let body = r#"{"body":"Nice","path":"a.rb","position":"3","line":9,"commit_id":"ignored"}"#;
    let res = call(&r, "POST", "/repositories/10/commits/main/comments", Some("hubot"), Some(body)).await;
    assert_eq!(res.status, StatusCode::CREATED);
    assert_eq!(res.body["commit_id"], SHA);
    assert_eq!((res.body["path"].clone(), res.body["position"].clone(), res.body["line"].clone()), (json!("a.rb"), json!(3), json!(9)));
    assert_eq!(res.body["created_at"], "2023-11-14T22:15:00Z");
    assert_eq!(res.body["html_url"], format!("https://example.com/octo/app/commit/{SHA}#r1"));

    // Without a path, line and position are dropped.
    let res = call(&r, "POST", "/repositories/10/commits/main/comments", Some("hubot"), Some(r#"{"body":"x","position":2}"#)).await;
    assert_eq!((res.body["position"].clone(), res.body["line"].clone()), (Value::Null, Value::Null));
    assert_eq!(res.body["html_url"], format!("https://example.com/octo/app/commit/{SHA}#commitcomment-2"));

    // Anonymous callers and readers of nothing get 404.
    assert_eq!(call(&r, "POST", "/repositories/10/commits/main/comments", None, Some(body)).await.status, StatusCode::NOT_FOUND);
    assert_eq!(call(&r, "POST", "/repositories/11/commits/main/comments", Some("mona"), Some(body)).await.status, StatusCode::NOT_FOUND);
    // Unknown commit: 422 before the body is read.
    assert_eq!(
        call(&r, "POST", "/repositories/10/commits/nope/comments", Some("hubot"), Some("{")).await.body,
        error(422, "No commit found for SHA: nope")
    );
    // Schema, then model validation.
    assert_eq!(call(&r, "POST", "/repositories/10/commits/main/comments", Some("hubot"), Some("{")).await.body, error(400, "Problems parsing JSON"));
    assert_eq!(
        call(&r, "POST", "/repositories/10/commits/main/comments", Some("hubot"), Some("{}")).await.body,
        error(422, "Invalid request.\n\n\"body\" wasn't supplied.")
    );
    assert_eq!(
        call(&r, "POST", "/repositories/10/commits/main/comments", Some("hubot"), Some(r#"{"body":5}"#)).await.body,
        error(422, "Invalid request.\n\nFor 'properties/body', 5 is not a string.")
    );
    let res = call(&r, "POST", "/repositories/10/commits/main/comments", Some("hubot"), Some(r#"{"body":" ","path":"a","position":"x"}"#)).await;
    assert_eq!(
        res.body,
        json!({"message": "Validation Failed", "errors": [
            {"resource": "CommitComment", "code": "missing_field", "field": "body"},
            {"resource": "CommitComment", "code": "custom", "field": "position", "message": "position is not a number"},
        ], "documentation_url": DOCS, "status": "422"})
    );
    // Facts from other domains surface as model errors.
    *b.lookups.facts.lock().unwrap() = WriteFacts { commit_locked_for_actor: true, author_blocked: true, ..WriteFacts::default() };
    let res = call(&r, "POST", "/repositories/10/commits/main/comments", Some("hubot"), Some(r#"{"body":"x"}"#)).await;
    assert_eq!(
        res.body["errors"],
        json!([
            {"resource": "CommitComment", "code": "custom", "field": "commit_id", "message": "commit_id has been locked"},
            {"resource": "CommitComment", "code": "custom", "field": "user", "message": "user is blocked"},
        ])
    );
}

#[tokio::test]
async fn deprecated_create_takes_commit_id_from_the_body() {
    let (_, r) = setup();
    let res = call(&r, "POST", "/repositories/10/comments", Some("hubot"), Some(r#"{"body":"x","commit_id":"abc"}"#)).await;
    assert_eq!(res.status, StatusCode::CREATED);
    assert_eq!(res.body["commit_id"], "abc");
    let res = call(&r, "POST", "/repositories/10/comments", Some("hubot"), Some(r#"{"body":"x"}"#)).await;
    assert_eq!(res.body["errors"], json!([{"resource": "CommitComment", "code": "missing_field", "field": "commit_id"}]));
}

#[tokio::test]
async fn content_authorization() {
    let (b, r) = setup();
    b.comments.put(comment(1, 12, ADMIN));
    let res = call(&r, "POST", "/repositories/12/commits/main/comments", Some("hubot"), Some(r#"{"body":"x"}"#)).await;
    assert_eq!(res.body, error(403, "Repository was archived so is read-only."));
    let res = call(&r, "DELETE", "/repositories/12/comments/1", Some("admin"), None).await;
    assert_eq!(res.body, error(403, "Repository was archived so is read-only."));
    b.lookups.unverified.lock().unwrap().insert(UserId(HUBOT));
    let res = call(&r, "POST", "/repositories/10/commits/main/comments", Some("hubot"), Some(r#"{"body":"x"}"#)).await;
    assert_eq!(
        res.body,
        json!({"message": "At least one email address must be verified to do that.",
               "documentation_url": "https://docs.gitvault.com/articles/adding-an-email-address-to-your-gitvault-account",
               "status": "403"})
    );
    let _ = ContentDenial::RepoLocked;
}

#[tokio::test]
async fn update_and_delete_access() {
    let (b, r) = setup();
    b.comments.put(comment(1, 10, HUBOT));
    b.set_now(T0 + 500);
    // The author, a writer and an admin may edit; another reader may not.
    let res = call(&r, "PATCH", "/repositories/10/comments/1", Some("hubot"), Some(r#"{"body":"edited"}"#)).await;
    assert_eq!((res.status, res.body["body"].clone()), (StatusCode::OK, json!("edited")));
    assert_eq!(res.body["updated_at"], "2023-11-14T22:21:40Z");
    let res = call(&r, "POST", "/repositories/10/comments/1", Some("mona"), Some(r#"{"body":"by writer"}"#)).await;
    assert_eq!(res.status, StatusCode::OK);
    b.comments.put(comment(2, 10, MONA));
    assert_eq!(call(&r, "PATCH", "/repositories/10/comments/2", Some("hubot"), Some(r#"{"body":"x"}"#)).await.body, error(404, "Not Found"));
    assert_eq!(call(&r, "PATCH", "/repositories/10/comments/2", None, Some(r#"{"body":"x"}"#)).await.status, StatusCode::NOT_FOUND);
    assert_eq!(
        call(&r, "PATCH", "/repositories/10/comments/2", Some("mona"), Some("{}")).await.body,
        error(422, "Invalid request.\n\n\"body\" wasn't supplied.")
    );
    let res = call(&r, "PATCH", "/repositories/10/comments/2", Some("mona"), Some(r#"{"body":""}"#)).await;
    assert_eq!(res.body["errors"], json!([{"resource": "CommitComment", "code": "missing_field", "field": "body"}]));

    // Behind the flag, writers who are not the author get a bare 403.
    let mut s = b.settings.clone();
    s.restrict_editing_to_authors = true;
    let b2 = Arc::new(MemCommitCommentsBackend { settings: s, ..MemCommitCommentsBackend::new(b.api.clone(), T0) });
    b2.comments.put(comment(1, 10, HUBOT));
    let r2 = routes::<B>().with_state(b2.clone());
    assert_eq!(call(&r2, "PATCH", "/repositories/10/comments/1", Some("mona"), Some(r#"{"body":"x"}"#)).await.body, error(403, "Rate Limit Exceeded"));
    assert_eq!(call(&r2, "PATCH", "/repositories/10/comments/1", Some("admin"), Some(r#"{"body":"x"}"#)).await.status, StatusCode::OK);

    // Delete: invalid JSON first, then access.
    assert_eq!(call(&r, "DELETE", "/repositories/10/comments/2", Some("mona"), Some("{")).await.status, StatusCode::BAD_REQUEST);
    assert_eq!(call(&r, "DELETE", "/repositories/10/comments/2", Some("hubot"), None).await.status, StatusCode::NOT_FOUND);
    let res = call(&r, "DELETE", "/repositories/10/comments/2", Some("mona"), Some(r#"{"anything":1}"#)).await;
    assert_eq!((res.status, res.raw.as_str()), (StatusCode::NO_CONTENT, ""));
    assert!(b.comments.comment(CommitCommentId(2)).is_none());
    assert_eq!(call(&r, "DELETE", "/repositories/10/comments/2", Some("mona"), None).await.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn reactions_list_create_delete() {
    let (b, r) = setup();
    b.comments.put(comment(1, 10, MONA));
    b.comments.put(comment(2, 11, HUBOT));
    let uri = "/repositories/10/comments/1/reactions";

    let res = call(&r, "POST", uri, Some("hubot"), Some(r#"{"content":"heart"}"#)).await;
    assert_eq!(res.status, StatusCode::CREATED);
    assert_eq!(
        res.raw,
        r#"{"id":1,"node_id":"REA_lAAKAQE","user":{"login":"hubot","id":2},"content":"heart","created_at":"2023-11-14T22:15:00Z"}"#
    );
    assert_eq!(call(&r, "POST", uri, Some("hubot"), Some(r#"{"content":"heart"}"#)).await.status, StatusCode::OK);
    assert_eq!(call(&r, "POST", uri, Some("mona"), Some(r#"{"content":"+1"}"#)).await.status, StatusCode::CREATED);
    assert_eq!(
        call(&r, "POST", uri, Some("mona"), Some(r#"{"content":"smile"}"#)).await.body,
        error(422, "Invalid request.\n\nsmile is not a member of [\"+1\", \"-1\", \"laugh\", \"confused\", \"heart\", \"hooray\", \"rocket\", \"eyes\"].")
    );
    assert_eq!(call(&r, "POST", uri, Some("mona"), Some("{}")).await.body, error(422, "Invalid request.\n\n\"content\" wasn't supplied."));

    // Public repository: anonymous is challenged, a narrowed credential is
    // forbidden, even for a missing comment.
    assert_eq!(call(&r, "POST", uri, None, Some(r#"{"content":"heart"}"#)).await.body, error(401, "Requires authentication"));
    assert_eq!(
        call(&r, "POST", uri, Some("noscope"), Some(r#"{"content":"heart"}"#)).await.body,
        error(403, "Insufficient scopes for reacting to this Commit Comment.")
    );
    assert_eq!(
        call(&r, "POST", "/repositories/10/comments/9/reactions", Some("hubot"), Some(r#"{"content":"heart"}"#)).await.body,
        error(403, "Insufficient scopes for reacting to this Commit Comment.")
    );
    // Private repository: hidden.
    assert_eq!(call(&r, "POST", "/repositories/11/comments/2/reactions", Some("mona"), Some(r#"{"content":"heart"}"#)).await.body, error(404, "Not Found"));
    assert_eq!(call(&r, "POST", "/repositories/11/comments/2/reactions", None, Some(r#"{"content":"heart"}"#)).await.status, StatusCode::NOT_FOUND);

    // List, filter, and the rollup on the comment.
    let res = call(&r, "GET", uri, None, None).await;
    assert_eq!(res.body.as_array().unwrap().iter().map(|x| x["content"].clone()).collect::<Vec<_>>(), vec![json!("heart"), json!("+1")]);
    let res = call(&r, "GET", &format!("{uri}?content=%2B1"), None, None).await;
    assert_eq!(res.body.as_array().unwrap().len(), 1);
    let res = call(&r, "GET", &format!("{uri}?content=bogus"), None, None).await;
    assert_eq!(res.body.as_array().unwrap().len(), 2);
    let res = call(&r, "GET", "/repositories/10/comments/1", None, None).await;
    assert_eq!(res.body["reactions"]["total_count"], 2);
    assert_eq!(call(&r, "GET", "/repositories/11/comments/2/reactions", None, None).await.status, StatusCode::NOT_FOUND);

    // Delete: users only their own (403 with the default forbid message);
    // anonymous is challenged; unknown ids are 404.
    let del = "/repositories/10/comments/1/reactions/1";
    assert_eq!(call(&r, "DELETE", del, Some("mona"), None).await.body, error(403, "Must have admin rights to Repository."));
    assert_eq!(call(&r, "DELETE", del, None, None).await.body, error(401, "Requires authentication"));
    assert_eq!(call(&r, "DELETE", "/repositories/10/comments/1/reactions/77", Some("hubot"), None).await.status, StatusCode::NOT_FOUND);
    assert_eq!(call(&r, "DELETE", "/repositories/10/comments/5/reactions/1", Some("hubot"), None).await.status, StatusCode::NOT_FOUND);
    assert_eq!(
        call(&r, "DELETE", del, Some("hubot"), Some(r#"{"x":1}"#)).await.body,
        error(422, "Invalid request.\n\n\"x\" is not a permitted key.")
    );
    assert_eq!(call(&r, "DELETE", del, Some("hubot"), None).await.status, StatusCode::NO_CONTENT);
    assert_eq!(b.comments.reaction_count(), 1);
    // An installation may delete any reaction, but unreact is keyed on the
    // acting bot, so the reaction stays (legacy behaviour).
    let res = call(&r, "DELETE", "/repositories/10/comments/1/reactions/2", Some("inst"), None).await;
    assert_eq!(res.status, StatusCode::NO_CONTENT);
    assert_eq!(b.comments.reaction_count(), 1);
    // A caller without access to a private repository is forbidden, not hidden.
    b.comments.put_reaction(CommitCommentReaction {
        id: ReactionId(50),
        comment: CommitCommentId(2),
        user: UserId(HUBOT),
        emotion: Emotion::Eyes,
        created_at: T0,
        user_hidden: false,
    });
    assert_eq!(
        call(&r, "DELETE", "/repositories/11/comments/2/reactions/50", Some("mona"), None).await.body,
        error(403, "Must have admin rights to Repository.")
    );
}

#[tokio::test]
async fn per_commit_routes_take_refs_with_slashes() {
    let (b, r) = setup();
    b.commits.insert(repo(10), "feature/x", SHA);
    b.comments.put(comment(1, 10, MONA));
    let res = call(&r, "GET", "/repositories/10/commits/feature/x/comments", None, None).await;
    assert_eq!(res.body.as_array().unwrap().len(), 1);
    let res = call(&r, "POST", "/repositories/10/commits/feature/x/comments", Some("hubot"), Some(r#"{"body":"x"}"#)).await;
    assert_eq!((res.status, res.body["commit_id"].clone()), (StatusCode::CREATED, json!(SHA)));
    // Other paths under commits/ belong to the commit endpoints.
    assert_eq!(call(&r, "GET", "/repositories/10/commits/main", None, None).await.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn mountable_routes_merge_with_the_commit_catch_all() {
    let (b, _) = setup();
    b.comments.put(comment(1, 10, MONA));
    let catch_all: Router<Arc<B>> = Router::new().route(
        "/repositories/{id}/commits/{*commit_ref}",
        axum::routing::get(|| async { "commit" }),
    );
    let merged = gitvault_api_commit_comments::routes_beside_git_objects::<B>().merge(catch_all).with_state(b.clone());
    assert_eq!(call(&merged, "GET", "/repositories/10/commits/a/b", None, None).await.raw, "commit");
    let res = call(&merged, "POST", "/repositories/10/commits/main/comments", Some("hubot"), Some(r#"{"body":"x"}"#)).await;
    assert_eq!(res.status, StatusCode::CREATED);
    assert_eq!(call(&merged, "GET", "/repositories/10/comments/1", None, None).await.status, StatusCode::OK);
}
