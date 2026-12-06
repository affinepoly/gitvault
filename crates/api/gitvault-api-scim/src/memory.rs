//! An in-memory backend for tests.

use std::sync::atomic::{AtomicI64, Ordering};

use gitvault_audit::MemAuditLog;
use gitvault_orgs::MemOrgStore;
use gitvault_sso::access::MemAccountGrants;
use gitvault_sso::memory::{MemDirectory, MemFacts, MemInvitations, MemSso};

use crate::ScimBackend;

pub struct MemScim<A> {
    pub api: A,
    pub orgs: MemOrgStore,
    pub sso: MemSso,
    pub facts: MemFacts,
    pub directory: MemDirectory,
    pub invitations: MemInvitations,
    pub policy: MemAccountGrants,
    pub audit: MemAuditLog,
    pub now: AtomicI64,
}

impl<A> MemScim<A> {
    pub fn new(api: A) -> Self {
        Self {
            api,
            orgs: MemOrgStore::default(),
            sso: MemSso::new(),
            facts: MemFacts::default(),
            directory: MemDirectory::default(),
            invitations: MemInvitations::default(),
            policy: MemAccountGrants::default(),
            audit: MemAuditLog::default(),
            now: AtomicI64::new(1_700_000_000),
        }
    }
}

impl<A: gitvault_api::Backend> ScimBackend for MemScim<A> {
    type Api = A;
    type Orgs = MemOrgStore;
    type Sso = MemSso;
    type Facts = MemFacts;
    type Directory = MemDirectory;
    type Invitations = MemInvitations;
    type Policy = MemAccountGrants;
    type Audit = MemAuditLog;

    fn api(&self) -> &A {
        &self.api
    }
    fn orgs(&self) -> &MemOrgStore {
        &self.orgs
    }
    fn sso(&self) -> &MemSso {
        &self.sso
    }
    fn facts(&self) -> &MemFacts {
        &self.facts
    }
    fn directory(&self) -> &MemDirectory {
        &self.directory
    }
    fn invitations(&self) -> &MemInvitations {
        &self.invitations
    }
    fn policy(&self) -> &MemAccountGrants {
        &self.policy
    }
    fn audit(&self) -> &MemAuditLog {
        &self.audit
    }
    fn now(&self) -> i64 {
        self.now.load(Ordering::Relaxed)
    }
}
