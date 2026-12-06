//! An in-memory backend for tests.

use std::collections::BTreeSet;
use std::future::{ready, Future};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Mutex;

use gitvault_audit::MemAuditLog;
use gitvault_core::StorageError;
use gitvault_orgs::{BusinessId, MemOrgStore, UserId};
use gitvault_sso::access::MemAccountGrants;
use gitvault_sso::memory::{MemCredentialDirectory, MemDirectory, MemFacts, MemSso};

use crate::{EnterpriseMembers, RemovalError, SsoBackend, SsoSettings};

/// Unaffiliated enterprise members.
#[derive(Default)]
pub struct MemEnterpriseMembers {
    pub unaffiliated: Mutex<BTreeSet<(BusinessId, UserId)>>,
    /// The next removal fails with this message.
    pub fail_next: Mutex<Option<String>>,
}

impl EnterpriseMembers for MemEnterpriseMembers {
    fn exclusive_unaffiliated_member(
        &self,
        business: BusinessId,
        user: UserId,
    ) -> impl Future<Output = Result<bool, StorageError>> + Send + '_ {
        ready(Ok(self.unaffiliated.lock().unwrap().contains(&(business, user))))
    }

    fn remove_self(&self, business: BusinessId, user: UserId) -> impl Future<Output = Result<(), RemovalError>> + Send + '_ {
        if let Some(m) = self.fail_next.lock().unwrap().take() {
            return ready(Err(RemovalError::Invalid(m)));
        }
        self.unaffiliated.lock().unwrap().remove(&(business, user));
        ready(Ok(()))
    }
}

pub struct MemSsoApi<A> {
    pub api: A,
    pub orgs: MemOrgStore,
    pub sso: MemSso,
    pub facts: MemFacts,
    pub directory: MemDirectory,
    pub credentials: MemCredentialDirectory,
    pub members: MemEnterpriseMembers,
    pub policy: MemAccountGrants,
    pub audit: MemAuditLog,
    pub settings: SsoSettings,
    pub now: AtomicI64,
}

impl<A> MemSsoApi<A> {
    pub fn new(api: A) -> Self {
        Self {
            api,
            orgs: MemOrgStore::default(),
            sso: MemSso::new(),
            facts: MemFacts::default(),
            directory: MemDirectory::default(),
            credentials: MemCredentialDirectory::default(),
            members: MemEnterpriseMembers::default(),
            policy: MemAccountGrants::default(),
            audit: MemAuditLog::default(),
            settings: SsoSettings::default(),
            now: AtomicI64::new(1_700_000_000),
        }
    }
}

impl<A: gitvault_api::Backend> SsoBackend for MemSsoApi<A> {
    type Api = A;
    type Orgs = MemOrgStore;
    type Sso = MemSso;
    type Facts = MemFacts;
    type Directory = MemDirectory;
    type Credentials = MemCredentialDirectory;
    type Members = MemEnterpriseMembers;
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
    fn credentials(&self) -> &MemCredentialDirectory {
        &self.credentials
    }
    fn members(&self) -> &MemEnterpriseMembers {
        &self.members
    }
    fn policy(&self) -> &MemAccountGrants {
        &self.policy
    }
    fn audit(&self) -> &MemAuditLog {
        &self.audit
    }
    fn settings(&self) -> &SsoSettings {
        &self.settings
    }
    fn now(&self) -> i64 {
        self.now.load(Ordering::Relaxed)
    }
}
