//! [`MysqlNotifyStore`]: `SubscriptionStore`, `EntryStore`, `SettingsStore`
//! and `ProcessedEvents` over the legacy newsies tables.
//!
//! Every query takes a `&mut MySqlConnection`, so the same SQL runs either on
//! a pool connection (one transaction per multi-statement port call) or on a
//! transaction shared by a whole consumer run ([`crate::notify::consumer`]).

// The port methods return `impl Future + Send`; spelling them as
// `fn -> impl Future { async move {..} }` keeps the `Send` bound visible.
#![allow(clippy::manual_async_fn)]

use std::future::Future;
use std::sync::Arc;

use gitvault_core::StorageError;
use gitvault_notify::delivery::DeliverySettings;
use gitvault_notify::ports::{EntryStore, ProcessedEvents, SettingsStore, SubscriptionStore};
use gitvault_notify::reason::Reason;
use gitvault_notify::subscription::{ListSubscriber, RepositorySubscription, ThreadSubscription};
use gitvault_notify::thread::{ListFilter, Mark, NotificationEntry, SummaryId};
use gitvault_notify::{RepoId, ThreadRef, ThreadType, UnixTime, UserId};
use sqlx::mysql::MySqlArguments;
use sqlx::pool::PoolConnection;
use sqlx::query::Query;
use sqlx::{AssertSqlSafe, MySql, MySqlConnection, MySqlPool, Transaction};
use tokio::sync::{Mutex, MutexGuard};

use crate::notify::legacy::{self, EntryRow, RepoWrite, SettingsRow, ThreadSubscriptionRow, LIST_TYPE_REPOSITORY, SUBSCRIPTION_TYPE_THREAD};
use crate::notify::{se, NotifyPools};

/// `UnixTime` -> datetime, independent of the session time zone.
const FROM_SECS: &str = "DATE_ADD('1970-01-01 00:00:00', INTERVAL ? SECOND)";

/// A shared, open transaction.
pub(crate) type SharedTx = Arc<Mutex<Transaction<'static, MySql>>>;

/// Where a keyspace's statements run.
#[derive(Clone)]
pub(crate) enum Conn {
    Pool(MySqlPool),
    Tx(SharedTx),
}

pub(crate) enum Guard<'a> {
    Pooled(PoolConnection<MySql>),
    Began(Transaction<'static, MySql>),
    Shared(MutexGuard<'a, Transaction<'static, MySql>>),
}

impl Conn {
    /// `atomic`: the call has several statements that must commit together.
    /// Inside a shared transaction everything is already atomic.
    async fn get(&self, atomic: bool, table: &'static str) -> Result<Guard<'_>, StorageError> {
        Ok(match self {
            Conn::Pool(p) if atomic => Guard::Began(p.begin().await.map_err(se(table))?),
            Conn::Pool(p) => Guard::Pooled(p.acquire().await.map_err(se(table))?),
            Conn::Tx(tx) => Guard::Shared(tx.lock().await),
        })
    }
}

impl Guard<'_> {
    fn conn(&mut self) -> &mut MySqlConnection {
        match self {
            Guard::Pooled(c) => c,
            Guard::Began(t) => t,
            Guard::Shared(g) => g,
        }
    }

    /// Commits a transaction this call began; a shared one is committed by its owner.
    async fn finish(self) -> Result<(), StorageError> {
        match self {
            Guard::Began(t) => t.commit().await.map_err(se("commit")),
            _ => Ok(()),
        }
    }
}

/// The notify stores. Build with [`MysqlNotifyStore::new`]; the consumer
/// builds transaction-bound instances internally.
#[derive(Clone)]
pub struct MysqlNotifyStore {
    /// `notifications` keyspace: subscriptions, settings, processed events.
    pub(crate) main: Conn,
    /// `notifications_entries` keyspace.
    pub(crate) entries: Conn,
    /// Settings are read-only here and always read from the pool.
    pub(crate) settings_pool: MySqlPool,
    pub(crate) summaries: MySqlPool,
}

impl MysqlNotifyStore {
    pub fn new(pools: NotifyPools) -> Self {
        MysqlNotifyStore {
            main: Conn::Pool(pools.notifications.clone()),
            entries: Conn::Pool(pools.entries),
            settings_pool: pools.notifications,
            summaries: pools.summaries,
        }
    }

    /// `NotificationSummary.fetch_and_update!`: the summary id of a thread,
    /// created on first use, in `notification_summaries`
    /// (db/notifications-summaries-structure.sql; keyspace
    /// `notifications_summaries`). Not a port method: `Directory::summary_for`
    /// lives on a trait that also covers users and teams, so a composed
    /// `Directory` adapter should delegate to this.
    pub async fn summary_for(&self, thread: &ThreadRef) -> Result<SummaryId, StorageError> {
        let mut c = self.summaries.acquire().await.map_err(se("notification_summaries"))?;
        let key = legacy::subscription_thread_key(thread);
        // `thread_key` here is `Newsies::Object#key` (`"<type>;<id>"`) with the
        // list in its own columns (notification_summary.rb:103, :177).
        sqlx::query(
            "INSERT INTO notification_summaries (list_type, list_id, thread_key, created_at, updated_at) \
             VALUES (?, ?, ?, UTC_TIMESTAMP(6), UTC_TIMESTAMP(6)) \
             ON DUPLICATE KEY UPDATE id = id",
        )
        .bind(LIST_TYPE_REPOSITORY)
        .bind(thread.repo.get())
        .bind(&key)
        .execute(&mut *c)
        .await
        .map_err(se("notification_summaries"))?;
        let id: u64 = sqlx::query_scalar(
            "SELECT id FROM notification_summaries WHERE list_id = ? AND list_type = ? AND thread_key = ?",
        )
        .bind(thread.repo.get())
        .bind(LIST_TYPE_REPOSITORY)
        .bind(&key)
        .fetch_one(&mut *c)
        .await
        .map_err(se("notification_summaries"))?;
        Ok(SummaryId(id))
    }
}

fn placeholders(n: usize) -> String {
    vec!["?"; n].join(", ")
}

// ---- thread subscriptions -------------------------------------------------

type ThreadSubTuple = (i64, u64, u64, String, Option<String>, bool, Option<i64>);

const THREAD_SUB_COLS: &str = "id, user_id, list_id, thread_key, reason, ignored, \
     TIMESTAMPDIFF(SECOND, '1970-01-01 00:00:00', created_at)";

fn thread_sub_row(t: ThreadSubTuple) -> ThreadSubscriptionRow {
    ThreadSubscriptionRow { id: t.0, user_id: t.1, list_id: t.2, thread_key: t.3, reason: t.4, ignored: t.5, created_at: t.6 }
}

async fn events_for(c: &mut MySqlConnection, ids: &[i64]) -> Result<Vec<(i64, String)>, StorageError> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let sql = format!(
        "SELECT subscription_id, event_name FROM notification_subscription_events \
         WHERE subscription_type = ? AND subscription_id IN ({}) ORDER BY id",
        placeholders(ids.len())
    );
    let mut q = sqlx::query_as::<_, (i64, String)>(AssertSqlSafe(sql)).bind(SUBSCRIPTION_TYPE_THREAD);
    for id in ids {
        q = q.bind(*id);
    }
    q.fetch_all(&mut *c).await.map_err(se("notification_subscription_events"))
}

async fn load_thread_subs(
    c: &mut MySqlConnection,
    rows: Vec<ThreadSubTuple>,
) -> Result<Vec<ThreadSubscription>, StorageError> {
    let ids: Vec<i64> = rows.iter().map(|r| r.0).collect();
    let events = events_for(c, &ids).await?;
    rows.into_iter()
        .map(|r| {
            let ev: Vec<String> = events.iter().filter(|(id, _)| *id == r.0).map(|(_, e)| e.clone()).collect();
            legacy::thread_subscription(thread_sub_row(r), &ev)
        })
        .collect()
}

async fn thread_subscriptions_q(c: &mut MySqlConnection, thread: &ThreadRef) -> Result<Vec<ThreadSubscription>, StorageError> {
    let sql = format!(
        "SELECT {THREAD_SUB_COLS} FROM notification_thread_subscriptions \
         WHERE list_type = ? AND list_id = ? AND thread_key = ? ORDER BY id"
    );
    let rows = sqlx::query_as::<_, ThreadSubTuple>(AssertSqlSafe(sql))
        .bind(LIST_TYPE_REPOSITORY)
        .bind(thread.repo.get())
        .bind(legacy::subscription_thread_key(thread))
        .fetch_all(&mut *c)
        .await
        .map_err(se("notification_thread_subscriptions"))?;
    load_thread_subs(c, rows).await
}

async fn thread_subscription_q(
    c: &mut MySqlConnection,
    user: UserId,
    thread: &ThreadRef,
) -> Result<Option<ThreadSubscription>, StorageError> {
    let sql = format!(
        "SELECT {THREAD_SUB_COLS} FROM notification_thread_subscriptions \
         WHERE list_type = ? AND list_id = ? AND thread_key = ? AND user_id = ?"
    );
    let row = sqlx::query_as::<_, ThreadSubTuple>(AssertSqlSafe(sql))
        .bind(LIST_TYPE_REPOSITORY)
        .bind(thread.repo.get())
        .bind(legacy::subscription_thread_key(thread))
        .bind(user.0)
        .fetch_optional(&mut *c)
        .await
        .map_err(se("notification_thread_subscriptions"))?;
    Ok(load_thread_subs(c, row.into_iter().collect()).await?.pop())
}

async fn thread_sub_id(c: &mut MySqlConnection, user: UserId, thread: &ThreadRef) -> Result<Option<i64>, StorageError> {
    sqlx::query_scalar(
        "SELECT id FROM notification_thread_subscriptions \
         WHERE list_type = ? AND list_id = ? AND thread_key = ? AND user_id = ?",
    )
    .bind(LIST_TYPE_REPOSITORY)
    .bind(thread.repo.get())
    .bind(legacy::subscription_thread_key(thread))
    .bind(user.0)
    .fetch_optional(&mut *c)
    .await
    .map_err(se("notification_thread_subscriptions"))
}

async fn delete_events(c: &mut MySqlConnection, id: i64) -> Result<(), StorageError> {
    sqlx::query("DELETE FROM notification_subscription_events WHERE subscription_type = ? AND subscription_id = ?")
        .bind(SUBSCRIPTION_TYPE_THREAD)
        .bind(id)
        .execute(&mut *c)
        .await
        .map_err(se("notification_subscription_events"))?;
    Ok(())
}

/// Writes the model as computed by `apply_subscribe` / `apply_ignore`: upsert
/// on the unique key (thread_subscription.rb:208-217, 376-383; the domain has
/// already resolved `reason` and `ignored`, so both are overwritten and
/// `created_at` is kept), then replace the event rows
/// (`subscription.subscription_events = ...`, :247-249).
async fn put_thread_subscription_q(c: &mut MySqlConnection, s: &ThreadSubscription) -> Result<(), StorageError> {
    let sql = format!(
        "INSERT INTO notification_thread_subscriptions \
           (user_id, list_type, list_id, thread_key, reason, ignored, created_at) \
         VALUES (?, ?, ?, ?, ?, ?, {FROM_SECS}) \
         ON DUPLICATE KEY UPDATE ignored = VALUES(ignored), reason = VALUES(reason)"
    );
    sqlx::query(AssertSqlSafe(sql))
        .bind(s.user.0)
        .bind(LIST_TYPE_REPOSITORY)
        .bind(s.thread.repo.get())
        .bind(legacy::subscription_thread_key(&s.thread))
        .bind(s.reason.as_deref())
        .bind(s.ignored)
        .bind(s.created_at.0)
        .execute(&mut *c)
        .await
        .map_err(se("notification_thread_subscriptions"))?;
    let id = thread_sub_id(c, s.user, &s.thread)
        .await?
        .ok_or_else(|| StorageError::Other("notification_thread_subscriptions: row vanished after upsert".into()))?;
    delete_events(c, id).await?;
    for e in &s.events {
        sqlx::query(
            "INSERT INTO notification_subscription_events \
               (subscription_type, subscription_id, event_name, created_at, updated_at) \
             VALUES (?, ?, ?, UTC_TIMESTAMP(), UTC_TIMESTAMP())",
        )
        .bind(SUBSCRIPTION_TYPE_THREAD)
        .bind(id)
        .bind(legacy::thread_event_name(*e))
        .execute(&mut *c)
        .await
        .map_err(se("notification_subscription_events"))?;
    }
    Ok(())
}

/// `unsubscribe_thread` (thread_subscription.rb:361-365): `destroy_all`, which
/// deletes the events too (`dependent: :delete_all`, :17).
async fn delete_thread_subscription_q(c: &mut MySqlConnection, user: UserId, thread: &ThreadRef) -> Result<(), StorageError> {
    let Some(id) = thread_sub_id(c, user, thread).await? else { return Ok(()) };
    delete_events(c, id).await?;
    sqlx::query("DELETE FROM notification_thread_subscriptions WHERE id = ?")
        .bind(id)
        .execute(&mut *c)
        .await
        .map_err(se("notification_thread_subscriptions"))?;
    Ok(())
}

// ---- repository subscriptions ---------------------------------------------

async fn repository_subscription_q(
    c: &mut MySqlConnection,
    user: UserId,
    repo: RepoId,
) -> Result<RepositorySubscription, StorageError> {
    let list: Option<(bool, Option<i64>)> = sqlx::query_as(
        "SELECT ignored, TIMESTAMPDIFF(SECOND, '1970-01-01 00:00:00', created_at) FROM notification_subscriptions \
         WHERE user_id = ? AND list_type = ? AND list_id = ?",
    )
    .bind(user.0)
    .bind(LIST_TYPE_REPOSITORY)
    .bind(repo.get())
    .fetch_optional(&mut *c)
    .await
    .map_err(se("notification_subscriptions"))?;
    let types: Vec<(String, Option<i64>)> = sqlx::query_as(
        "SELECT thread_type, TIMESTAMPDIFF(SECOND, '1970-01-01 00:00:00', created_at) \
         FROM notification_thread_type_subscriptions \
         WHERE user_id = ? AND list_type = ? AND list_id = ? ORDER BY id",
    )
    .bind(i32_id(user.0, "notification_thread_type_subscriptions.user_id")?)
    .bind(LIST_TYPE_REPOSITORY)
    .bind(i32_id(repo.get(), "notification_thread_type_subscriptions.list_id")?)
    .fetch_all(&mut *c)
    .await
    .map_err(se("notification_thread_type_subscriptions"))?;
    legacy::repository_subscription(list, &types)
}

/// `notification_thread_type_subscriptions.user_id` and `list_id` are signed
/// `int` in the dump; larger ids cannot be stored there.
fn i32_id(v: u64, col: &str) -> Result<i32, StorageError> {
    i32::try_from(v).map_err(|_| StorageError::Other(format!("{col}: id {v} exceeds the legacy int column")))
}

async fn put_repository_subscription_q(
    c: &mut MySqlConnection,
    user: UserId,
    repo: RepoId,
    sub: &RepositorySubscription,
) -> Result<(), StorageError> {
    let now = sub.created_at.map(|t| t.0);
    let uid = i32_id(user.0, "notification_thread_type_subscriptions.user_id");
    let lid = i32_id(repo.get(), "notification_thread_type_subscriptions.list_id");
    let write = legacy::repo_write(sub);
    // `unsubscribe_from_all_thread_types_for_list` / the `destroy_all` in
    // `subscribe_to_thread_types` (thread_type_subscription.rb:91-130).
    // Skipped when the ids do not fit: no row can exist then.
    if let (Ok(uid), Ok(lid)) = (&uid, &lid) {
        sqlx::query("DELETE FROM notification_thread_type_subscriptions WHERE user_id = ? AND list_type = ? AND list_id = ?")
            .bind(*uid)
            .bind(LIST_TYPE_REPOSITORY)
            .bind(*lid)
            .execute(&mut *c)
            .await
            .map_err(se("notification_thread_type_subscriptions"))?;
    }
    match write {
        RepoWrite::List { ignored } => {
            // `ListSubscription.subscribe` / `.ignore` upserts (list_subscription.rb:123-132, 314-323).
            let sql = format!(
                "INSERT INTO notification_subscriptions (user_id, list_type, list_id, ignored, created_at) \
                 VALUES (?, ?, ?, ?, COALESCE({FROM_SECS}, UTC_TIMESTAMP())) \
                 ON DUPLICATE KEY UPDATE ignored = VALUES(ignored)"
            );
            sqlx::query(AssertSqlSafe(sql))
                .bind(user.0)
                .bind(LIST_TYPE_REPOSITORY)
                .bind(repo.get())
                .bind(ignored)
                .bind(now)
                .execute(&mut *c)
                .await
                .map_err(se("notification_subscriptions"))?;
        }
        RepoWrite::ThreadTypes(types) => {
            delete_list_row(c, user, repo).await?;
            let (uid, lid) = (uid?, lid?);
            for t in types {
                let sql = format!(
                    "INSERT INTO notification_thread_type_subscriptions (user_id, list_id, list_type, thread_type, created_at) \
                     VALUES (?, ?, ?, ?, COALESCE({FROM_SECS}, UTC_TIMESTAMP()))"
                );
                sqlx::query(AssertSqlSafe(sql))
                    .bind(uid)
                    .bind(lid)
                    .bind(LIST_TYPE_REPOSITORY)
                    .bind(t)
                    .bind(now)
                    .execute(&mut *c)
                    .await
                    .map_err(se("notification_thread_type_subscriptions"))?;
            }
        }
        RepoWrite::Unwatch => delete_list_row(c, user, repo).await?,
    }
    Ok(())
}

/// `ListSubscription.unsubscribe` (list_subscription.rb:299-305).
async fn delete_list_row(c: &mut MySqlConnection, user: UserId, repo: RepoId) -> Result<(), StorageError> {
    sqlx::query("DELETE FROM notification_subscriptions WHERE user_id = ? AND list_type = ? AND list_id = ?")
        .bind(user.0)
        .bind(LIST_TYPE_REPOSITORY)
        .bind(repo.get())
        .execute(&mut *c)
        .await
        .map_err(se("notification_subscriptions"))?;
    Ok(())
}

async fn thread_type_watchers_q(c: &mut MySqlConnection, repo: RepoId, t: &ThreadType) -> Result<Vec<UserId>, StorageError> {
    let Ok(lid) = i32::try_from(repo.get()) else { return Ok(Vec::new()) };
    let ids: Vec<i32> = sqlx::query_scalar(
        "SELECT user_id FROM notification_thread_type_subscriptions \
         WHERE list_type = ? AND list_id = ? AND thread_type = ? ORDER BY id",
    )
    .bind(LIST_TYPE_REPOSITORY)
    .bind(lid)
    .bind(t.as_str())
    .fetch_all(&mut *c)
    .await
    .map_err(se("notification_thread_type_subscriptions"))?;
    ids.into_iter()
        .map(|u| {
            u64::try_from(u)
                .map(UserId)
                .map_err(|_| StorageError::Other(format!("notification_thread_type_subscriptions.user_id: negative {u}")))
        })
        .collect()
}

async fn list_subscribers_q(c: &mut MySqlConnection, repo: RepoId) -> Result<Vec<ListSubscriber>, StorageError> {
    let rows: Vec<(u64, bool)> = sqlx::query_as(
        "SELECT user_id, ignored FROM notification_subscriptions WHERE list_type = ? AND list_id = ? ORDER BY id",
    )
    .bind(LIST_TYPE_REPOSITORY)
    .bind(repo.get())
    .fetch_all(&mut *c)
    .await
    .map_err(se("notification_subscriptions"))?;
    Ok(rows.into_iter().map(|(u, ignored)| ListSubscriber { user: UserId(u), ignored }).collect())
}

// ---- entries --------------------------------------------------------------

type EntryTuple = (u64, u64, u64, String, Option<i16>, Option<String>, Option<i64>, Option<i64>, Option<u64>, Option<u64>);

const ENTRY_COLS: &str = "user_id, summary_id, list_id, thread_key, unread, reason, \
     TIMESTAMPDIFF(SECOND, '1970-01-01 00:00:00', updated_at), \
     TIMESTAMPDIFF(SECOND, '1970-01-01 00:00:00', last_read_at), owner_id, author_id";

fn entry_row(t: EntryTuple) -> EntryRow {
    EntryRow {
        user_id: t.0,
        summary_id: t.1,
        list_id: t.2,
        thread_key: t.3,
        unread: t.4,
        reason: t.5,
        updated_at: t.6,
        last_read_at: t.7,
        owner_id: t.8,
        author_id: t.9,
    }
}

async fn entry_q(c: &mut MySqlConnection, user: UserId, summary: SummaryId) -> Result<Option<NotificationEntry>, StorageError> {
    let sql = format!("SELECT {ENTRY_COLS} FROM notification_entries WHERE user_id = ? AND summary_id = ? AND list_type = ?");
    let row = sqlx::query_as::<_, EntryTuple>(AssertSqlSafe(sql))
        .bind(user.0)
        .bind(summary.0)
        .bind(LIST_TYPE_REPOSITORY)
        .fetch_optional(&mut *c)
        .await
        .map_err(se("notification_entries"))?;
    row.map(|r| legacy::entry(entry_row(r))).transpose()
}

/// Writes the model as computed by `apply_delivery` / `apply_mark`. The
/// conflict rules of `NotificationEntry.insert` (notification_entry.rb:257-300)
/// are applied by the domain on the row read before, so every column is
/// overwritten here.
async fn put_entry_q(c: &mut MySqlConnection, e: &NotificationEntry) -> Result<(), StorageError> {
    let sql = format!(
        "INSERT INTO notification_entries \
           (user_id, summary_id, list_type, list_id, thread_key, unread, reason, updated_at, last_read_at, owner_id, author_id) \
         VALUES (?, ?, ?, ?, ?, ?, ?, {FROM_SECS}, {FROM_SECS}, ?, ?) \
         ON DUPLICATE KEY UPDATE summary_id = VALUES(summary_id), unread = VALUES(unread), reason = VALUES(reason), \
           updated_at = VALUES(updated_at), last_read_at = VALUES(last_read_at), \
           owner_id = VALUES(owner_id), author_id = VALUES(author_id)"
    );
    sqlx::query(AssertSqlSafe(sql))
        .bind(e.user.0)
        .bind(e.summary.0)
        .bind(LIST_TYPE_REPOSITORY)
        .bind(e.thread.repo.get())
        .bind(legacy::entry_thread_key(&e.thread))
        .bind(legacy::entry_state_value(e.state))
        .bind(e.reason.map(Reason::as_str))
        .bind(e.updated_at.0)
        .bind(e.last_read_at.map(|t| t.0))
        .bind(e.owner.map(|u| u.0))
        .bind(e.author.map(|u| u.0))
        .execute(&mut *c)
        .await
        .map_err(se("notification_entries"))?;
    Ok(())
}

/// `NotificationEntry::PARTICIPATING_REASONS` (notification_entry.rb:50) as SQL values.
fn participating_reasons() -> Vec<&'static str> {
    Reason::ALL.into_iter().filter(|r| r.is_participating_entry()).map(Reason::as_str).collect()
}

/// `for_user_with_options` (notification_entry.rb:588-640, ordering :412).
/// Ties on `updated_at` are broken by `id DESC` (legacy leaves them unspecified).
pub(crate) fn list_sql(f: &ListFilter) -> (String, Vec<&'static str>) {
    let mut sql = format!("SELECT {ENTRY_COLS} FROM notification_entries WHERE user_id = ? AND list_type = ?");
    let mut reasons = Vec::new();
    if f.unread_only {
        sql.push_str(&format!(" AND unread = {}", legacy::unread::INBOX_UNREAD));
    }
    if f.participating {
        reasons = participating_reasons();
        sql.push_str(&format!(" AND reason IN ({})", placeholders(reasons.len())));
    }
    if f.since.is_some() {
        sql.push_str(&format!(" AND updated_at > {FROM_SECS}"));
    }
    if f.before.is_some() {
        sql.push_str(&format!(" AND updated_at < {FROM_SECS}"));
    }
    if f.repo.is_some() {
        sql.push_str(" AND list_id = ?");
    }
    sql.push_str(" ORDER BY updated_at DESC, id DESC LIMIT ? OFFSET ?");
    (sql, reasons)
}

async fn list_q(c: &mut MySqlConnection, user: UserId, f: &ListFilter) -> Result<Vec<NotificationEntry>, StorageError> {
    let (sql, reasons) = list_sql(f);
    let mut q = sqlx::query_as::<_, EntryTuple>(AssertSqlSafe(sql)).bind(user.0).bind(LIST_TYPE_REPOSITORY);
    for r in reasons {
        q = q.bind(r);
    }
    if let Some(t) = f.since {
        q = q.bind(t.0);
    }
    if let Some(t) = f.before {
        q = q.bind(t.0);
    }
    if let Some(r) = f.repo {
        q = q.bind(r.get());
    }
    let page = f.page.max(1) as u64;
    let per_page = f.per_page as u64;
    q = q.bind(per_page).bind((page - 1) * per_page);
    let rows = q.fetch_all(&mut *c).await.map_err(se("notification_entries"))?;
    rows.into_iter().map(|r| legacy::entry(entry_row(r))).collect()
}

/// `mark_scope_as` (notification_entry.rb:373-391): read sets `last_read_at`.
pub(crate) fn mark_set(op: Mark) -> String {
    match op {
        Mark::Read => format!("unread = {}, last_read_at = {FROM_SECS}", legacy::unread::INBOX_READ),
        Mark::Unread => format!("unread = {}", legacy::unread::INBOX_UNREAD),
        Mark::Done => format!("unread = {}", legacy::unread::ARCHIVED),
    }
}

async fn mark_q(c: &mut MySqlConnection, user: UserId, summaries: &[SummaryId], op: Mark, at: UnixTime) -> Result<(), StorageError> {
    if summaries.is_empty() {
        return Ok(());
    }
    let sql = format!(
        "UPDATE notification_entries SET {} WHERE user_id = ? AND summary_id IN ({})",
        mark_set(op),
        placeholders(summaries.len())
    );
    let mut q: Query<'_, MySql, MySqlArguments> = sqlx::query(AssertSqlSafe(sql));
    if op == Mark::Read {
        q = q.bind(at.0);
    }
    q = q.bind(user.0);
    for s in summaries {
        q = q.bind(s.0);
    }
    q.execute(&mut *c).await.map_err(se("notification_entries"))?;
    Ok(())
}

/// `NotificationEntry.mark_all` (notification_entry.rb:347-363).
async fn mark_all_read_q(
    c: &mut MySqlConnection,
    user: UserId,
    before: UnixTime,
    repo: Option<RepoId>,
    now: UnixTime,
) -> Result<usize, StorageError> {
    let mut sql = format!(
        "UPDATE notification_entries SET unread = {}, last_read_at = {FROM_SECS} \
         WHERE user_id = ? AND unread = {} AND updated_at < {FROM_SECS}",
        legacy::unread::INBOX_READ,
        legacy::unread::INBOX_UNREAD
    );
    if repo.is_some() {
        sql.push_str(" AND list_type = ? AND list_id = ?");
    }
    let mut q = sqlx::query(AssertSqlSafe(sql)).bind(now.0).bind(user.0).bind(before.0);
    if let Some(r) = repo {
        q = q.bind(LIST_TYPE_REPOSITORY).bind(r.get());
    }
    let res = q.execute(&mut *c).await.map_err(se("notification_entries"))?;
    Ok(res.rows_affected() as usize)
}

// ---- settings and processed events ----------------------------------------

type SettingsTuple = (bool, bool, bool, bool, bool, bool, bool, bool, bool, bool, bool, bool, bool);

async fn settings_q(c: &mut MySqlConnection, user: UserId) -> Result<DeliverySettings, StorageError> {
    // The settings row id is the user id (`ActiveRecordSettingsStore#to_settings_id`,
    // lib/newsies/active_record_settings_store.rb:106-117).
    let row: Option<SettingsTuple> = sqlx::query_as(
        "SELECT notify_own_via_email, participating_web, participating_email, subscribed_web, subscribed_email, \
           notify_comment_email, notify_pull_request_review_email, notify_pull_request_push_email, \
           vulnerability_web, vulnerability_email, continuous_integration_email, continuous_integration_web, \
           continuous_integration_failures_only \
         FROM notification_user_settings WHERE id = ?",
    )
    .bind(user.0)
    .fetch_optional(&mut *c)
    .await
    .map_err(se("notification_user_settings"))?;
    // No row: `get_all` returns `Settings.new` (active_record_settings_store.rb:47-58);
    // the domain's default stands in for it (see the crate docs for the difference).
    Ok(match row {
        None => DeliverySettings::default(),
        Some(t) => legacy::settings(SettingsRow {
            notify_own_via_email: t.0,
            participating_web: t.1,
            participating_email: t.2,
            subscribed_web: t.3,
            subscribed_email: t.4,
            notify_comment_email: t.5,
            notify_pull_request_review_email: t.6,
            notify_pull_request_push_email: t.7,
            vulnerability_web: t.8,
            vulnerability_email: t.9,
            continuous_integration_email: t.10,
            continuous_integration_web: t.11,
            continuous_integration_failures_only: t.12,
        }),
    })
}

/// Inside a shared transaction the read locks the key (`FOR UPDATE`), so two
/// concurrent runs of the same event serialize: the loser waits, then either
/// sees the marker or fails with a deadlock and is retried.
async fn is_processed_q(c: &mut MySqlConnection, id: u64, lock: bool) -> Result<bool, StorageError> {
    let sql = if lock {
        "SELECT 1 FROM notification_processed_events WHERE event_id = ? FOR UPDATE"
    } else {
        "SELECT 1 FROM notification_processed_events WHERE event_id = ?"
    };
    let row: Option<i32> = sqlx::query_scalar(sql)
        .bind(id)
        .fetch_optional(&mut *c)
        .await
        .map_err(se("notification_processed_events"))?;
    Ok(row.is_some())
}

async fn mark_processed_q(c: &mut MySqlConnection, id: u64) -> Result<(), StorageError> {
    sqlx::query(
        "INSERT INTO notification_processed_events (event_id, processed_at) VALUES (?, UTC_TIMESTAMP(6)) \
         ON DUPLICATE KEY UPDATE event_id = event_id",
    )
    .bind(id)
    .execute(&mut *c)
    .await
    .map_err(se("notification_processed_events"))?;
    Ok(())
}

// ---- port impls -----------------------------------------------------------

impl SubscriptionStore for MysqlNotifyStore {
    fn thread_subscriptions<'a>(
        &'a self,
        thread: &'a ThreadRef,
    ) -> impl Future<Output = Result<Vec<ThreadSubscription>, StorageError>> + Send + 'a {
        async move {
            let mut g = self.main.get(false, "notification_thread_subscriptions").await?;
            thread_subscriptions_q(g.conn(), thread).await
        }
    }

    fn thread_subscription<'a>(
        &'a self,
        user: UserId,
        thread: &'a ThreadRef,
    ) -> impl Future<Output = Result<Option<ThreadSubscription>, StorageError>> + Send + 'a {
        async move {
            let mut g = self.main.get(false, "notification_thread_subscriptions").await?;
            thread_subscription_q(g.conn(), user, thread).await
        }
    }

    fn put_thread_subscription<'a>(&'a self, sub: ThreadSubscription) -> impl Future<Output = Result<(), StorageError>> + Send + 'a {
        async move {
            let mut g = self.main.get(true, "notification_thread_subscriptions").await?;
            put_thread_subscription_q(g.conn(), &sub).await?;
            g.finish().await
        }
    }

    fn delete_thread_subscription<'a>(
        &'a self,
        user: UserId,
        thread: &'a ThreadRef,
    ) -> impl Future<Output = Result<(), StorageError>> + Send + 'a {
        async move {
            let mut g = self.main.get(true, "notification_thread_subscriptions").await?;
            delete_thread_subscription_q(g.conn(), user, thread).await?;
            g.finish().await
        }
    }

    fn repository_subscription<'a>(
        &'a self,
        user: UserId,
        repo: RepoId,
    ) -> impl Future<Output = Result<RepositorySubscription, StorageError>> + Send + 'a {
        async move {
            let mut g = self.main.get(false, "notification_subscriptions").await?;
            repository_subscription_q(g.conn(), user, repo).await
        }
    }

    fn put_repository_subscription<'a>(
        &'a self,
        user: UserId,
        repo: RepoId,
        sub: RepositorySubscription,
    ) -> impl Future<Output = Result<(), StorageError>> + Send + 'a {
        async move {
            let mut g = self.main.get(true, "notification_subscriptions").await?;
            put_repository_subscription_q(g.conn(), user, repo, &sub).await?;
            g.finish().await
        }
    }

    fn thread_type_watchers<'a>(
        &'a self,
        repo: RepoId,
        thread_type: &'a ThreadType,
    ) -> impl Future<Output = Result<Vec<UserId>, StorageError>> + Send + 'a {
        async move {
            let mut g = self.main.get(false, "notification_thread_type_subscriptions").await?;
            thread_type_watchers_q(g.conn(), repo, thread_type).await
        }
    }

    fn list_subscribers<'a>(&'a self, repo: RepoId) -> impl Future<Output = Result<Vec<ListSubscriber>, StorageError>> + Send + 'a {
        async move {
            let mut g = self.main.get(false, "notification_subscriptions").await?;
            list_subscribers_q(g.conn(), repo).await
        }
    }
}

impl EntryStore for MysqlNotifyStore {
    fn entry<'a>(
        &'a self,
        user: UserId,
        summary: SummaryId,
    ) -> impl Future<Output = Result<Option<NotificationEntry>, StorageError>> + Send + 'a {
        async move {
            let mut g = self.entries.get(false, "notification_entries").await?;
            entry_q(g.conn(), user, summary).await
        }
    }

    fn put_entry<'a>(&'a self, entry: NotificationEntry) -> impl Future<Output = Result<(), StorageError>> + Send + 'a {
        async move {
            let mut g = self.entries.get(false, "notification_entries").await?;
            put_entry_q(g.conn(), &entry).await
        }
    }

    fn list<'a>(
        &'a self,
        user: UserId,
        filter: &'a ListFilter,
    ) -> impl Future<Output = Result<Vec<NotificationEntry>, StorageError>> + Send + 'a {
        async move {
            let mut g = self.entries.get(false, "notification_entries").await?;
            list_q(g.conn(), user, filter).await
        }
    }

    fn mark<'a>(
        &'a self,
        user: UserId,
        summaries: &'a [SummaryId],
        op: Mark,
        at: UnixTime,
    ) -> impl Future<Output = Result<(), StorageError>> + Send + 'a {
        async move {
            let mut g = self.entries.get(false, "notification_entries").await?;
            mark_q(g.conn(), user, summaries, op, at).await
        }
    }

    fn mark_all_read<'a>(
        &'a self,
        user: UserId,
        before: UnixTime,
        repo: Option<RepoId>,
        now: UnixTime,
    ) -> impl Future<Output = Result<usize, StorageError>> + Send + 'a {
        async move {
            let mut g = self.entries.get(false, "notification_entries").await?;
            mark_all_read_q(g.conn(), user, before, repo, now).await
        }
    }
}

impl SettingsStore for MysqlNotifyStore {
    fn settings(&self, user: UserId) -> impl Future<Output = Result<DeliverySettings, StorageError>> + Send + '_ {
        async move {
            let mut c = self.settings_pool.acquire().await.map_err(se("notification_user_settings"))?;
            settings_q(&mut c, user).await
        }
    }
}

/// Standalone (pool-backed), `mark` is its own statement, as the port
/// documents. Inside [`crate::notify::consumer::MysqlNotifyConsumer`] it shares the
/// run's transaction.
impl ProcessedEvents for MysqlNotifyStore {
    fn is_processed(&self, id: u64) -> impl Future<Output = Result<bool, StorageError>> + Send + '_ {
        async move {
            let lock = matches!(self.main, Conn::Tx(_));
            let mut g = self.main.get(false, "notification_processed_events").await?;
            is_processed_q(g.conn(), id, lock).await
        }
    }

    fn mark(&self, id: u64) -> impl Future<Output = Result<(), StorageError>> + Send + '_ {
        async move {
            let mut g = self.main.get(false, "notification_processed_events").await?;
            mark_processed_q(g.conn(), id).await
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_sql_binds_match_filter() {
        let f = ListFilter::default();
        let (sql, reasons) = list_sql(&f);
        assert!(sql.contains("unread = 1") && !sql.contains("reason IN") && reasons.is_empty());
        let f = ListFilter {
            unread_only: false,
            participating: true,
            since: Some(UnixTime(1)),
            before: Some(UnixTime(2)),
            repo: RepoId::new(3),
            ..ListFilter::default()
        };
        let (sql, reasons) = list_sql(&f);
        assert!(!sql.contains("unread ="));
        assert_eq!(reasons.len(), 10);
        assert!(reasons.contains(&"invitation") && !reasons.contains(&"push"));
        // user, list_type, reasons, since, before, repo, limit, offset
        assert_eq!(sql.matches('?').count(), 2 + reasons.len() + 2 + 1 + 2);
    }

    #[test]
    fn mark_statements() {
        assert_eq!(mark_set(Mark::Unread), "unread = 1");
        assert_eq!(mark_set(Mark::Done), "unread = 2");
        assert!(mark_set(Mark::Read).starts_with("unread = 0, last_read_at = DATE_ADD"));
    }

    #[test]
    fn legacy_int_columns() {
        assert_eq!(i32_id(5, "c").unwrap(), 5);
        assert!(i32_id(u64::from(u32::MAX), "c").is_err());
    }
}
