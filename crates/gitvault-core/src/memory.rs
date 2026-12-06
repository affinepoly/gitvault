//! In-memory adapters for tests. They model the contracts exactly enough to
//! check the service ordering: CAS semantics, all-or-nothing commits, and
//! reconcile hand-off.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::future::Future;

use crate::error::{GitError, StorageError};
use crate::ids::RepoId;
use crate::ports::{Authorizer, Decision, OutboxEvent, PushRecord, ReconcileQueue, RefStore, Transactional};
use crate::refs::{Oid, RefName, UpdateRef};

#[derive(Default)]
pub struct MemRefs {
    refs: RefCell<HashMap<(RepoId, String), Oid>>,
    pub cas_calls: Cell<u32>,
}

impl MemRefs {
    pub fn set(&self, repo: RepoId, name: &RefName, oid: Oid) {
        self.refs.borrow_mut().insert((repo, name.as_str().to_owned()), oid);
    }
}

impl MemRefs {
    pub fn get(&self, repo: RepoId, name: &RefName) -> Option<Oid> {
        self.refs.borrow().get(&(repo, name.as_str().to_owned())).cloned()
    }

    fn cas_now(&self, cmd: &UpdateRef) -> Result<(), GitError> {
        self.cas_calls.set(self.cas_calls.get() + 1);
        let key = (cmd.repo, cmd.name.as_str().to_owned());
        let mut refs = self.refs.borrow_mut();
        let actual = refs.get(&key).cloned();
        let expected: Option<Oid> = if cmd.is_create() { None } else { Some(cmd.expected_old.clone()) };
        if actual != expected {
            return Err(GitError::RefMoved { actual });
        }
        if cmd.is_delete() {
            refs.remove(&key);
        } else {
            refs.insert(key, cmd.new.clone());
        }
        Ok(())
    }
}

impl RefStore for MemRefs {
    fn current<'a>(
        &'a self,
        repo: RepoId,
        name: &'a RefName,
    ) -> impl Future<Output = Result<Option<Oid>, GitError>> + Send + 'a {
        std::future::ready(Ok(self.get(repo, name)))
    }

    fn compare_and_swap<'a>(
        &'a self,
        cmd: &'a UpdateRef,
    ) -> impl Future<Output = Result<(), GitError>> + Send + 'a {
        std::future::ready(self.cas_now(cmd))
    }
}

#[derive(Default)]
pub struct MemDb {
    pub fail_with: RefCell<Option<StorageError>>,
    pub records: RefCell<Vec<PushRecord>>,
    pub outbox: RefCell<Vec<OutboxEvent>>,
}

impl MemDb {
    fn commit_now(&self, record: &PushRecord, outbox: &[OutboxEvent]) -> Result<(), StorageError> {
        // All-or-nothing: check failure before any write.
        if let Some(e) = self.fail_with.borrow_mut().take() {
            return Err(e);
        }
        self.records.borrow_mut().push(record.clone());
        self.outbox.borrow_mut().extend_from_slice(outbox);
        Ok(())
    }
}

impl Transactional for MemDb {
    fn commit_ref_update<'a>(
        &'a self,
        record: &'a PushRecord,
        outbox: &'a [OutboxEvent],
    ) -> impl Future<Output = Result<(), StorageError>> + Send + 'a {
        std::future::ready(self.commit_now(record, outbox))
    }
}

#[derive(Default)]
pub struct MemReconcile {
    pub queued: RefCell<Vec<UpdateRef>>,
}

impl ReconcileQueue for MemReconcile {
    fn enqueue<'a>(&'a self, cmd: &'a UpdateRef) -> impl Future<Output = ()> + Send + 'a {
        self.queued.borrow_mut().push(cmd.clone());
        std::future::ready(())
    }
}

pub struct AllowAll;

impl Authorizer for AllowAll {
    fn decide_ref_update(&self, _cmd: &UpdateRef) -> Decision {
        Decision::Allow
    }
}

pub struct DenyAll;

impl Authorizer for DenyAll {
    fn decide_ref_update(&self, _cmd: &UpdateRef) -> Decision {
        Decision::Deny
    }
}
