//! MySQL adapters for the `gitvault-notify` ports, reading and writing the
//! legacy newsies tables in place:
//!
//! - [`store::MysqlNotifyStore`]: `SubscriptionStore` over
//!   `notification_thread_subscriptions`, `notification_subscription_events`,
//!   `notification_subscriptions` and `notification_thread_type_subscriptions`;
//!   `SettingsStore` over `notification_user_settings`; `ProcessedEvents` over
//!   the rewrite-owned `notification_processed_events` (all keyspace
//!   `notifications`, `schemas/notifications/`); `EntryStore` over
//!   `notification_entries` (keyspace `notifications_entries`, not yet in
//!   `schemas/`); and an inherent `summary_for` over `notification_summaries`
//!   (keyspace `notifications_summaries`, not yet in `schemas/`).
//! - [`consumer::MysqlNotifyConsumer`]: the domain outbox consumer with its
//!   effects and processed marker in one transaction per database.
//!
//! Every legacy enum, discriminator and key format is in [`legacy`], with its
//! definition cited. Unknown values are storage errors, never guesses.
//!
//! Only `list_type = 'Repository'` rows are read or written; the ports are
//! repository-scoped.
//!
//! Missing `notification_user_settings` row: legacy returns `Settings.new`
//! (empty participating/subscribed handler lists, CI failures-only on,
//! lib/newsies/settings.rb:44-58); this adapter returns
//! `DeliverySettings::default()`, the domain's documented stand-in (email on
//! for both groups, CI failures-only off).

pub mod consumer;
pub mod legacy;
pub mod store;

pub use consumer::MysqlNotifyConsumer;
pub use gitvault_store_mysql::map_error;
pub use store::MysqlNotifyStore;

use gitvault_core::StorageError;
use sqlx::MySqlPool;

/// One pool per keyspace (fundamental 03).
#[derive(Clone)]
pub struct NotifyPools {
    pub notifications: MySqlPool,
    pub entries: MySqlPool,
    pub summaries: MySqlPool,
    /// `notifications` and `entries` are the same database, so the consumer
    /// runs both in one transaction. Set by [`NotifyPools::single`]; pools
    /// cannot tell whether they point at the same database.
    pub shared: bool,
}

impl NotifyPools {
    /// All three keyspaces in one database.
    pub fn single(pool: MySqlPool) -> Self {
        NotifyPools { notifications: pool.clone(), entries: pool.clone(), summaries: pool, shared: true }
    }

    /// Separate databases: the consumer commits entries, then subscriptions + marker.
    pub fn split(notifications: MySqlPool, entries: MySqlPool, summaries: MySqlPool) -> Self {
        NotifyPools { notifications, entries, summaries, shared: false }
    }
}

/// Shorthand for a `StorageError::Other` describing bad legacy data.
pub(crate) fn bad_data(msg: impl Into<String>) -> StorageError {
    StorageError::Other(msg.into())
}

pub(crate) fn se(table: &'static str) -> impl Fn(sqlx::Error) -> StorageError {
    move |e| map_error(&e, table)
}
