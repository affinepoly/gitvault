//! Ports: the traits the service depends on. Adapters (git daemon, MySQL,
//! authorization service) implement these. Tests use the in-memory versions.

use std::future::Future;

use crate::error::{GitError, StorageError};
use crate::ids::RepoId;
use crate::refs::{Oid, RefName, UpdateRef};

/// A fact the database will record in the same transaction as the ref change
/// (fundamental 08). Carries ids, not payloads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutboxEvent {
    pub kind: &'static str,
    pub repo: RepoId,
    pub ref_name: RefName,
    pub new_oid: Oid,
}

/// The history rows written in the single transaction (fundamental 01, step 3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PushRecord {
    pub repo: RepoId,
    pub ref_name: RefName,
    pub before: Oid,
    pub after: Oid,
}

/// Git is the source of truth for refs (fundamental 01).
pub trait RefStore {
    /// Current value of a ref, or `None` if it does not exist.
    fn current<'a>(
        &'a self,
        repo: RepoId,
        name: &'a RefName,
    ) -> impl Future<Output = Result<Option<Oid>, GitError>> + Send + 'a;

    /// Atomically moves the ref from `expected_old` to `new`. Fails with
    /// `GitError::RefMoved` if the ref is not at `expected_old`; writes nothing then.
    fn compare_and_swap<'a>(
        &'a self,
        cmd: &'a UpdateRef,
    ) -> impl Future<Output = Result<(), GitError>> + Send + 'a;
}

/// The one database transaction for a ref update (fundamental 01, step 3).
/// Implementations must be all-or-nothing.
pub trait Transactional {
    fn commit_ref_update<'a>(
        &'a self,
        record: &'a PushRecord,
        outbox: &'a [OutboxEvent],
    ) -> impl Future<Output = Result<(), StorageError>> + Send + 'a;
}

/// Durable record that a git write succeeded but its database commit did not.
/// A reconciler repairs history from the ref reflog (fundamental 01, decision 6).
pub trait ReconcileQueue {
    fn enqueue<'a>(&'a self, cmd: &'a UpdateRef) -> impl Future<Output = ()> + Send + 'a;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    Allow,
    Deny,
}

/// Authorization (fundamental 07). The real one is a pure decision over a principal.
pub trait Authorizer {
    fn decide_ref_update(&self, cmd: &UpdateRef) -> Decision;
}
