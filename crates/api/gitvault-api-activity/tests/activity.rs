use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, Response};
use axum::Router;
use http_body_util::BodyExt;
use serde_json::Value;
use tower::ServiceExt;

use gitvault_activity::event::{ActorRef, EventType, NewEvent, OrgRef, RepoRef};
use gitvault_activity::payload::Payload;
use gitvault_activity::timeline::TimelineKey;
use gitvault_activity::{OrgId, UnixTime, UserId};
use gitvault_api::{ApiConfig, Deps};
use gitvault_api_activity::memory::MemActivity;
use gitvault_api_activity::{routes, OrgInfo, RepoVisibility, UserInfo};
use gitvault_core::auth::{Action, CredentialGrant, CredentialKind, Grant, Principal, RepoFacts};
use gitvault_core::ids::RepoId;
use gitvault_core::memory::{MemDb, MemDirectory, MemGrants, MemHooks, MemProtections, MemReconcile, MemRefs, MemTokens};
use gitvault_core::ports::RepoInfo;

type Api = Deps<MemRefs, MemDb, MemReconcile, MemGrants, MemTokens, MemDirectory, MemProtections, MemHooks>;
type B = MemActivity<Api>;

const MONA: u64 = 1;
const HUBOT: u64 = 2;
const ORG: u64 = 3;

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
    api.authn.insert_principal(
        "inst",
        Principal::Installation { installation_id: 9, bot_id: 99, grant: Grant::new(Kind(CredentialKind::App)) },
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

    let b = Arc::new(MemActivity::new(Arc::new(api)));
    {
        let mut users = b.lookups.users.lock().unwrap();
        users.insert(UserId(MONA), UserInfo { id: UserId(MONA), login: "mona".into(), private_profile: false });
        users.insert(UserId(HUBOT), UserInfo { id: UserId(HUBOT), login: "hubot".into(), private_profile: true });
    }
    b.lookups.orgs.lock().unwrap().insert(OrgId(ORG), OrgInfo { id: OrgId(ORG), login: "octo".into() });
    let mut repos = b.lookups.repos.lock().unwrap();
    repos.insert(repo(10), ("octo".into(), "app".into(), RepoVisibility { public: true, network_id: 10 }));
    repos.insert(repo(11), ("octo".into(), "secret".into(), RepoVisibility { public: false, network_id: 11 }));
    drop(repos);
    let router = routes::<B>().with_state(b.clone());
    (b, router)
}

fn new_event(t: EventType, actor: u64, repo_id: u64, public: bool, team: &[u64]) -> NewEvent {
    let name = if repo_id == 10 { "app" } else { "secret" };
    NewEvent {
        event_type: t,
        actor: ActorRef { id: UserId(actor), login: format!("u{actor}"), display_login: format!("u{actor}") },
        repo: Some(RepoRef { id: repo(repo_id), name: name.into(), owner_login: "octo".into(), network_id: repo_id }),
        org: Some(OrgRef { id: OrgId(ORG), login: "octo".into() }),
        public,
        created_at: UnixTime(1_700_000_000),
        payload: Payload::Watch { action: "started".into() },
        team_members: team.iter().map(|&u| UserId(u)).collect(),
    }
}

async fn get(router: &Router, path: &str, token: Option<&str>, extra: &[(&str, &str)]) -> (Response<Body>, Value) {
    let mut req = Request::get(path);
    if let Some(t) = token {
        req = req.header("authorization", format!("token {t}"));
    }
    for (k, v) in extra {
        req = req.header(*k, *v);
    }
    let res = router.clone().oneshot(req.body(Body::empty()).unwrap()).await.unwrap();
    let (parts, body) = res.into_parts();
    let bytes = body.collect().await.unwrap().to_bytes();
    let v = if bytes.is_empty() { Value::Null } else { serde_json::from_slice(&bytes).unwrap() };
    (Response::from_parts(parts, Body::empty()), v)
}

fn header<'a>(r: &'a Response<Body>, k: &str) -> Option<&'a str> {
    r.headers().get(k).and_then(|v| v.to_str().ok())
}

#[tokio::test]
async fn public_events_body_and_headers() {
    let (b, router) = setup();
    let id = b.store.put(new_event(EventType::Watch, MONA, 10, true, &[]), &[TimelineKey::Public]);
    let (res, body) = get(&router, "/events", None, &[]).await;
    assert_eq!(res.status(), 200);
    assert_eq!(header(&res, "x-poll-interval"), Some("60"));
    assert_eq!(header(&res, "cache-control"), Some("public, max-age=60, s-maxage=60"));
    assert_eq!(header(&res, "last-modified"), Some("Tue, 14 Nov 2023 22:13:20 GMT"));
    let expected = serde_json::json!([{
        "id": id.0.to_string(),
        "type": "WatchEvent",
        "actor": {"id": 1, "login": "u1", "display_login": "u1", "gravatar_id": "",
                  "url": "https://api.example.com/users/u1", "avatar_url": "https://avatars.example.com/u/1?"},
        "repo": {"id": 10, "name": "octo/app", "url": "https://api.example.com/repos/octo/app"},
        "payload": {"action": "started"},
        "public": true,
        "created_at": "2023-11-14T22:13:20Z",
        "org": {"id": 3, "login": "octo", "gravatar_id": "", "url": "https://api.example.com/orgs/octo",
                "avatar_url": "https://avatars.example.com/u/3?"}
    }]);
    assert_eq!(body, expected);

    // Field order follows the legacy hash.
    let raw = router.clone().oneshot(Request::get("/events").body(Body::empty()).unwrap()).await.unwrap();
    let text = String::from_utf8(raw.into_body().collect().await.unwrap().to_bytes().to_vec()).unwrap();
    let order = ["\"id\"", "\"type\"", "\"actor\"", "\"repo\"", "\"payload\"", "\"public\"", "\"created_at\"", "\"org\""];
    let pos: Vec<usize> = order.iter().map(|k| text.find(&format!("}},{k}")).or_else(|| text.find(k)).unwrap()).collect();
    assert!(pos.windows(2).all(|w| w[0] < w[1]), "{text}");

    // ETag round trip.
    let etag = header(&res, "etag").unwrap().to_owned();
    assert!(etag.starts_with('"') && etag.len() == 66);
    let (res, body) = get(&router, "/events", None, &[("if-none-match", &etag)]).await;
    assert_eq!(res.status(), 304);
    assert_eq!(body, Value::Null);
    let (res, _) = get(&router, "/events", None, &[("if-modified-since", "Tue, 14 Nov 2023 22:13:20 GMT")]).await;
    assert_eq!(res.status(), 304);
    let (res, _) = get(&router, "/events", None, &[("if-modified-since", "Tue, 14 Nov 2023 22:13:19 GMT")]).await;
    assert_eq!(res.status(), 200);
}

#[tokio::test]
async fn pagination_cap_and_links() {
    let (b, router) = setup();
    for _ in 0..5 {
        b.store.put(new_event(EventType::Watch, MONA, 10, true, &[]), &[TimelineKey::Public]);
    }
    let (res, body) = get(&router, "/events?per_page=2&page=2", None, &[]).await;
    assert_eq!(body.as_array().unwrap().len(), 2);
    let link = header(&res, "link").unwrap();
    assert!(link.contains("rel=\"next\"") && link.contains("rel=\"last\"") && link.contains("rel=\"prev\""), "{link}");
    assert!(link.starts_with("<https://api.example.com/events?"), "{link}");

    let (res, body) = get(&router, "/events?per_page=100&page=4", None, &[]).await;
    assert_eq!(res.status(), 422);
    assert_eq!(header(&res, "x-poll-interval"), None);
    assert_eq!(
        body,
        serde_json::json!({
            "message": "In order to keep the API fast for everyone, pagination is limited for this resource.",
            "documentation_url": "https://docs.example.com/v3/#pagination",
            "status": "422"
        })
    );
    let (res, _) = get(&router, "/events?per_page=30&page=10", None, &[]).await;
    assert_eq!(res.status(), 200);
}

#[tokio::test]
async fn unavailable_store_is_503() {
    let (b, router) = setup();
    b.store.unavailable.store(true, std::sync::atomic::Ordering::SeqCst);
    let (res, body) = get(&router, "/events", None, &[]).await;
    assert_eq!(res.status(), 503);
    assert_eq!(body, serde_json::json!({}));
    assert_eq!(header(&res, "x-poll-interval"), Some("60"));
}

#[tokio::test]
async fn private_repository_events_need_read_access() {
    let (b, router) = setup();
    b.store.put(new_event(EventType::Push, MONA, 11, false, &[]), &[TimelineKey::Repo(repo(11))]);
    let (res, _) = get(&router, "/repositories/11/events", None, &[]).await;
    assert_eq!(res.status(), 404);
    let (res, _) = get(&router, "/repositories/11/events", Some("hubot"), &[]).await;
    assert_eq!(res.status(), 404);
    let (res, body) = get(&router, "/repositories/11/events", Some("mona"), &[]).await;
    assert_eq!(res.status(), 200);
    assert_eq!(body[0]["public"], false);
    assert_eq!(header(&res, "cache-control"), Some("private, max-age=60, s-maxage=60"));
    assert_eq!(header(&res, "vary"), Some("Accept, Authorization, Cookie, X-GitVault-OTP"));
    let (res, _) = get(&router, "/repositories/999/events", Some("mona"), &[]).await;
    assert_eq!(res.status(), 404);
    let (res, body) = get(&router, "/repositories/11/events/issues", Some("mona"), &[]).await;
    assert_eq!(res.status(), 200);
    assert_eq!(body, serde_json::json!([]));
}

#[tokio::test]
async fn network_events_only_for_public_repositories() {
    let (b, router) = setup();
    b.store.put(new_event(EventType::Watch, MONA, 10, true, &[]), &[TimelineKey::Network(10)]);
    let (res, body) = get(&router, "/networks/octo/app/events", None, &[]).await;
    assert_eq!(res.status(), 200);
    assert_eq!(body.as_array().unwrap().len(), 1);
    let (res, _) = get(&router, "/networks/octo/secret/events", Some("mona"), &[]).await;
    assert_eq!(res.status(), 404);
    let (res, _) = get(&router, "/networks/octo/nope/events", None, &[]).await;
    assert_eq!(res.status(), 404);
}

#[tokio::test]
async fn user_events_private_for_self_public_for_others() {
    let (b, router) = setup();
    b.store.put(new_event(EventType::Push, MONA, 11, false, &[]), &[TimelineKey::Actor(UserId(MONA))]);
    b.store.put(
        new_event(EventType::Push, MONA, 10, true, &[]),
        &[TimelineKey::Actor(UserId(MONA)), TimelineKey::ActorPublic(UserId(MONA))],
    );
    let (_, own) = get(&router, "/user/1/events", Some("mona"), &[]).await;
    assert_eq!(own.as_array().unwrap().len(), 2);
    let (_, other) = get(&router, "/user/1/events", Some("hubot"), &[]).await;
    assert_eq!(other.as_array().unwrap().len(), 1);
    let (_, public) = get(&router, "/user/1/events/public", Some("mona"), &[]).await;
    assert_eq!(public.as_array().unwrap().len(), 1);
    let (res, _) = get(&router, "/user/77/events", None, &[]).await;
    assert_eq!(res.status(), 404);
    let (res, _) = get(&router, "/user/abc/events", None, &[]).await;
    assert_eq!(res.status(), 404);
}

#[tokio::test]
async fn private_profiles_show_nothing_to_others() {
    let (b, router) = setup();
    b.store.put(new_event(EventType::Watch, HUBOT, 10, true, &[]), &[TimelineKey::ActorPublic(UserId(HUBOT))]);
    let (res, body) = get(&router, "/user/2/events/public", Some("mona"), &[]).await;
    assert_eq!(res.status(), 200);
    assert_eq!(body, serde_json::json!([]));
    assert!(header(&res, "link").is_none());
    let (_, own) = get(&router, "/user/2/events/public", Some("hubot"), &[]).await;
    assert_eq!(own.as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn received_events_merge_for_self() {
    let (b, router) = setup();
    b.store.put(new_event(EventType::Push, HUBOT, 11, false, &[]), &[TimelineKey::User(UserId(MONA))]);
    b.store.put(new_event(EventType::Watch, HUBOT, 10, true, &[]), &[TimelineKey::UserPublic(UserId(MONA))]);
    let (_, own) = get(&router, "/user/1/received_events", Some("mona"), &[]).await;
    assert_eq!(own.as_array().unwrap().len(), 2);
    assert_eq!(own[0]["type"], "WatchEvent");
    let (_, other) = get(&router, "/user/1/received_events", None, &[]).await;
    assert_eq!(other.as_array().unwrap().len(), 1);
    let (_, public) = get(&router, "/user/1/received_events/public", Some("mona"), &[]).await;
    assert_eq!(public.as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn org_events_and_dashboard() {
    let (b, router) = setup();
    b.store.put(new_event(EventType::Watch, HUBOT, 10, true, &[]), &[TimelineKey::OrgPublic(OrgId(ORG))]);
    b.store.put(new_event(EventType::Push, HUBOT, 11, false, &[MONA]), &[TimelineKey::OrgAll(OrgId(ORG))]);
    b.store.put(new_event(EventType::Push, HUBOT, 11, false, &[HUBOT]), &[TimelineKey::OrgAll(OrgId(ORG))]);

    let (res, body) = get(&router, "/organizations/3/events", None, &[]).await;
    assert_eq!(res.status(), 200);
    assert_eq!(body.as_array().unwrap().len(), 1);
    let (res, _) = get(&router, "/organizations/4/events", None, &[]).await;
    assert_eq!(res.status(), 404);

    let (res, body) = get(&router, "/user/1/events/orgs/octo", Some("mona"), &[]).await;
    assert_eq!(res.status(), 200);
    // Mona's team event; the other is discarded, and the public watch event
    // is excluded from the fallback.
    assert_eq!(body.as_array().unwrap().len(), 1);
    assert_eq!(body[0]["type"], "PushEvent");

    let (res, _) = get(&router, "/user/1/events/orgs/octo", Some("hubot"), &[]).await;
    assert_eq!(res.status(), 404);
    let (res, body) = get(&router, "/user/1/events/orgs/octo", Some("inst"), &[]).await;
    assert_eq!(res.status(), 403);
    assert_eq!(body["message"], "Resource not accessible by integration");
    let (res, _) = get(&router, "/user/1/events/orgs/nope", Some("mona"), &[]).await;
    assert_eq!(res.status(), 404);
}
