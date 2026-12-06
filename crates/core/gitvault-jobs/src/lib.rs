//! Background job runtime (fundamentals 05 and 08).
//!
//! - [`runtime::OutboxWorker`]: the production relay. It processes the
//!   outbox per partition (one partition per repository), so a repository
//!   whose event keeps failing stalls only itself. It is generic over the
//!   core ports `OutboxSource`, `Handlers` (tuples of `OutboxHandler`),
//!   `DeadLetters`, plus this crate's [`state::LeaseStore`] and
//!   [`state::AttemptStore`].
//! - [`retry::RetryPolicy`]: capped exponential backoff with jitter, and the
//!   attempt cap after which an event is dead-lettered (decision 7: a job
//!   that cannot run is dead-lettered, never discarded).
//! - [`state`]: partition leases (rows with an expiry, so two worker
//!   processes never handle the same partition, and so never the same row,
//!   at once) and per-event attempt counts. In-memory versions are in
//!   [`memory`]; MySQL versions are in `gitvault-store-mysql::jobs`.
//! - [`reconcile`]: the reconciler of fundamental 01 decision 6. A git write
//!   that succeeded but whose database commit failed is queued; the
//!   reconciler re-reads the ref and its reflog and writes the missing
//!   history row and outbox event through the core `Transactional` port.
//! - [`shutdown::Shutdown`]: graceful shutdown. Workers stop taking new work,
//!   let in-flight handlers finish (up to a grace period) and return.
//! - [`metrics`]: counters as plain structs.

pub mod clock;
pub mod memory;
pub mod metrics;
pub mod reconcile;
pub mod retry;
pub mod runtime;
pub mod shared;
pub mod shutdown;
pub mod state;

pub use clock::{Clock, ManualClock, SystemClock};
pub use metrics::{Metrics, MetricsSnapshot};
pub use retry::RetryPolicy;
pub use runtime::{OutboxWorker, TickReport, Toggle, WorkerConfig};
pub use shared::Shared;
pub use shutdown::Shutdown;
pub use state::{AttemptStore, LeaseStore, PartitionKey, RetryState};
