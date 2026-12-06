//! Consumer and reader tests over the in-memory adapters.

use gitvault_core::outbox::{EventId as OutboxId, IssueAction, OutboxEnvelope, OutboxPayload, OutboxRecord, UnixMillis};
use gitvault_core::{Oid, RefName};

use crate::consumer::{ActivityHandler, Outcome};
use crate::event::{ActorRef, EventType, NewEvent, OrgRef, RepoRef};
use crate::filters::{Viewer, ViewerKind};
use crate::json::Json;
use crate::memory::{MemDirectory, MemEventStore, MemFacts};
use crate::payload::Payload;
use crate::ports::{CommitFacts, IssueFacts, PullFacts, PushCommits, RepoFacts};
use crate::reader::visible_events;
use crate::timeline::TimelineKey;
use crate::{EventId, OrgId, RepoId, UnixTime, UserId};

const ZERO: &str = "0000000000000000000000000000000000000000";
const A: &str = "1111111111111111111111111111111111111111";
const B: &str = "2222222222222222222222222222222222222222";

fn repo_id(n: u64) -> RepoId {
    RepoId::new(n).unwrap()
}

fn handler(public: bool, org: bool) -> ActivityHandler<MemEventStore, MemDirectory> {
    let d = MemDirectory::default();
    d.add_user(1, "mona");
    d.add_user(2, "hubot");
    d.add_user(3, "octo");
    d.add_user(4, "stranger");
    d.repos.lock().unwrap().insert(
        repo_id(10),
        RepoFacts {
            id: repo_id(10),
            name: "app".into(),
            owner_id: UserId(3),
            owner_login: "octo".into(),
            owner_is_org: org,
            public,
            network_id: 10,
            default_branch: "main".into(),
            description: Some("An app".into()),
            created_by: None,
        },
    );
    d.subscribers.lock().unwrap().insert(repo_id(10), vec![UserId(1), UserId(2), UserId(4)]);
    d.readers.lock().unwrap().insert(repo_id(10), [UserId(1), UserId(2)].into());
    d.org_members.lock().unwrap().insert(UserId(3), vec![UserId(1), UserId(2), UserId(4)]);
    ActivityHandler { store: MemEventStore::default(), directory: d, api_base: "https://api.test".into() }
}

fn record(id: u64, actor: Option<u64>, payload: OutboxPayload) -> OutboxRecord {
    OutboxRecord {
        id: OutboxId(id),
        envelope: OutboxEnvelope { repo: repo_id(10), occurred_at: UnixMillis(1_700_000_000_000), actor, payload },
    }
}

fn ref_update(name: &str, before: &str, after: &str) -> OutboxPayload {
    OutboxPayload::RefUpdated {
        ref_name: RefName::new(name).unwrap(),
        before: Oid::new(before).unwrap(),
        after: Oid::new(after).unwrap(),
        forced: None,
    }
}

fn stored(o: Outcome) -> EventId {
    match o {
        Outcome::Stored(id) => id,
        Outcome::Skipped => panic!("skipped"),
    }
}

#[tokio::test]
async fn push_becomes_push_event_with_commits() {
    let h = handler(true, false);
    h.directory.pushes.lock().unwrap().insert(
        (repo_id(10), A.into(), B.into()),
        PushCommits {
            total: 1,
            distinct: 1,
            commits: vec![CommitFacts {
                sha: B.into(),
                author_email: "m@x".into(),
                author_name: "Mona".into(),
                message: "Fix".into(),
                distinct: true,
            }],
        },
    );
    let id = stored(h.handle(&record(77, Some(1), ref_update("refs/heads/main", A, B))).await.unwrap());
    let e = h.store.event(id).unwrap();
    assert_eq!(e.event_type, EventType::Push);
    assert_eq!(e.created_at, UnixTime(1_700_000_000));
    assert_eq!(
        e.payload.to_json().as_str(),
        format!(
            r#"{{"repository_id":10,"push_id":77,"size":1,"distinct_size":1,"ref":"refs/heads/main","head":"{B}","before":"{A}","commits":[{{"sha":"{B}","author":{{"email":"m@x","name":"Mona"}},"message":"Fix","distinct":true,"url":"https://api.test/repos/octo/app/commits/{B}"}}]}}"#
        )
    );
    // Sender is excluded from the homepage targets.
    assert_eq!(
        h.store.keys_of(id),
        ["actor:1", "actor:1:public", "network:10:public", "public", "repo:10", "user:2:public", "user:4:public"]
    );
    // Redelivery stores nothing new.
    assert_eq!(stored(h.handle(&record(77, Some(1), ref_update("refs/heads/main", A, B))).await.unwrap()), id);
    assert_eq!(h.store.len(), 1);
}

#[tokio::test]
async fn created_and_deleted_refs() {
    let h = handler(true, false);
    let c = stored(h.handle(&record(1, Some(1), ref_update("refs/heads/feature/x", ZERO, A))).await.unwrap());
    assert_eq!(
        h.store.event(c).unwrap().payload.to_json().as_str(),
        r#"{"ref":"feature/x","ref_type":"branch","master_branch":"main","description":"An app","pusher_type":"user"}"#
    );
    // Unknown pusher: a deploy key, attributed to the owner.
    let d = stored(h.handle(&record(2, Some(99), ref_update("refs/tags/v1", A, ZERO))).await.unwrap());
    let e = h.store.event(d).unwrap();
    assert_eq!(e.event_type, EventType::Delete);
    assert_eq!(e.actor.login, "octo");
    assert_eq!(e.payload.to_json().as_str(), r#"{"ref":"v1","ref_type":"tag","pusher_type":"deploy_key"}"#);
}

#[tokio::test]
async fn skipped_updates() {
    let h = handler(true, false);
    // Not a branch or tag.
    assert_eq!(h.handle(&record(1, Some(1), ref_update("refs/pull/1/head", A, B))).await.unwrap(), Outcome::Skipped);
    // A push without a known pusher.
    assert_eq!(h.handle(&record(2, Some(99), ref_update("refs/heads/main", A, B))).await.unwrap(), Outcome::Skipped);
    // Edited is not dispatched.
    let edited = OutboxPayload::IssueEvent {
        issue_id: 5,
        pull_request: false,
        action: IssueAction::Edited,
        body: None,
        previous_body: None,
    };
    assert_eq!(h.handle(&record(3, Some(1), edited)).await.unwrap(), Outcome::Skipped);
    assert!(h.store.is_empty());
}

#[tokio::test]
async fn private_org_issue_reaches_only_readers() {
    let h = handler(false, true);
    h.directory.issues.lock().unwrap().insert(
        5,
        IssueFacts { number: 3, author: UserId(2), json: Json::parse(r#"{"number":3,"title":"Bug"}"#).unwrap() },
    );
    let opened = OutboxPayload::IssueEvent {
        issue_id: 5,
        pull_request: false,
        action: IssueAction::Opened,
        body: None,
        previous_body: None,
    };
    let id = stored(h.handle(&record(1, None, opened)).await.unwrap());
    let e = h.store.event(id).unwrap();
    assert_eq!(e.actor.login, "hubot", "issue author without an actor");
    assert!(!e.public);
    assert_eq!(e.org, Some(OrgRef { id: OrgId(3), login: "octo".into() }));
    assert_eq!(e.team_members, vec![UserId(1), UserId(2)]);
    assert_eq!(e.payload.to_json().as_str(), r#"{"action":"opened","issue":{"number":3,"title":"Bug"}}"#);
    assert_eq!(h.store.keys_of(id), ["actor:2", "org:3", "repo:10", "repo:10:issues", "user:1"]);
}

#[tokio::test]
async fn pull_request_and_comment() {
    let h = handler(true, false);
    h.directory
        .issues
        .lock()
        .unwrap()
        .insert(6, IssueFacts { number: 4, author: UserId(1), json: Json::parse(r#"{"number":4}"#).unwrap() });
    h.directory
        .pulls
        .lock()
        .unwrap()
        .insert(6, PullFacts { number: 4, json: Json::parse(r#"{"url":"u","number":4}"#).unwrap() });
    h.directory.comments.lock().unwrap().insert(9, Json::parse(r#"{"id":9,"body":"hi"}"#).unwrap());
    let closed = OutboxPayload::IssueEvent {
        issue_id: 6,
        pull_request: true,
        action: IssueAction::Closed,
        body: None,
        previous_body: None,
    };
    let pr = stored(h.handle(&record(1, Some(1), closed)).await.unwrap());
    assert_eq!(
        h.store.event(pr).unwrap().payload.to_json().as_str(),
        r#"{"action":"closed","number":4,"pull_request":{"url":"u","number":4}}"#
    );
    let comment =
        OutboxPayload::CommentCreated { comment_id: 9, issue_id: 6, pull_request: true, body: "hi".into() };
    let c = stored(h.handle(&record(2, Some(2), comment)).await.unwrap());
    let e = h.store.event(c).unwrap();
    assert_eq!(e.event_type, EventType::IssueComment);
    assert_eq!(e.payload.to_json().as_str(), r#"{"action":"created","issue":{"number":4},"comment":{"id":9,"body":"hi"}}"#);
}

#[tokio::test]
async fn retryable_when_store_is_down() {
    use gitvault_core::outbox::{HandlerError, OutboxHandler};
    let h = handler(true, false);
    h.store.unavailable.store(true, std::sync::atomic::Ordering::SeqCst);
    let r = OutboxHandler::handle(&h, &record(1, Some(1), ref_update("refs/heads/x", ZERO, A))).await;
    assert!(matches!(r, Err(HandlerError::Retryable(_))));
}

fn event(t: EventType, actor: u64, public: bool, team: &[u64], payload: Payload) -> NewEvent {
    NewEvent {
        event_type: t,
        actor: ActorRef { id: UserId(actor), login: format!("u{actor}"), display_login: format!("u{actor}") },
        repo: Some(RepoRef { id: repo_id(10), name: "app".into(), owner_login: "octo".into(), network_id: 10 }),
        org: Some(OrgRef { id: OrgId(3), login: "octo".into() }),
        public,
        created_at: UnixTime(1_700_000_000),
        payload,
        team_members: team.iter().map(|&u| UserId(u)).collect(),
    }
}

#[tokio::test]
async fn received_events_merge_private_and_public() {
    let store = MemEventStore::default();
    let facts = MemFacts::default();
    let a = store.put(event(EventType::Push, 2, false, &[], Payload::Public), &[TimelineKey::User(UserId(1))]);
    let b = store.put(event(EventType::Watch, 2, true, &[], Payload::Public), &[TimelineKey::UserPublic(UserId(1))]);
    let v = Viewer { id: Some(UserId(1)), kind: ViewerKind::User };
    let got = visible_events(&store, &facts, &TimelineKey::UserReceivedEvents(UserId(1)), &v).await.unwrap();
    assert_eq!(got.iter().map(|e| e.id).collect::<Vec<_>>(), [b, a]);
    // A stale index entry is dropped.
    store.delete_event(b);
    let got = visible_events(&store, &facts, &TimelineKey::UserReceivedEvents(UserId(1)), &v).await.unwrap();
    assert_eq!(got.len(), 1);
}

#[tokio::test]
async fn org_dashboard_shows_team_members_events_with_public_fallback() {
    let store = MemEventStore::default();
    let facts = MemFacts::default();
    let org = OrgId(3);
    let mine = store.put(event(EventType::Push, 2, false, &[1], Payload::Public), &[TimelineKey::OrgAll(org)]);
    let hidden = store.put(event(EventType::Push, 2, false, &[5], Payload::Public), &[TimelineKey::OrgAll(org)]);
    let star = store.put(
        event(EventType::Watch, 2, true, &[], Payload::Watch { action: "started".into() }),
        &[TimelineKey::OrgPublic(org)],
    );
    let public_push = store.put(event(EventType::Push, 2, true, &[], Payload::Public), &[TimelineKey::OrgPublic(org)]);
    let v = Viewer { id: Some(UserId(1)), kind: ViewerKind::User };
    let got = visible_events(&store, &facts, &TimelineKey::OrgAll(org), &v).await.unwrap();
    let ids: Vec<EventId> = got.iter().map(|e| e.id).collect();
    // One kept, one discarded: the public fallback adds non-watch events.
    assert_eq!(ids, [public_push, mine]);
    assert!(!ids.contains(&hidden) && !ids.contains(&star));
}

#[tokio::test]
async fn anonymous_and_user_filters() {
    let store = MemEventStore::default();
    let facts = MemFacts::default();
    let labeled = Payload::Issues { action: "labeled".into(), issue: Json::null(), meta: vec![] };
    store.put(event(EventType::Issues, 2, true, &[], labeled), &[TimelineKey::Public]);
    let spam = store.put(event(EventType::Push, 6, true, &[], Payload::Public), &[TimelineKey::Public]);
    let ok = store.put(event(EventType::Push, 2, true, &[], Payload::Public), &[TimelineKey::Public]);
    facts.spammy.lock().unwrap().insert(UserId(6));
    let anon = visible_events(&store, &facts, &TimelineKey::Public, &Viewer::ANONYMOUS).await.unwrap();
    assert_eq!(anon.iter().map(|e| e.id).collect::<Vec<_>>(), [ok, spam], "anonymous chain has no spam filter");
    let v = Viewer { id: Some(UserId(1)), kind: ViewerKind::User };
    let user = visible_events(&store, &facts, &TimelineKey::Public, &v).await.unwrap();
    assert_eq!(user.iter().map(|e| e.id).collect::<Vec<_>>(), [ok]);
}

#[tokio::test]
async fn index_is_capped() {
    let store = MemEventStore::default();
    for _ in 0..305 {
        store.put(event(EventType::Push, 2, true, &[], Payload::Public), &[TimelineKey::Public]);
    }
    let got = visible_events(&store, &MemFacts::default(), &TimelineKey::Public, &Viewer::ANONYMOUS).await.unwrap();
    assert_eq!(got.len(), 300);
    assert_eq!(got[0].id, EventId(305));
}
