use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, Response};
use axum::Router;
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt;

use gitvault_api::{ApiConfig, Deps};
use gitvault_api_notify::memory::MemNotify;
use gitvault_api_notify::{routes, SummaryInfo};
use gitvault_core::auth::{Action, CredentialGrant, CredentialKind, Principal, RepoFacts};
use gitvault_core::memory::{MemDb, MemDirectory, MemGrants, MemHooks, MemProtections, MemReconcile, MemRefs, MemTokens};
use gitvault_core::ports::RepoInfo;
use gitvault_notify::ports::{EntryStore, SubscriptionStore};
use gitvault_notify::reason::Reason;
use gitvault_notify::subscription::RepositorySubscription;
use gitvault_notify::thread::{EntryState, NotificationEntry, Subject, SummaryId};
use gitvault_notify::{RepoId, ThreadRef, ThreadType, UnixTime, UserId};

type Api = Deps<MemRefs, MemDb, MemReconcile, MemGrants, MemTokens, MemDirectory, MemProtections, MemHooks>;
type B = MemNotify<Api>;

const MONA: u64 = 1;
const HUBOT: u64 = 2;
const T0: i64 = 1_700_000_000;

fn repo(n: u64) -> RepoId {
    RepoId::new(n).unwrap()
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
    api.authn.insert_principal("fg", Principal::with_grant(MONA, Arc::new(Kind(CredentialKind::FineGrainedToken))));
    api.authn.insert_principal(
        "inst",
        Principal::Installation { installation_id: 9, bot_id: 99, grant: gitvault_core::auth::Grant::new(Kind(CredentialKind::App)) },
    );
    for (id, name) in [(10, "app"), (11, "secret")] {
        api.directory.insert(RepoInfo {
            id: repo(id),
            owner_login: "octo".into(),
            name: name.into(),
            default_branch: "main".into(),
            archived: false,
            locked: false,
            merge_queue_enabled: false,
        });
    }
    api.authz.make_public(repo(10));
    api.authz.grant(MONA, Action::ReadRefs, repo(11));

    let b = Arc::new(MemNotify::new(Arc::new(api), T0 + 1000));
    for (id, name) in [(10, "app"), (11, "secret")] {
        b.lookups.repositories.lock().unwrap().insert(
            repo(id),
            format!(r#"{{"id":{id},"name":"{name}","full_name":"octo/{name}","url":"https://api.example.com/repos/octo/{name}"}}"#),
        );
    }
    b.lookups.users.lock().unwrap().insert(UserId(MONA), r#"{"login":"mona","id":1}"#.into());
    b.lookups.users.lock().unwrap().insert(UserId(HUBOT), r#"{"login":"hubot","id":2}"#.into());
    let router = routes::<B>().with_state(b.clone());
    (b, router)
}

fn thread(repo_id: u64, n: u64) -> ThreadRef {
    ThreadRef { repo: repo(repo_id), thread_type: ThreadType::Issue, id: n }
}

/// Summary `id` on issue `id` of `repo_id`, with an entry for `user`.
async fn notify(b: &B, user: u64, id: u64, repo_id: u64, updated: i64, state: EntryState) {
    let t = thread(repo_id, id);
    b.lookups.summaries.lock().unwrap().insert(
        SummaryId(id),
        SummaryInfo { id: SummaryId(id), thread: t.clone(), updated_at: UnixTime(updated) },
    );
    b.lookups.subjects.lock().unwrap().insert(
        t.clone(),
        Subject {
            title: format!("Issue {id}"),
            kind: "Issue".into(),
            url: Some(format!("https://api.example.com/repos/octo/x/issues/{id}")),
            latest_comment_url: None,
        },
    );
    b.entries
        .put_entry(NotificationEntry {
            user: UserId(user),
            summary: SummaryId(id),
            thread: t,
            owner: None,
            author: None,
            reason: Some(Reason::Mention),
            state,
            updated_at: UnixTime(updated),
            last_read_at: None,
        })
        .await
        .unwrap();
}

async fn send(router: &Router, method: &str, uri: &str, token: Option<&str>, body: Option<Value>, extra: &[(&str, &str)]) -> Response<Body> {
    let mut req = Request::builder().method(method).uri(uri);
    if let Some(t) = token {
        req = req.header("authorization", format!("token {t}"));
    }
    for (k, v) in extra {
        req = req.header(*k, *v);
    }
    let body = body.map_or(Body::empty(), |v| Body::from(v.to_string()));
    router.clone().oneshot(req.body(body).unwrap()).await.unwrap()
}

async fn body_text(res: Response<Body>) -> String {
    String::from_utf8(res.into_body().collect().await.unwrap().to_bytes().to_vec()).unwrap()
}

async fn body_json(res: Response<Body>) -> Value {
    serde_json::from_str(&body_text(res).await).unwrap()
}

fn header<'a>(res: &'a Response<Body>, k: &str) -> Option<&'a str> {
    res.headers().get(k).map(|v| v.to_str().unwrap())
}

#[tokio::test]
async fn list_shape_headers_and_order() {
    let (b, r) = setup();
    notify(&b, MONA, 1, 10, T0, EntryState::Unread).await;
    notify(&b, MONA, 2, 11, T0 + 10, EntryState::Unread).await;
    notify(&b, MONA, 3, 10, T0 + 20, EntryState::Read).await;
    notify(&b, HUBOT, 4, 10, T0 + 30, EntryState::Unread).await;

    let res = send(&r, "GET", "/notifications", Some("mona"), None, &[]).await;
    assert_eq!(res.status(), 200);
    assert_eq!(header(&res, "x-poll-interval"), Some("60"));
    assert_eq!(header(&res, "last-modified"), Some("Tue, 14 Nov 2023 22:13:30 GMT"));
    let text = body_text(res).await;
    // Field order of rollup_summary_hash.
    assert!(text.starts_with(r#"[{"id":"2","unread":true,"reason":"mention","updated_at":"2023-11-14T22:13:30Z","last_read_at":null,"subject":{"title":"Issue 2","url":"https://api.example.com/repos/octo/x/issues/2","latest_comment_url":null,"type":"Issue"},"repository":{"id":11,"name":"secret","full_name":"octo/secret","url":"https://api.example.com/repos/octo/secret","notifications_url":"https://api.example.com/repos/octo/secret/notifications{?since,all,participating}","subscription_url":"https://api.example.com/repos/octo/secret/subscription"},"url":"https://api.example.com/notifications/threads/2","subscription_url":"https://api.example.com/notifications/threads/2/subscription"}"#), "{text}");
    let v: Value = serde_json::from_str(&text).unwrap();
    let ids: Vec<&str> = v.as_array().unwrap().iter().map(|n| n["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["2", "1"]);

    let v = body_json(send(&r, "GET", "/notifications?all=true", Some("mona"), None, &[]).await).await;
    assert_eq!(v.as_array().unwrap().len(), 3);
    let v = body_json(send(&r, "GET", "/notifications?all=1&since=2023-11-14T22:13:35Z", Some("mona"), None, &[]).await).await;
    assert_eq!(v[0]["id"], "3");
    assert_eq!(v.as_array().unwrap().len(), 1);
    let v = body_json(send(&r, "GET", "/notifications?all=1&before=2023-11-14T22:13:25Z", Some("mona"), None, &[]).await).await;
    assert_eq!(v.as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn list_hides_unreadable_repositories() {
    let (b, r) = setup();
    notify(&b, HUBOT, 1, 11, T0, EntryState::Unread).await;
    notify(&b, HUBOT, 2, 10, T0, EntryState::Unread).await;
    let v = body_json(send(&r, "GET", "/notifications", Some("hubot"), None, &[]).await).await;
    assert_eq!(v.as_array().unwrap().len(), 1);
    assert_eq!(v[0]["id"], "2");
}

#[tokio::test]
async fn list_pagination_links() {
    let (b, r) = setup();
    for i in 1..=5 {
        notify(&b, MONA, i, 10, T0 + i as i64, EntryState::Unread).await;
    }
    let res = send(&r, "GET", "/notifications?per_page=2&page=2", Some("mona"), None, &[]).await;
    assert_eq!(
        header(&res, "link"),
        Some(r#"<https://api.example.com/notifications?per_page=2&page=1>; rel="prev", <https://api.example.com/notifications?per_page=2&page=3>; rel="next", <https://api.example.com/notifications?per_page=2&page=3>; rel="last", <https://api.example.com/notifications?per_page=2&page=1>; rel="first""#)
    );
    let v = body_json(res).await;
    assert_eq!(v[0]["id"], "3");
    // per_page is capped at 50.
    let v = body_json(send(&r, "GET", "/notifications?per_page=500", Some("mona"), None, &[]).await).await;
    assert_eq!(v.as_array().unwrap().len(), 5);
}

#[tokio::test]
async fn list_errors_and_auth() {
    let (_b, r) = setup();
    let res = send(&r, "GET", "/notifications", None, None, &[]).await;
    assert_eq!(res.status(), 401);
    assert_eq!(body_json(res).await["message"], "Requires authentication");
    let res = send(&r, "GET", "/notifications", Some("fg"), None, &[]).await;
    assert_eq!(res.status(), 403);
    assert_eq!(body_json(res).await["message"], "Resource not accessible by personal access token");
    let res = send(&r, "GET", "/notifications", Some("inst"), None, &[]).await;
    assert_eq!(res.status(), 403);
    assert_eq!(body_json(res).await["message"], "Resource not accessible by integration");
    let res = send(&r, "GET", "/notifications?since=yesterday", Some("mona"), None, &[]).await;
    assert_eq!(res.status(), 422);
    assert_eq!(
        body_json(res).await,
        json!({"message": "The since parameter needs to be in ISO 8601 format: YYYY-MM-DDTHH:MM:SSZ", "documentation_url": "https://docs.example.com/v3/#schema", "status": "422"})
    );
    let res = send(&r, "GET", "/notifications", Some("mona"), None, &[("if-modified-since", "nope")]).await;
    assert_eq!(res.status(), 422);
    assert_eq!(
        body_json(res).await["message"],
        "Unable to parse If-Modified-Since request header. Please make sure value is in an acceptable format."
    );
}

#[tokio::test]
async fn if_modified_since_gives_304_when_nothing_new() {
    let (b, r) = setup();
    notify(&b, MONA, 1, 10, T0, EntryState::Unread).await;
    let res = send(&r, "GET", "/notifications", Some("mona"), None, &[("if-modified-since", "Tue, 14 Nov 2023 22:13:20 GMT")]).await;
    assert_eq!(res.status(), 304);
    assert_eq!(header(&res, "x-poll-interval"), Some("60"));
    let res = send(&r, "GET", "/notifications", Some("mona"), None, &[("if-modified-since", "Tue, 14 Nov 2023 22:13:19 GMT")]).await;
    assert_eq!(res.status(), 200);
}

#[tokio::test]
async fn repo_notifications_and_mark_read() {
    let (b, r) = setup();
    notify(&b, MONA, 1, 10, T0, EntryState::Unread).await;
    notify(&b, MONA, 2, 11, T0, EntryState::Unread).await;
    let v = body_json(send(&r, "GET", "/repositories/11/notifications", Some("mona"), None, &[]).await).await;
    assert_eq!(v.as_array().unwrap().len(), 1);
    // hidden repository: 404
    assert_eq!(send(&r, "GET", "/repositories/11/notifications", Some("hubot"), None, &[]).await.status(), 404);
    assert_eq!(send(&r, "GET", "/repositories/99/notifications", Some("mona"), None, &[]).await.status(), 404);
    assert_eq!(send(&r, "GET", "/repositories/10/notifications", None, None, &[]).await.status(), 404);

    // read: false is a no-op 204
    let res = send(&r, "PUT", "/repositories/11/notifications", Some("mona"), Some(json!({"read": false})), &[]).await;
    assert_eq!(res.status(), 204);
    let res = send(&r, "PUT", "/repositories/11/notifications", Some("mona"), Some(json!({})), &[]).await;
    assert_eq!(res.status(), 205);
    let all = b.entries.all();
    let state = |id| all.iter().find(|e| e.summary == SummaryId(id)).unwrap().state;
    assert_eq!((state(1), state(2)), (EntryState::Unread, EntryState::Read));

    let res = send(&r, "PUT", "/notifications", Some("mona"), Some(json!({"last_read_at": "bogus"})), &[]).await;
    assert_eq!(res.status(), 422);
    assert_eq!(body_json(res).await["message"], "Time values must be in ISO 8601 format: YYYY-MM-DDTHH:MM:SSZ");
    // last_read_at before the entry: nothing changes
    let res = send(&r, "PUT", "/notifications", Some("mona"), Some(json!({"last_read_at": "2023-11-14T22:13:20Z"})), &[]).await;
    assert_eq!(res.status(), 205);
    assert_eq!(b.entries.all().iter().filter(|e| e.state == EntryState::Unread).count(), 1);
    let res = send(&r, "PUT", "/notifications", Some("mona"), None, &[]).await;
    assert_eq!(res.status(), 205);
    assert_eq!(b.entries.all().iter().filter(|e| e.state == EntryState::Unread).count(), 0);
    assert_eq!(send(&r, "PUT", "/notifications", None, None, &[]).await.status(), 401);
}

#[tokio::test]
async fn threads() {
    let (b, r) = setup();
    notify(&b, MONA, 1, 11, T0, EntryState::Unread).await;
    let res = send(&r, "GET", "/notifications/threads/1", Some("mona"), None, &[]).await;
    assert_eq!(res.status(), 200);
    assert_eq!(header(&res, "x-poll-interval"), Some("60"));
    let v = body_json(res).await;
    assert_eq!((v["id"].clone(), v["unread"].clone()), (json!("1"), json!(true)));

    assert_eq!(send(&r, "GET", "/notifications/threads/77", Some("mona"), None, &[]).await.status(), 404);
    assert_eq!(send(&r, "GET", "/notifications/threads/abc", Some("mona"), None, &[]).await.status(), 404);
    let res = send(&r, "GET", "/notifications/threads/1", Some("hubot"), None, &[]).await;
    assert_eq!(res.status(), 403);
    assert_eq!(body_json(res).await["message"], "Must have admin rights to Repository.");
    assert_eq!(send(&r, "GET", "/notifications/threads/1", None, None, &[]).await.status(), 401);

    let res = send(&r, "PATCH", "/notifications/threads/1", Some("mona"), Some(json!({"status": "done"})), &[]).await;
    assert_eq!(res.status(), 404);
    let res = send(&r, "PATCH", "/notifications/threads/1", Some("mona"), None, &[]).await;
    assert_eq!(res.status(), 205);
    let e = &b.entries.all()[0];
    assert_eq!((e.state, e.last_read_at), (EntryState::Read, Some(UnixTime(T0 + 1000))));
    let v = body_json(send(&r, "GET", "/notifications/threads/1", Some("mona"), None, &[]).await).await;
    assert_eq!(v["last_read_at"], "2023-11-14T22:30:00Z");

    let res = send(&r, "DELETE", "/notifications/threads/1", Some("mona"), None, &[]).await;
    assert_eq!(res.status(), 204);
    assert_eq!(b.entries.all()[0].state, EntryState::Done);
    assert_eq!(send(&r, "DELETE", "/notifications/threads/9", Some("mona"), None, &[]).await.status(), 404);

    let res = send(&r, "GET", "/notifications/threads", Some("mona"), None, &[]).await;
    assert_eq!(res.status(), 301);
    assert_eq!(header(&res, "location"), Some("https://api.example.com/notifications"));
}

#[tokio::test]
async fn thread_subscriptions() {
    let (b, r) = setup();
    notify(&b, MONA, 1, 11, T0, EntryState::Unread).await;
    assert_eq!(send(&r, "GET", "/notifications/threads/1/subscription", Some("mona"), None, &[]).await.status(), 404);

    let res = send(&r, "PUT", "/notifications/threads/1/subscription", Some("mona"), Some(json!({"ignored": true, "subscribed": true})), &[]).await;
    assert_eq!(res.status(), 422);
    assert_eq!(
        body_text(res).await,
        r#"{"message":"Validation Failed","errors":[{"resource":"Subscription","field":"subscribed","code":"invalid"}],"documentation_url":"https://docs.example.com/rest","status":"422"}"#
    );

    let res = send(&r, "PUT", "/notifications/threads/1/subscription", Some("mona"), Some(json!({"subscribed": true})), &[]).await;
    assert_eq!(res.status(), 200);
    assert_eq!(
        body_text(res).await,
        r#"{"subscribed":true,"ignored":false,"reason":"manual","created_at":"2023-11-14T22:30:00Z","url":"https://api.example.com/notifications/threads/1/subscription","thread_url":"https://api.example.com/notifications/threads/1"}"#
    );
    let v = body_json(send(&r, "GET", "/notifications/threads/1/subscription", Some("mona"), None, &[]).await).await;
    assert_eq!(v["subscribed"], true);

    // Not watching the repository: ignoring removes the subscription.
    let v = body_json(send(&r, "PUT", "/notifications/threads/1/subscription", Some("mona"), Some(json!({"ignored": true})), &[]).await).await;
    assert_eq!((v["subscribed"].clone(), v["ignored"].clone(), v["created_at"].clone()), (json!(false), json!(false), Value::Null));

    // Watching: ignoring inserts an ignore row.
    b.subscriptions
        .put_repository_subscription(UserId(MONA), repo(11), RepositorySubscription { subscribed: true, created_at: Some(UnixTime(T0)), ..Default::default() })
        .await
        .unwrap();
    let v = body_json(send(&r, "PUT", "/notifications/threads/1/subscription", Some("mona"), Some(json!({"ignored": true})), &[]).await).await;
    assert_eq!((v["subscribed"].clone(), v["ignored"].clone()), (json!(false), json!(true)));

    let res = send(&r, "DELETE", "/notifications/threads/1/subscription", Some("hubot"), None, &[]).await;
    assert_eq!(res.status(), 403);
    let res = send(&r, "DELETE", "/notifications/threads/1/subscription", Some("mona"), None, &[]).await;
    assert_eq!(res.status(), 204);
    assert_eq!(send(&r, "PUT", "/notifications/threads/5/subscription", Some("mona"), None, &[]).await.status(), 404);
}

#[tokio::test]
async fn repository_subscriptions_and_watchers() {
    let (b, r) = setup();
    assert_eq!(send(&r, "GET", "/repositories/11/subscription", Some("mona"), None, &[]).await.status(), 404);
    assert_eq!(send(&r, "PUT", "/repositories/11/subscription", Some("hubot"), Some(json!({"subscribed": true})), &[]).await.status(), 404);
    let res = send(&r, "PUT", "/repositories/11/subscription", Some("mona"), Some(json!({"subscribed": true, "ignored": true})), &[]).await;
    assert_eq!(res.status(), 422);

    let res = send(&r, "PUT", "/repositories/11/subscription", Some("mona"), Some(json!({"subscribed": true})), &[]).await;
    assert_eq!(res.status(), 200);
    assert_eq!(
        body_text(res).await,
        r#"{"subscribed":true,"ignored":false,"reason":null,"created_at":"2023-11-14T22:30:00Z","url":"https://api.example.com/repos/octo/secret/subscription","repository_url":"https://api.example.com/repos/octo/secret"}"#
    );
    b.set_now(T0 + 2000);
    let v = body_json(send(&r, "PUT", "/repositories/11/subscription", Some("mona"), Some(json!({"ignored": true})), &[]).await).await;
    assert_eq!((v["subscribed"].clone(), v["ignored"].clone(), v["created_at"].clone()), (json!(false), json!(true), json!("2023-11-14T22:30:00Z")));
    let v = body_json(send(&r, "GET", "/repositories/11/subscription", Some("mona"), None, &[]).await).await;
    assert_eq!(v["ignored"], true);

    // watchers: hubot watches the public repository, mona ignores secret.
    send(&r, "PUT", "/repositories/10/subscription", Some("hubot"), None, &[]).await;
    send(&r, "PUT", "/repositories/10/subscription", Some("mona"), None, &[]).await;
    let res = send(&r, "GET", "/repositories/10/subscribers?per_page=1", None, None, &[]).await;
    assert_eq!(res.status(), 200);
    assert_eq!(
        header(&res, "link"),
        Some(r#"<https://api.example.com/repositories/10/subscribers?per_page=1&page=2>; rel="next", <https://api.example.com/repositories/10/subscribers?per_page=1&page=2>; rel="last""#)
    );
    assert_eq!(body_text(res).await, r#"[{"login":"mona","id":1}]"#);
    let v = body_json(send(&r, "GET", "/repositories/11/subscribers", Some("mona"), None, &[]).await).await;
    assert_eq!(v, json!([]));
    assert_eq!(send(&r, "GET", "/repositories/11/subscribers", Some("hubot"), None, &[]).await.status(), 404);

    let res = send(&r, "DELETE", "/repositories/11/subscription", Some("mona"), None, &[]).await;
    assert_eq!(res.status(), 204);
    assert_eq!(send(&r, "GET", "/repositories/11/subscription", Some("mona"), None, &[]).await.status(), 404);
}
