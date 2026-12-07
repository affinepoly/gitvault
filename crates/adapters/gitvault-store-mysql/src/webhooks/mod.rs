//! MySQL adapters for webhooks (schema domain `hooks`, `schemas/webhooks`).
//!
//! - [`hooks::MysqlHookStore`]: `gitvault_webhooks::consumer::HookStore`, plus
//!   load / save / delete, over the legacy `hooks`, `hook_config_attributes`
//!   and `hook_event_subscriptions` tables.
//! - [`deliveries::MysqlDeliveryLog`]: `DeliveryLog` over the new
//!   `hook_deliveries` table (legacy has none: Hookshot owned deliveries).
//! - [`processed::MysqlProcessedLog`]: the core `ProcessedLog` and the
//!   webhooks `ProcessedEvents` over the new `processed_events` table, with a
//!   transaction-scoped API so a marker commits with a same-database effect.
//! - [`queue::MysqlDeliveryQueue`]: the delivery queue over the new
//!   `hook_delivery_jobs` table; [`queue::MysqlHooks`]: hooks by id for the
//!   delivery worker.
//! - [`processed::MysqlDeadLetters`]: the core `DeadLetters` over the new
//!   `outbox_dead_letters` table.
//!
//! Legacy string discriminators are in [`legacy`], with citations. Unknown
//! values are storage errors, never guesses. The legacy hooks tables have no
//! integer enums.

pub mod deliveries;
pub mod hooks;
pub mod legacy;
pub mod processed;
pub mod queue;

pub use deliveries::MysqlDeliveryLog;
pub use hooks::{ConfigCodec, MysqlHookStore, CONFIG_COLUMN};
pub use processed::{MysqlDeadLetters, MysqlProcessedLog, WEBHOOKS_CONSUMER};
pub use queue::{MysqlDeliveryQueue, MysqlHooks};

pub use crate::map_error;

use gitvault_core::StorageError;

/// Shorthand for a `StorageError::Other` describing bad stored data.
pub(crate) fn bad_data(msg: impl Into<String>) -> StorageError {
    StorageError::Other(msg.into())
}

/// The webhooks ports report errors as strings.
pub(crate) fn port_error(e: StorageError) -> String {
    format!("{e:?}")
}
