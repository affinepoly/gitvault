//! Shared worker state: partition leases and per-event attempt counts.
//!
//! Both live outside the worker process (MySQL in production), so several
//! worker processes cooperate: a lease says which process owns a partition
//! until it expires; an attempt row says how often an event failed and when
//! it may run again, so the attempt cap holds across processes and restarts.
//!
//! Times are the caller's clock ([`crate::Clock`]). Lease TTLs must be much
//! longer than the clock skew between workers (NTP keeps that in
//! milliseconds; TTLs are tens of seconds).

use std::fmt;
use std::future::Future;
use std::time::Duration;

use gitvault_core::error::StorageError;
use gitvault_core::outbox::{EventId, UnixMillis};
use gitvault_core::RepoId;

/// Max length of a partition key (`job_leases.partition_key` is `varchar(64)`).
pub const MAX_PARTITION_KEY_LEN: usize = 64;

/// What a lease covers. Repository partitions keep per-repository order
/// (fundamental 08, decision 3); a row that cannot be decoded has no
/// repository and is its own partition.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PartitionKey(String);

impl PartitionKey {
    pub fn repo(repo: RepoId) -> Self {
        Self(format!("repo:{}", repo.get()))
    }

    pub fn event(id: EventId) -> Self {
        Self(format!("event:{}", id.0))
    }

    /// A key for another queue (`reconcile:...`). At most
    /// [`MAX_PARTITION_KEY_LEN`] bytes.
    pub fn custom(raw: &str) -> Option<Self> {
        (!raw.is_empty() && raw.len() <= MAX_PARTITION_KEY_LEN).then(|| Self(raw.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for PartitionKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Partition leases. A lease is a row `(key, owner, expires_at)`; it is free
/// when absent, expired, or owned by the caller.
pub trait LeaseStore {
    /// Takes every free key in `keys` for `owner` until `now + ttl` and returns
    /// the keys taken. Keys held by a live lease of another owner, or locked
    /// by a concurrent `acquire`, are skipped, never waited for.
    fn acquire<'a>(
        &'a self,
        keys: &'a [PartitionKey],
        owner: &'a str,
        ttl: Duration,
        now: UnixMillis,
    ) -> impl Future<Output = Result<Vec<PartitionKey>, StorageError>> + Send + 'a;

    /// Extends a lease the caller still holds. `false` if it was lost (expired
    /// and taken by someone else); the caller must stop working on the key.
    fn renew<'a>(
        &'a self,
        key: &'a PartitionKey,
        owner: &'a str,
        ttl: Duration,
        now: UnixMillis,
    ) -> impl Future<Output = Result<bool, StorageError>> + Send + 'a;

    /// Gives a lease back. A no-op if `owner` no longer holds it.
    fn release<'a>(&'a self, key: &'a PartitionKey, owner: &'a str) -> impl Future<Output = Result<(), StorageError>> + Send + 'a;
}

/// Failure history of one event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RetryState {
    /// Failed attempts so far.
    pub attempts: u32,
    /// The event may not run before this time.
    pub next_attempt_at: UnixMillis,
    pub last_error: String,
}

/// Attempt counts per outbox event. Only the holder of the event's partition
/// lease writes them.
pub trait AttemptStore {
    fn get(&self, id: EventId) -> impl Future<Output = Result<Option<RetryState>, StorageError>> + Send + '_;

    /// Stores the state after a failed attempt (upsert).
    fn record_failure<'a>(
        &'a self,
        id: EventId,
        key: &'a PartitionKey,
        state: &'a RetryState,
    ) -> impl Future<Output = Result<(), StorageError>> + Send + 'a;

    /// Forgets an event once it is published or dead-lettered.
    fn clear(&self, id: EventId) -> impl Future<Output = Result<(), StorageError>> + Send + '_;
}

impl<T: LeaseStore + Sync> LeaseStore for std::sync::Arc<T> {
    fn acquire<'a>(
        &'a self,
        keys: &'a [PartitionKey],
        owner: &'a str,
        ttl: Duration,
        now: UnixMillis,
    ) -> impl Future<Output = Result<Vec<PartitionKey>, StorageError>> + Send + 'a {
        (**self).acquire(keys, owner, ttl, now)
    }
    fn renew<'a>(
        &'a self,
        key: &'a PartitionKey,
        owner: &'a str,
        ttl: Duration,
        now: UnixMillis,
    ) -> impl Future<Output = Result<bool, StorageError>> + Send + 'a {
        (**self).renew(key, owner, ttl, now)
    }
    fn release<'a>(&'a self, key: &'a PartitionKey, owner: &'a str) -> impl Future<Output = Result<(), StorageError>> + Send + 'a {
        (**self).release(key, owner)
    }
}

impl<T: AttemptStore + Sync> AttemptStore for std::sync::Arc<T> {
    fn get(&self, id: EventId) -> impl Future<Output = Result<Option<RetryState>, StorageError>> + Send + '_ {
        (**self).get(id)
    }
    fn record_failure<'a>(
        &'a self,
        id: EventId,
        key: &'a PartitionKey,
        state: &'a RetryState,
    ) -> impl Future<Output = Result<(), StorageError>> + Send + 'a {
        (**self).record_failure(id, key, state)
    }
    fn clear(&self, id: EventId) -> impl Future<Output = Result<(), StorageError>> + Send + '_ {
        (**self).clear(id)
    }
}
