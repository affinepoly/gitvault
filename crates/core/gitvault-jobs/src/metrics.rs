//! Counters as plain structs (fundamental 08, decision 11). The worker
//! increments [`Metrics`]; exporters read a [`MetricsSnapshot`]. No metrics
//! library is chosen yet (fundamental 09 decides naming and export).

use std::sync::atomic::{AtomicU64, Ordering};

macro_rules! counters {
    ($(#[$doc:meta])* $name:ident, $snap:ident { $($(#[$fdoc:meta])* $field:ident),* $(,)? }) => {
        $(#[$doc])*
        #[derive(Debug, Default)]
        pub struct $name {
            $($(#[$fdoc])* pub $field: AtomicU64,)*
        }

        /// A point-in-time copy of the counters.
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
        pub struct $snap {
            $(pub $field: u64,)*
        }

        impl $name {
            pub fn snapshot(&self) -> $snap {
                $snap { $($field: self.$field.load(Ordering::Relaxed),)* }
            }
        }
    };
}

counters!(
    /// Outbox worker counters, monotonic since start.
    Metrics, MetricsSnapshot {
        /// Worker passes.
        ticks,
        /// Records handed to the handlers (including redeliveries).
        dispatched,
        /// Rows marked published after every handler succeeded or dead-lettered.
        published,
        /// Retryable failures that scheduled another attempt.
        retried,
        /// Rows dead-lettered (permanent failure, attempt cap, or undecodable).
        dead_lettered,
        /// Rows that could not be decoded.
        undecodable,
        /// Partitions skipped because another worker holds the lease.
        lease_conflicts,
        /// Partitions whose lease was lost while working on them.
        leases_lost,
        /// Partitions skipped because their head event is backing off.
        backing_off,
        /// Storage errors from the source, lease, attempt or dead-letter stores.
        storage_errors,
    }
);

counters!(
    /// Reconciler counters.
    ReconcileMetrics, ReconcileSnapshot {
        ticks,
        /// Durable enqueues.
        enqueued,
        /// Enqueues that failed even after retries (logged; history stays missing).
        enqueue_failures,
        /// Items whose history row was already present.
        already_recorded,
        /// Items repaired; the evidence counters below say how.
        repaired,
        evidence_reflog,
        evidence_current_value,
        evidence_queue_only,
        retried,
        dead,
        storage_errors,
    }
);

pub(crate) fn inc(c: &AtomicU64) {
    c.fetch_add(1, Ordering::Relaxed);
}

pub(crate) fn add(c: &AtomicU64, n: u64) {
    c.fetch_add(n, Ordering::Relaxed);
}

/// Increments a counter; for adapters that share a metrics struct.
pub fn bump(c: &AtomicU64) {
    inc(c);
}
