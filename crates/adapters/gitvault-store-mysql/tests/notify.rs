//! Integration tests for `MysqlNotifyStore` and `MysqlNotifyConsumer` against a real MySQL 8.
//!
//! Ignored by default. Run with:
//! `GITVAULT_TEST_MYSQL_URL=mysql://user:pass@127.0.0.1:3306/gitvault_test \
//!  cargo test -p gitvault-store-mysql --test notify -- --ignored --test-threads=1`
//! Running them without the URL fails, so a skipped run never looks like a pass.
//! The database must be disposable: each test drops and recreates the
//! `notifications` baseline tables, `notification_entries` and
//! `notification_summaries` in one database (every pool points at it).
//! Table names are fixed constants, so the dynamic SQL is wrapped in `AssertSqlSafe`.
//!
//! These tests have **not been run yet**: no MySQL server was available when they were written.

use std::collections::BTreeSet;

use gitvault_core::StorageError;
use gitvault_notify::consumer::{NotifyEvent, Outcome};
use gitvault_notify::delivery::{Channels, CommentKind, DeliverySettings, Handler};
use gitvault_notify::memory::{MemDirectory, MemOutgoing};
use gitvault_notify::ports::{EntryStore, Outgoing, ProcessedEvents, SettingsStore, SubscriptionStore};
use gitvault_notify::reason::Reason;
use gitvault_notify::recipients::{ThreadParticipants, Trigger};
use gitvault_notify::subscription::{
    apply_ignore, apply_subscribe, RepositorySubscription, ThreadEvent, WatchLevel,
};
use gitvault_notify::thread::{EntryState, ListFilter, Mark, NotificationEntry, SummaryId};
use gitvault_notify::{IssueId, RepoId, ThreadRef, ThreadType, UnixTime, UserId};
use gitvault_store_mysql::notify::{MysqlNotifyConsumer, MysqlNotifyStore, NotifyPools};
use sqlx::mysql::MySqlPoolOptions;
use sqlx::MySqlPool;

mod common;

const NOTIFICATIONS: &str = include_str!("../../../../schemas/notifications/0001_baseline.sql");
const PROCESSED: &str = include_str!("../../../../schemas/notifications/0002_processed_events.sql");
const ENTRIES: &str = include_str!("../../../../schemas/notifications_entries/0001_baseline.sql");
const SUMMARIES: &str = include_str!("../../../../schemas/notifications_summaries/0001_baseline.sql");

fn url() -> String {
    std::env::var("GITVAULT_TEST_MYSQL_URL")
        .expect("GITVAULT_TEST_MYSQL_URL must be set to run the MySQL integration tests")
}

async fn exec(pool: &MySqlPool, sql: &str) {
    sqlx::query(sqlx::AssertSqlSafe(sql.to_owned())).execute(pool).await.unwrap_or_else(|e| panic!("{sql}: {e}"));
}

async fn fresh_pool() -> MySqlPool {
    let pool = MySqlPoolOptions::new().max_connections(8).connect(&url()).await.expect("connect");
    common::reset(&pool, &[NOTIFICATIONS, PROCESSED, ENTRIES, SUMMARIES]).await;
    pool
}

fn repo() -> RepoId {
    RepoId::new(42).unwrap()
}

fn thread() -> ThreadRef {
    ThreadRef::issue(repo(), IssueId(7))
}

#[tokio::test]
#[ignore = "needs MySQL 8: set GITVAULT_TEST_MYSQL_URL and pass --ignored"]
async fn thread_subscriptions_round_trip() {
    let pool = fresh_pool().await;
    let store = MysqlNotifyStore::new(NotifyPools::single(pool.clone()));
    let t = thread();
    let s = apply_subscribe(None, UserId(1), t.clone(), "comment", false, &[ThreadEvent::Closed], UnixTime(1_700_000_000));
    store.put_thread_subscription(s.clone()).await.unwrap();
    store.put_thread_subscription(apply_ignore(None, UserId(2), t.clone(), UnixTime(5))).await.unwrap();
    assert_eq!(store.thread_subscription(UserId(1), &t).await.unwrap(), Some(s.clone()));
    let all = store.thread_subscriptions(&t).await.unwrap();
    assert_eq!(all.len(), 2);
    assert!(all[1].ignored && all[1].reason.is_none());
    // Legacy key format: "<type>;<id>" with the list id in its own column.
    let key: String = sqlx::query_scalar("SELECT thread_key FROM notification_thread_subscriptions WHERE user_id = 1")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(key, "Issue;7");
    // Re-subscribing replaces the events and keeps created_at.
    let again = apply_subscribe(Some(s.clone()), UserId(1), t.clone(), "mention", true, &[], UnixTime(9));
    store.put_thread_subscription(again).await.unwrap();
    let got = store.thread_subscription(UserId(1), &t).await.unwrap().unwrap();
    assert_eq!(got.reason.as_deref(), Some("mention"));
    assert!(got.events.is_empty());
    assert_eq!(got.created_at, s.created_at);
    store.delete_thread_subscription(UserId(1), &t).await.unwrap();
    assert_eq!(store.thread_subscription(UserId(1), &t).await.unwrap(), None);
    let events: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM notification_subscription_events").fetch_one(&pool).await.unwrap();
    assert_eq!(events, 0);
}

#[tokio::test]
#[ignore = "needs MySQL 8: set GITVAULT_TEST_MYSQL_URL and pass --ignored"]
async fn repository_watch_levels() {
    let store = MysqlNotifyStore::new(NotifyPools::single(fresh_pool().await));
    let (u, r) = (UserId(3), repo());
    let custom = WatchLevel::Custom([ThreadType::Release, ThreadType::Issue].into_iter().collect());
    for level in [WatchLevel::Watching, custom, WatchLevel::Ignoring, WatchLevel::Participating] {
        store.put_repository_subscription(u, r, RepositorySubscription::from_level(&level, UnixTime(100))).await.unwrap();
        assert_eq!(store.repository_subscription(u, r).await.unwrap().level(), level);
    }
    store
        .put_repository_subscription(u, r, RepositorySubscription::from_level(&WatchLevel::Ignoring, UnixTime(1)))
        .await
        .unwrap();
    store
        .put_repository_subscription(
            UserId(4),
            r,
            RepositorySubscription::from_level(&WatchLevel::Custom([ThreadType::Release].into_iter().collect()), UnixTime(1)),
        )
        .await
        .unwrap();
    let subs = store.list_subscribers(r).await.unwrap();
    assert_eq!(subs.len(), 1);
    assert!(subs[0].ignored);
    assert_eq!(store.thread_type_watchers(r, &ThreadType::Release).await.unwrap(), vec![UserId(4)]);
}

fn entry(user: u64, summary: u64, at: i64, reason: Reason) -> NotificationEntry {
    NotificationEntry {
        user: UserId(user),
        summary: SummaryId(summary),
        thread: ThreadRef::issue(repo(), IssueId(summary)),
        owner: Some(UserId(9)),
        author: None,
        reason: Some(reason),
        state: EntryState::Unread,
        updated_at: UnixTime(at),
        last_read_at: None,
    }
}

#[tokio::test]
#[ignore = "needs MySQL 8: set GITVAULT_TEST_MYSQL_URL and pass --ignored"]
async fn entries_list_and_mark() {
    let store = MysqlNotifyStore::new(NotifyPools::single(fresh_pool().await));
    store.put_entry(entry(1, 1, 100, Reason::Mention)).await.unwrap();
    store.put_entry(entry(1, 2, 200, Reason::Subscribed)).await.unwrap();
    store.put_entry(entry(1, 3, 300, Reason::Comment)).await.unwrap();
    assert_eq!(store.entry(UserId(1), SummaryId(2)).await.unwrap(), Some(entry(1, 2, 200, Reason::Subscribed)));
    let ids = |v: Vec<NotificationEntry>| v.into_iter().map(|e| e.summary.0).collect::<Vec<_>>();
    assert_eq!(ids(store.list(UserId(1), &ListFilter::default()).await.unwrap()), vec![3, 2, 1]);
    let part = ListFilter { participating: true, ..ListFilter::default() };
    assert_eq!(ids(store.list(UserId(1), &part).await.unwrap()), vec![3, 1]);
    EntryStore::mark(&store, UserId(1), &[SummaryId(3)], Mark::Read, UnixTime(400)).await.unwrap();
    EntryStore::mark(&store, UserId(1), &[SummaryId(2)], Mark::Done, UnixTime(400)).await.unwrap();
    assert_eq!(ids(store.list(UserId(1), &ListFilter::default()).await.unwrap()), vec![1]);
    let read = store.entry(UserId(1), SummaryId(3)).await.unwrap().unwrap();
    assert_eq!((read.state, read.last_read_at), (EntryState::Read, Some(UnixTime(400))));
    assert_eq!(store.mark_all_read(UserId(1), UnixTime(150), None, UnixTime(500)).await.unwrap(), 1);
    let all = ListFilter { unread_only: false, per_page: 2, page: 2, ..ListFilter::default() };
    assert_eq!(ids(store.list(UserId(1), &all).await.unwrap()), vec![1]);
}

#[tokio::test]
#[ignore = "needs MySQL 8: set GITVAULT_TEST_MYSQL_URL and pass --ignored"]
async fn settings_and_processed() {
    let pool = fresh_pool().await;
    let store = MysqlNotifyStore::new(NotifyPools::single(pool.clone()));
    assert_eq!(store.settings(UserId(5)).await.unwrap(), DeliverySettings::default());
    exec(&pool, "INSERT INTO notification_user_settings (id, participating_web, subscribed_email) VALUES (5, 1, 0)").await;
    let s = store.settings(UserId(5)).await.unwrap();
    assert_eq!(s.participant, Some(Channels { email: true, web: true }));
    assert_eq!(s.watcher, Some(Channels { email: false, web: false }));
    assert!(!store.is_processed(77).await.unwrap());
    ProcessedEvents::mark(&store, 77).await.unwrap();
    ProcessedEvents::mark(&store, 77).await.unwrap();
    assert!(store.is_processed(77).await.unwrap());
}

fn event(id: u64) -> NotifyEvent {
    NotifyEvent {
        id,
        thread: thread(),
        trigger: Trigger::Create,
        subject_type: "IssueComment".into(),
        comment: CommentKind::IssueComment,
        actor: Some(UserId(3)),
        previous_body: None,
        current_body: Some("ping @alice".into()),
        occurred_at: UnixTime(1_000),
    }
}

fn directory() -> MemDirectory {
    let dir = MemDirectory::default();
    dir.users.lock().unwrap().insert("alice".into(), UserId(1));
    dir.participants
        .lock()
        .unwrap()
        .insert(thread(), ThreadParticipants { author: Some(UserId(2)), ..Default::default() });
    dir
}

async fn web_only(pool: &MySqlPool, user: u64) {
    exec(
        pool,
        &format!(
            "INSERT INTO notification_user_settings (id, participating_web, participating_email, subscribed_web, subscribed_email) \
             VALUES ({user}, 1, 0, 1, 0)"
        ),
    )
    .await;
}

#[tokio::test]
#[ignore = "needs MySQL 8: set GITVAULT_TEST_MYSQL_URL and pass --ignored"]
async fn consumer_commits_effects_and_marker_together() {
    let pool = fresh_pool().await;
    web_only(&pool, 1).await;
    web_only(&pool, 2).await;
    let consumer = MysqlNotifyConsumer::new(NotifyPools::single(pool.clone()), true);
    let (dir, out) = (directory(), MemOutgoing::default());
    let Outcome::Delivered(r) = consumer.handle(&event(1), UnixTime(2_000), &dir, &out).await.unwrap() else {
        panic!("expected delivery")
    };
    let users: BTreeSet<u64> = r.iter().map(|r| r.user.0).collect();
    assert_eq!(users, [1, 2].into_iter().collect());
    let store = MysqlNotifyStore::new(NotifyPools::single(pool.clone()));
    assert!(store.is_processed(1).await.unwrap());
    assert!(store.thread_subscription(UserId(1), &thread()).await.unwrap().is_some());
    assert_eq!(store.list(UserId(1), &ListFilter::default()).await.unwrap().len(), 1);
    assert_eq!(consumer.handle(&event(1), UnixTime(3_000), &dir, &out).await.unwrap(), Outcome::Duplicate);
}

struct FailingOutgoing;
#[allow(clippy::manual_async_fn)]
impl Outgoing for FailingOutgoing {
    fn send<'a>(
        &'a self,
        _h: Handler,
        _u: UserId,
        _s: SummaryId,
        _r: Reason,
    ) -> impl std::future::Future<Output = Result<(), StorageError>> + Send + 'a {
        async { Err(StorageError::Unavailable) }
    }
}

#[tokio::test]
#[ignore = "needs MySQL 8: set GITVAULT_TEST_MYSQL_URL and pass --ignored"]
async fn consumer_failure_rolls_back_every_effect() {
    let pool = fresh_pool().await;
    // User 2 gets email (the default), and the hand-off fails after user 1's
    // mention subscription and possibly web entries were written.
    web_only(&pool, 1).await;
    let consumer = MysqlNotifyConsumer::new(NotifyPools::single(pool.clone()), true);
    let err = consumer.handle(&event(9), UnixTime(2_000), &directory(), &FailingOutgoing).await.unwrap_err();
    assert_eq!(err, StorageError::Unavailable);
    let count = |table: &'static str| {
        let pool = pool.clone();
        async move {
            let n: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT COUNT(*) FROM {table}")))
                .fetch_one(&pool)
                .await
                .unwrap();
            n
        }
    };
    assert_eq!(count("notification_processed_events").await, 0);
    assert_eq!(count("notification_thread_subscriptions").await, 0);
    assert_eq!(count("notification_entries").await, 0);
}
