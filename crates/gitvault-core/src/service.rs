//! The `UpdateRef` service: the ordering from fundamental 01.
//!
//! 1. authorize (no write)
//! 2. git compare-and-swap (external, idempotent by CAS)
//! 3. one database transaction: history + outbox
//!
//! If step 3 fails after step 2 succeeded, the command is handed to the
//! reconciler and the caller gets a `Retryable` error.

use crate::error::ServiceError;
use crate::auth::{Action, Authorizer, Decision, Principal};
use crate::ports::{OutboxEvent, PushRecord, ReconcileQueue, RefStore, Transactional};
use crate::refs::UpdateRef;

/// Proof that authorization passed. Only `authorize` can construct it, so the
/// write path cannot be reached without a decision (fundamental 07, decision 3).
#[derive(Debug)]
pub struct Authorized<T>(T);

impl<T> Authorized<T> {
    pub fn into_inner(self) -> T {
        self.0
    }
}

pub fn authorize<A: Authorizer>(
    authz: &A,
    principal: &Principal,
    cmd: UpdateRef,
) -> Result<Authorized<UpdateRef>, ServiceError> {
    match authz.decide(principal, Action::WriteRef, cmd.repo) {
        Decision::Allow => Ok(Authorized(cmd)),
        Decision::Deny => Err(ServiceError::Unauthorized),
    }
}

pub struct UpdateRefService<'a, R, T, Q, A> {
    pub refs: &'a R,
    pub tx: &'a T,
    pub reconcile: &'a Q,
    pub authz: &'a A,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Updated {
    pub repo: crate::ids::RepoId,
    pub ref_name: crate::refs::RefName,
    pub after: crate::refs::Oid,
}

impl<'a, R, T, Q, A> UpdateRefService<'a, R, T, Q, A>
where
    R: RefStore,
    T: Transactional,
    Q: ReconcileQueue,
    A: Authorizer,
{
    pub async fn update_ref(&self, principal: &Principal, cmd: UpdateRef) -> Result<Updated, ServiceError> {
        // 1. authorize: no write yet.
        let cmd = authorize(self.authz, principal, cmd)?.into_inner();

        // 2. git CAS. On RefMoved nothing was written anywhere, so return the conflict.
        self.refs.compare_and_swap(&cmd).await?;

        // 3. one transaction for history and outbox.
        let record = PushRecord {
            repo: cmd.repo,
            ref_name: cmd.name.clone(),
            before: cmd.expected_old.clone(),
            after: cmd.new.clone(),
        };
        let outbox = [OutboxEvent {
            kind: "ref.updated",
            repo: cmd.repo,
            ref_name: cmd.name.clone(),
            new_oid: cmd.new.clone(),
        }];

        match self.tx.commit_ref_update(&record, &outbox).await {
            Ok(()) => Ok(Updated { repo: cmd.repo, ref_name: cmd.name, after: cmd.new }),
            Err(e) => {
                // The git write already happened. Record the gap for repair and
                // report a retryable error, never a silent success.
                self.reconcile.enqueue(&cmd).await;
                Err(ServiceError::Storage(e))
            }
        }
    }
}
