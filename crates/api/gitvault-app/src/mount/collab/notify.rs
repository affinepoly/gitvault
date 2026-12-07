//! `gitvault-api-notify`: notifications, thread and repository
//! subscriptions, watchers.
//!
//! The crate refuses fine-grained and app credentials itself
//! (`allow_user_via_granular_actor: false`) but does not check classic
//! scopes; `super::dispatch` applies the roles' `scope: %w(notifications
//! repo)` (`notification_dashboard_reader`, `notification_reader`,
//! `roles.rb:3077-3085`) to every route but the watchers list and the
//! deprecated threads redirect.
//!
//! Notification summaries and their subjects belong to the domains that
//! produce notifications, which do not yet: [`NotifyLookups::summary`] and
//! `subject` find none, so threads are 404s and inboxes are empty.
//!
//! Subscriptions and entries are in memory, or in MySQL when persistence
//! has a pool ([`Stores::mysql`]).

use gitvault_api::repos::body::{repository_hash, HashOptions};
use gitvault_api::repos::ReposBackend;
use gitvault_core::StorageError;
use gitvault_notify::memory::{MemEntries, MemSubscriptions};
use gitvault_notify::ports::{EntryStore, SubscriptionStore};
use gitvault_notify::subscription::{ListSubscriber, RepositorySubscription, ThreadSubscription};
use gitvault_notify::thread::{ListFilter, Mark, NotificationEntry, Subject, SummaryId};
use gitvault_notify::{RepoId, ThreadRef, ThreadType, UnixTime, UserId};
use gitvault_store_mysql::notify::{MysqlNotifyStore, NotifyPools};
use sqlx::MySqlPool;
use gitvault_api_notify::{NotifyBackend, NotifyLookups, SummaryInfo};

use super::repo_row;
use crate::mount::people::simple_user_json;
use crate::state::Full;

/// The classic scopes the notification roles accept.
pub const SCOPES: &[&str] = &gitvault_api_notify::ACCEPTED_SCOPES;

/// Whether a path is served under the notification roles' scopes.
pub fn scoped(path: &str) -> bool {
    if path == "/notifications" || path.starts_with("/notifications/threads/") {
        return true;
    }
    let Some(rest) = path.strip_prefix("/repositories/") else { return false };
    matches!(rest.split_once('/').map(|(_, tail)| tail), Some("notifications" | "subscription"))
}

/// Thread and repository subscriptions.
pub enum AppSubscriptions {
    Memory(MemSubscriptions),
    Mysql(MysqlNotifyStore),
}

/// Notification entries (the inbox).
pub enum AppEntries {
    Memory(MemEntries),
    Mysql(MysqlNotifyStore),
}

pub struct Stores {
    pub subscriptions: AppSubscriptions,
    pub entries: AppEntries,
}

impl Default for Stores {
    fn default() -> Self {
        Self { subscriptions: AppSubscriptions::Memory(MemSubscriptions::default()), entries: AppEntries::Memory(MemEntries::default()) }
    }
}

impl Stores {
    /// The stores on MySQL: subscriptions in `notifications`
    /// (`schemas/notifications`), entries in `notifications_entries`.
    ///
    /// # Parameters:
    /// - `pool`: the pool holding every notifications keyspace.
    ///
    /// # Returns
    /// The stores.
    pub fn mysql(pool: &MySqlPool) -> Self {
        let store = MysqlNotifyStore::new(NotifyPools::single(pool.clone()));
        Self { subscriptions: AppSubscriptions::Mysql(store.clone()), entries: AppEntries::Mysql(store) }
    }
}

impl SubscriptionStore for AppSubscriptions {
    async fn thread_subscriptions<'a>(&'a self, thread: &'a ThreadRef) -> Result<Vec<ThreadSubscription>, StorageError> {
        match self {
            Self::Memory(m) => m.thread_subscriptions(thread).await,
            Self::Mysql(s) => s.thread_subscriptions(thread).await,
        }
    }

    async fn thread_subscription<'a>(&'a self, user: UserId, thread: &'a ThreadRef) -> Result<Option<ThreadSubscription>, StorageError> {
        match self {
            Self::Memory(m) => m.thread_subscription(user, thread).await,
            Self::Mysql(s) => s.thread_subscription(user, thread).await,
        }
    }

    async fn put_thread_subscription(&self, sub: ThreadSubscription) -> Result<(), StorageError> {
        match self {
            Self::Memory(m) => m.put_thread_subscription(sub).await,
            Self::Mysql(s) => s.put_thread_subscription(sub).await,
        }
    }

    async fn delete_thread_subscription<'a>(&'a self, user: UserId, thread: &'a ThreadRef) -> Result<(), StorageError> {
        match self {
            Self::Memory(m) => m.delete_thread_subscription(user, thread).await,
            Self::Mysql(s) => s.delete_thread_subscription(user, thread).await,
        }
    }

    async fn repository_subscription(&self, user: UserId, repo: RepoId) -> Result<RepositorySubscription, StorageError> {
        match self {
            Self::Memory(m) => m.repository_subscription(user, repo).await,
            Self::Mysql(s) => s.repository_subscription(user, repo).await,
        }
    }

    async fn put_repository_subscription(
        &self,
        user: UserId,
        repo: RepoId,
        sub: RepositorySubscription,
    ) -> Result<(), StorageError> {
        match self {
            Self::Memory(m) => m.put_repository_subscription(user, repo, sub).await,
            Self::Mysql(s) => s.put_repository_subscription(user, repo, sub).await,
        }
    }

    async fn thread_type_watchers<'a>(&'a self, repo: RepoId, thread_type: &'a ThreadType) -> Result<Vec<UserId>, StorageError> {
        match self {
            Self::Memory(m) => m.thread_type_watchers(repo, thread_type).await,
            Self::Mysql(s) => s.thread_type_watchers(repo, thread_type).await,
        }
    }

    async fn list_subscribers(&self, repo: RepoId) -> Result<Vec<ListSubscriber>, StorageError> {
        match self {
            Self::Memory(m) => m.list_subscribers(repo).await,
            Self::Mysql(s) => s.list_subscribers(repo).await,
        }
    }
}

impl EntryStore for AppEntries {
    async fn entry(&self, user: UserId, summary: SummaryId) -> Result<Option<NotificationEntry>, StorageError> {
        match self {
            Self::Memory(m) => m.entry(user, summary).await,
            Self::Mysql(s) => s.entry(user, summary).await,
        }
    }

    async fn put_entry(&self, entry: NotificationEntry) -> Result<(), StorageError> {
        match self {
            Self::Memory(m) => m.put_entry(entry).await,
            Self::Mysql(s) => s.put_entry(entry).await,
        }
    }

    async fn list<'a>(&'a self, user: UserId, filter: &'a ListFilter) -> Result<Vec<NotificationEntry>, StorageError> {
        match self {
            Self::Memory(m) => m.list(user, filter).await,
            Self::Mysql(s) => s.list(user, filter).await,
        }
    }

    async fn mark<'a>(&'a self, user: UserId, summaries: &'a [SummaryId], op: Mark, at: UnixTime) -> Result<(), StorageError> {
        match self {
            Self::Memory(m) => m.mark(user, summaries, op, at).await,
            Self::Mysql(s) => s.mark(user, summaries, op, at).await,
        }
    }

    async fn mark_all_read(
        &self,
        user: UserId,
        before: UnixTime,
        repo: Option<RepoId>,
        now: UnixTime,
    ) -> Result<usize, StorageError> {
        match self {
            Self::Memory(m) => m.mark_all_read(user, before, repo, now).await,
            Self::Mysql(s) => s.mark_all_read(user, before, repo, now).await,
        }
    }
}

impl NotifyLookups for Full {
    fn summary(&self, _id: SummaryId) -> Option<SummaryInfo> {
        None
    }
    fn subject(&self, _thread: &ThreadRef) -> Option<Subject> {
        None
    }
    fn simple_repository(&self, repo: RepoId) -> Option<String> {
        let r = repo_row(self, repo)?;
        let h = repository_hash(<Full as ReposBackend>::repos_config(self), &r, HashOptions::default());
        serde_json::to_string(&h).ok()
    }
    fn user(&self, user: UserId) -> Option<String> {
        let v = simple_user_json(self, user.0);
        (!v.is_null()).then(|| v.to_string())
    }
}

impl NotifyBackend for Full {
    type Api = Full;
    type Subscriptions = AppSubscriptions;
    type Entries = AppEntries;
    type Lookups = Full;

    fn api(&self) -> &Full {
        self
    }
    fn subscriptions(&self) -> &AppSubscriptions {
        &self.collab.notify.subscriptions
    }
    fn entries(&self) -> &AppEntries {
        &self.collab.notify.entries
    }
    fn lookups(&self) -> &Full {
        self
    }
    fn now(&self) -> UnixTime {
        UnixTime(Full::now(self))
    }
}
