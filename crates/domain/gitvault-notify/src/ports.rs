//! Storage and lookup ports. Async in the style of `gitvault_core::ports`.

use std::future::Future;

use gitvault_core::StorageError;

use crate::delivery::{DeliverySettings, Handler};
use crate::recipients::{ResolvedTeam, ThreadParticipants};
use crate::subscription::{ListSubscriber, RepositorySubscription, ThreadSubscription};
use crate::thread::{ListFilter, Mark, NotificationEntry, SummaryId};
use crate::{RepoId, ThreadRef, ThreadType, UnixTime, UserId};

/// Thread subscriptions and repository watching.
pub trait SubscriptionStore {
    /// Every thread subscription row of a thread, in storage order.
    fn thread_subscriptions<'a>(
        &'a self,
        thread: &'a ThreadRef,
    ) -> impl Future<Output = Result<Vec<ThreadSubscription>, StorageError>> + Send + 'a;

    fn thread_subscription<'a>(
        &'a self,
        user: UserId,
        thread: &'a ThreadRef,
    ) -> impl Future<Output = Result<Option<ThreadSubscription>, StorageError>> + Send + 'a;

    fn put_thread_subscription<'a>(
        &'a self,
        sub: ThreadSubscription,
    ) -> impl Future<Output = Result<(), StorageError>> + Send + 'a;

    fn delete_thread_subscription<'a>(
        &'a self,
        user: UserId,
        thread: &'a ThreadRef,
    ) -> impl Future<Output = Result<(), StorageError>> + Send + 'a;

    fn repository_subscription<'a>(
        &'a self,
        user: UserId,
        repo: RepoId,
    ) -> impl Future<Output = Result<RepositorySubscription, StorageError>> + Send + 'a;

    fn put_repository_subscription<'a>(
        &'a self,
        user: UserId,
        repo: RepoId,
        sub: RepositorySubscription,
    ) -> impl Future<Output = Result<(), StorageError>> + Send + 'a;

    /// Users with a custom watch on `thread_type` in `repo`.
    fn thread_type_watchers<'a>(
        &'a self,
        repo: RepoId,
        thread_type: &'a ThreadType,
    ) -> impl Future<Output = Result<Vec<UserId>, StorageError>> + Send + 'a;

    /// Users watching (`ignored = false`) or ignoring (`ignored = true`) `repo`.
    fn list_subscribers<'a>(
        &'a self,
        repo: RepoId,
    ) -> impl Future<Output = Result<Vec<ListSubscriber>, StorageError>> + Send + 'a;
}

/// Notification entries (the inbox).
pub trait EntryStore {
    fn entry<'a>(
        &'a self,
        user: UserId,
        summary: SummaryId,
    ) -> impl Future<Output = Result<Option<NotificationEntry>, StorageError>> + Send + 'a;

    fn put_entry<'a>(&'a self, entry: NotificationEntry) -> impl Future<Output = Result<(), StorageError>> + Send + 'a;

    fn list<'a>(
        &'a self,
        user: UserId,
        filter: &'a ListFilter,
    ) -> impl Future<Output = Result<Vec<NotificationEntry>, StorageError>> + Send + 'a;

    fn mark<'a>(
        &'a self,
        user: UserId,
        summaries: &'a [SummaryId],
        op: Mark,
        at: UnixTime,
    ) -> impl Future<Output = Result<(), StorageError>> + Send + 'a;

    fn mark_all_read<'a>(
        &'a self,
        user: UserId,
        before: UnixTime,
        repo: Option<RepoId>,
        now: UnixTime,
    ) -> impl Future<Output = Result<usize, StorageError>> + Send + 'a;
}

/// Per-user delivery settings.
pub trait SettingsStore {
    fn settings(&self, user: UserId) -> impl Future<Output = Result<DeliverySettings, StorageError>> + Send + '_;
}

/// Lookups owned by other domains (users, teams, issues).
pub trait Directory {
    /// A mentioned login that exists and may be notified.
    fn user_by_login<'a>(&'a self, login: &'a str) -> impl Future<Output = Result<Option<UserId>, StorageError>> + Send + 'a;

    /// A mentioned team and its members who can read `thread`.
    fn team<'a>(
        &'a self,
        org: &'a str,
        team: &'a str,
        thread: &'a ThreadRef,
    ) -> impl Future<Output = Result<Option<ResolvedTeam>, StorageError>> + Send + 'a;

    fn participants<'a>(
        &'a self,
        thread: &'a ThreadRef,
    ) -> impl Future<Output = Result<ThreadParticipants, StorageError>> + Send + 'a;

    /// The summary (API thread id) for a thread, created on first use
    /// (`NotificationSummary.fetch_and_update!`).
    fn summary_for<'a>(&'a self, thread: &'a ThreadRef) -> impl Future<Output = Result<SummaryId, StorageError>> + Send + 'a;
}

/// Idempotency for the outbox consumer (fundamental 08, decision 4).
///
/// `mark` runs after the effects. A database-backed implementation should
/// write it in the same transaction as the inbox writes (fundamental 08,
/// decision 4); until the stores share a transaction, a crash between the
/// effects and `mark` re-runs the event (at-least-once), never loses it.
pub trait ProcessedEvents {
    fn is_processed(&self, id: u64) -> impl Future<Output = Result<bool, StorageError>> + Send + '_;
    fn mark(&self, id: u64) -> impl Future<Output = Result<(), StorageError>> + Send + '_;
}

/// Hand-off to the email sender (a separate job).
pub trait Outgoing {
    fn send<'a>(
        &'a self,
        handler: Handler,
        user: UserId,
        summary: SummaryId,
        reason: crate::reason::Reason,
    ) -> impl Future<Output = Result<(), StorageError>> + Send + 'a;
}
