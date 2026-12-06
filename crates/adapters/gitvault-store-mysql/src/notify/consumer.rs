//! [`MysqlNotifyConsumer`]: runs `gitvault_notify::consumer::Consumer` with
//! the subscription writes, the inbox writes and the processed marker in one
//! transaction when they live in the same database.
//!
//! The domain port (`ProcessedEvents`) writes the marker as a separate call
//! after the effects. This wrapper closes the gap without changing the port:
//! it opens a transaction, hands the domain consumer stores bound to it, and
//! commits only after `Consumer::handle` returns `Ok`. Any error drops the
//! transaction (rollback), so the effects and the marker land together or not
//! at all.
//!
//! - Same database ([`NotifyPools::single`]): subscriptions, entries and the
//!   marker share one transaction. Exactly-once for the database effects.
//! - Separate `notifications_entries` database: two transactions. The entries
//!   one commits first, then the `notifications` one (subscriptions + marker).
//!   A crash in between re-runs the event; the entry upserts converge (an
//!   existing row with `updated_at >= event_time` keeps its state,
//!   `apply_delivery`), so this stays at-least-once without duplicates in the inbox.
//!
//! Outside every transaction: settings reads (pool), the `Directory` (other
//! domains; `summary_for` writes `notification_summaries` itself) and the
//! `Outgoing` email hand-off. An email handed off before a rollback is sent
//! again on retry (domain gap, see the crate docs).

use std::sync::Arc;

use gitvault_core::StorageError;
use gitvault_notify::consumer::{Consumer, NotifyEvent, Outcome};
use gitvault_notify::ports::{Directory, Outgoing};
use gitvault_notify::UnixTime;
use tokio::sync::Mutex;

use crate::notify::store::{Conn, MysqlNotifyStore, SharedTx};
use crate::notify::{se, NotifyPools};

pub struct MysqlNotifyConsumer {
    pools: NotifyPools,
    /// See `gitvault_notify::delivery::DeliveryContext::enterprise`.
    pub enterprise: bool,
}

impl MysqlNotifyConsumer {
    pub fn new(pools: NotifyPools, enterprise: bool) -> Self {
        MysqlNotifyConsumer { pools, enterprise }
    }

    pub async fn handle<D, O>(&self, ev: &NotifyEvent, now: UnixTime, directory: &D, outgoing: &O) -> Result<Outcome, StorageError>
    where
        D: Directory + Sync,
        O: Outgoing + Sync,
    {
        let main: SharedTx = Arc::new(Mutex::new(self.pools.notifications.begin().await.map_err(se("transaction"))?));
        let entries: Option<SharedTx> = if self.pools.shared {
            None
        } else {
            Some(Arc::new(Mutex::new(self.pools.entries.begin().await.map_err(se("transaction"))?)))
        };
        let store = MysqlNotifyStore {
            main: Conn::Tx(main.clone()),
            entries: Conn::Tx(entries.clone().unwrap_or_else(|| main.clone())),
            settings_pool: self.pools.notifications.clone(),
            summaries: self.pools.summaries.clone(),
        };
        let outcome = Consumer {
            subs: &store,
            entries: &store,
            settings: &store,
            directory,
            processed: &store,
            outgoing,
            enterprise: self.enterprise,
        }
        .handle(ev, now)
        .await?;
        drop(store);
        if matches!(outcome, Outcome::Duplicate) {
            // Nothing was written; dropping rolls back and releases the lock.
            return Ok(outcome);
        }
        if let Some(entries) = entries {
            into_tx(entries)?.commit().await.map_err(se("commit"))?;
        }
        into_tx(main)?.commit().await.map_err(se("commit"))?;
        Ok(outcome)
    }
}

fn into_tx(tx: SharedTx) -> Result<sqlx::Transaction<'static, sqlx::MySql>, StorageError> {
    Arc::try_unwrap(tx)
        .map(Mutex::into_inner)
        .map_err(|_| StorageError::Other("notify consumer: transaction still borrowed at commit".into()))
}
