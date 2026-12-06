//! [`Shared`]: an `Arc` that implements the core ports.
//!
//! Workers run partitions on spawned tasks, so their ports must be
//! `'static`. The core implements its ports for `&T` but not for `Arc<T>`,
//! and this crate may not add that impl (orphan rule), so `Shared<T>`
//! forwards them. It also lets a test keep a handle on a store the worker
//! owns.

use std::future::Future;
use std::ops::Deref;
use std::sync::Arc;
use std::time::Duration;

use gitvault_core::error::{GitError, StorageError};
use gitvault_core::outbox::{
    DeadLetters, EventId, HandlerError, OutboxHandler, OutboxRecord, OutboxSource, ProcessedLog, Undecodable, UnixMillis,
};
use gitvault_core::ports::{OutboxEnvelope, PushRecord, ReconcileQueue, RefStore, Transactional};
use gitvault_core::refs::{Oid, RefName, UpdateRef};
use gitvault_core::RepoId;

use crate::reconcile::{HistoryLookup, ReconcileItem, ReconcileStore, RefLog, ReflogEntry};

pub struct Shared<T>(pub Arc<T>);

impl<T> Shared<T> {
    pub fn new(inner: T) -> Self {
        Self(Arc::new(inner))
    }
}

impl<T> Clone for Shared<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<T> Deref for Shared<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.0
    }
}

type Fetched = Vec<Result<OutboxRecord, Undecodable>>;

impl<T: OutboxSource + Send + Sync> OutboxSource for Shared<T> {
    fn fetch_unpublished(&self, limit: usize) -> impl Future<Output = Result<Fetched, StorageError>> + Send + '_ {
        self.0.fetch_unpublished(limit)
    }
    fn mark_published(&self, id: EventId) -> impl Future<Output = Result<(), StorageError>> + Send + '_ {
        self.0.mark_published(id)
    }
}

impl<T: DeadLetters + Send + Sync> DeadLetters for Shared<T> {
    fn dead_letter<'a>(&'a self, id: EventId, reason: &'a str) -> impl Future<Output = Result<(), StorageError>> + Send + 'a {
        self.0.dead_letter(id, reason)
    }
}

impl<T: ProcessedLog + Send + Sync> ProcessedLog for Shared<T> {
    fn is_processed<'a>(&'a self, consumer: &'a str, id: EventId) -> impl Future<Output = Result<bool, StorageError>> + Send + 'a {
        self.0.is_processed(consumer, id)
    }
    fn mark<'a>(&'a self, consumer: &'a str, id: EventId) -> impl Future<Output = Result<(), StorageError>> + Send + 'a {
        self.0.mark(consumer, id)
    }
}

impl<T: OutboxHandler + Send + Sync> OutboxHandler for Shared<T> {
    fn name(&self) -> &'static str {
        self.0.name()
    }
    fn handle<'a>(&'a self, record: &'a OutboxRecord) -> impl Future<Output = Result<(), HandlerError>> + Send + 'a {
        self.0.handle(record)
    }
}

impl<T: RefStore + Send + Sync> RefStore for Shared<T> {
    fn current<'a>(&'a self, repo: RepoId, name: &'a RefName) -> impl Future<Output = Result<Option<Oid>, GitError>> + Send + 'a {
        self.0.current(repo, name)
    }
    fn compare_and_swap<'a>(&'a self, cmd: &'a UpdateRef) -> impl Future<Output = Result<(), GitError>> + Send + 'a {
        self.0.compare_and_swap(cmd)
    }
}

impl<T: Transactional + Send + Sync> Transactional for Shared<T> {
    fn commit_ref_update<'a>(
        &'a self,
        record: &'a PushRecord,
        outbox: &'a [OutboxEnvelope],
    ) -> impl Future<Output = Result<(), StorageError>> + Send + 'a {
        self.0.commit_ref_update(record, outbox)
    }
}

impl<T: ReconcileQueue + Send + Sync> ReconcileQueue for Shared<T> {
    fn enqueue<'a>(&'a self, cmd: &'a UpdateRef) -> impl Future<Output = ()> + Send + 'a {
        self.0.enqueue(cmd)
    }
}

// This crate's ports.

impl<T: ReconcileStore + Sync> ReconcileStore for Shared<T> {
    fn claim<'a>(
        &'a self,
        owner: &'a str,
        limit: usize,
        ttl: Duration,
        now: UnixMillis,
    ) -> impl Future<Output = Result<Vec<ReconcileItem>, StorageError>> + Send + 'a {
        self.0.claim(owner, limit, ttl, now)
    }
    fn complete<'a>(&'a self, id: u64, owner: &'a str, outcome: &'a str) -> impl Future<Output = Result<(), StorageError>> + Send + 'a {
        self.0.complete(id, owner, outcome)
    }
    fn retry_later<'a>(
        &'a self,
        id: u64,
        owner: &'a str,
        attempts: u32,
        next_attempt_at: UnixMillis,
        error: &'a str,
    ) -> impl Future<Output = Result<(), StorageError>> + Send + 'a {
        self.0.retry_later(id, owner, attempts, next_attempt_at, error)
    }
    fn dead<'a>(&'a self, id: u64, owner: &'a str, reason: &'a str) -> impl Future<Output = Result<(), StorageError>> + Send + 'a {
        self.0.dead(id, owner, reason)
    }
}

impl<T: HistoryLookup + Sync> HistoryLookup for Shared<T> {
    fn has_record<'a>(
        &'a self,
        record: &'a PushRecord,
        since: UnixMillis,
    ) -> impl Future<Output = Result<bool, StorageError>> + Send + 'a {
        self.0.has_record(record, since)
    }
}

impl<T: RefLog + Sync> RefLog for Shared<T> {
    fn entries<'a>(
        &'a self,
        repo: RepoId,
        name: &'a RefName,
    ) -> impl Future<Output = Result<Option<Vec<ReflogEntry>>, GitError>> + Send + 'a {
        self.0.entries(repo, name)
    }
}
