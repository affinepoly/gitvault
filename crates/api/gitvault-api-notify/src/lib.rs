//! Notification endpoints over `gitvault-notify`, ported from
//! `app/api/notifications.rb` (inbox, threads, thread and repository
//! subscriptions) and `app/api/repository_activity_subscriptions.rb`
//! (watchers of a repository).
//!
//! Repository paths are the internal `/repositories/{id}/...` form, as in
//! `gitvault-api`. Mount with
//! `.merge(gitvault_api_notify::routes::<B>().with_state(backend))`.
//!
//! [`NotifyBackend`] gives the domain stores, a lookup port for things owned
//! by other domains ([`NotifyLookups`]: summaries, subjects, repository and
//! user hashes), and the `gitvault_api::Backend` whose authenticator,
//! authorizer and repository directory the shared request helpers use.
//! [`memory::MemNotify`] is the in-memory backend for tests.

mod handlers;
pub mod json;
pub mod memory;
pub mod time;

/// The domain crate, re-exported so the assembled application can name
/// its stores and types.
pub use gitvault_notify;

use std::sync::Arc;

use axum::routing::get;
use axum::Router;

use gitvault_notify::ports::{EntryStore, SubscriptionStore};
use gitvault_notify::thread::{Subject, SummaryId};
use gitvault_notify::{RepoId, ThreadRef, UnixTime, UserId};

/// Legacy `Api::Notifications::Scopes` (notifications.rb:18).
pub const ACCEPTED_SCOPES: [&str; 2] = ["notifications", "repo"];
/// Legacy `poll_interval` override (notifications.rb:655).
pub const POLL_INTERVAL: &str = "60";

/// A notification summary (`NotificationSummary`, the API's thread), as
/// `find_rollup_summary_by_id` returns it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SummaryInfo {
    pub id: SummaryId,
    pub thread: ThreadRef,
    pub updated_at: UnixTime,
}

/// Lookups owned by other domains. JSON values are complete objects in the
/// legacy serializer's field order.
pub trait NotifyLookups: Send + Sync {
    /// `find_rollup_summary_by_id` (notifications.rb:545).
    fn summary(&self, id: SummaryId) -> Option<SummaryInfo>;
    /// The subject of a thread (`rollup_summary_thread_hash`,
    /// serializer/notifications_dependency.rb:136-155). URLs are absolute.
    fn subject(&self, thread: &ThreadRef) -> Option<Subject>;
    /// `simple_repository_hash` (serializer/repositories_dependency.rb:85).
    /// Must contain `url`. `None` drops the notification, as legacy does
    /// when the repository is gone (notifications_dependency.rb:54).
    fn simple_repository(&self, repo: RepoId) -> Option<String>;
    /// `user_hash` for watcher lists.
    fn user(&self, user: UserId) -> Option<String>;
}

/// Everything the notification endpoints need.
pub trait NotifyBackend: Send + Sync + 'static {
    /// Authentication, authorization and the repository directory.
    type Api: gitvault_api::Backend;
    type Subscriptions: SubscriptionStore + Send + Sync;
    type Entries: EntryStore + Send + Sync;
    type Lookups: NotifyLookups;

    fn api(&self) -> &Self::Api;
    fn subscriptions(&self) -> &Self::Subscriptions;
    fn entries(&self) -> &Self::Entries;
    fn lookups(&self) -> &Self::Lookups;
    fn now(&self) -> UnixTime;
}

/// The routes. Legacy operation ids in comments.
pub fn routes<B: NotifyBackend>() -> Router<Arc<B>> {
    use handlers as h;
    Router::new()
        // activity/list-notifications-for-authenticated-user, activity/mark-notifications-as-read
        .route("/notifications", get(h::list::<B>).put(h::mark_all::<B>))
        // deprecated redirect
        .route("/notifications/threads", get(h::threads_redirect::<B>))
        // activity/get-thread, activity/mark-thread-as-read (PATCH, POST), activity/mark-thread-as-done
        .route(
            "/notifications/threads/{thread_id}",
            get(h::get_thread::<B>)
                .patch(h::mark_thread_read::<B>)
                .post(h::mark_thread_read::<B>)
                .delete(h::mark_thread_done::<B>),
        )
        // activity/{get,set,delete}-thread-subscription
        .route(
            "/notifications/threads/{thread_id}/subscription",
            get(h::get_thread_subscription::<B>)
                .put(h::set_thread_subscription::<B>)
                .delete(h::delete_thread_subscription::<B>),
        )
        // activity/list-repo-notifications-for-authenticated-user, activity/mark-repo-notifications-as-read
        .route("/repositories/{id}/notifications", get(h::list_repo::<B>).put(h::mark_repo::<B>))
        // activity/{get,set,delete}-repo-subscription
        .route(
            "/repositories/{id}/subscription",
            get(h::get_repo_subscription::<B>)
                .put(h::set_repo_subscription::<B>)
                .delete(h::delete_repo_subscription::<B>),
        )
        // activity/list-watchers-for-repo
        .route("/repositories/{id}/subscribers", get(h::watchers::<B>))
}
