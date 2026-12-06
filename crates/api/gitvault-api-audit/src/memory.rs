//! An in-memory [`AuditBackend`] for tests and the development server.

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Mutex;

use gitvault_audit::search::Target;
use gitvault_audit::time::Millis;
use gitvault_audit::MemAuditLog;
use gitvault_core::auth::Principal;
use gitvault_orgs::{BusinessId, MemOrgStore, Organization};

use crate::{AuditBackend, AuditSettings};

pub struct MemAudit<A> {
    pub api: A,
    pub orgs: MemOrgStore,
    pub log: MemAuditLog,
    pub settings: AuditSettings,
    /// Organizations on the enterprise plan (`business_plus?`).
    pub enterprise_plan_orgs: Mutex<BTreeSet<u64>>,
    /// Targets with source IP disclosure enabled.
    pub ip_disclosure: Mutex<Vec<Target>>,
    /// Enterprises with managed users.
    pub emu_businesses: Mutex<BTreeSet<u64>>,
    /// Actor ids whose narrowing credential carries the audit log scopes.
    pub scoped_credentials: Mutex<BTreeSet<u64>>,
    pub clock: AtomicI64,
}

impl<A> MemAudit<A> {
    pub fn new(api: A) -> Self {
        Self {
            api,
            orgs: MemOrgStore::default(),
            log: MemAuditLog::default(),
            settings: AuditSettings::default(),
            enterprise_plan_orgs: Mutex::default(),
            ip_disclosure: Mutex::default(),
            emu_businesses: Mutex::default(),
            scoped_credentials: Mutex::default(),
            // 2024-05-20T10:13:20Z
            clock: AtomicI64::new(1_716_200_000_000),
        }
    }
}

impl<A: gitvault_api::Backend> AuditBackend for MemAudit<A> {
    type Api = A;
    type Orgs = MemOrgStore;
    type Log = MemAuditLog;

    fn api(&self) -> &A {
        &self.api
    }
    fn orgs(&self) -> &MemOrgStore {
        &self.orgs
    }
    fn log(&self) -> &MemAuditLog {
        &self.log
    }
    fn settings(&self) -> &AuditSettings {
        &self.settings
    }
    fn org_audit_api_enabled(&self, org: &Organization) -> bool {
        self.enterprise_plan_orgs.lock().unwrap().contains(&org.id.0)
    }
    fn ip_disclosure_enabled(&self, target: Target) -> bool {
        self.ip_disclosure.lock().unwrap().contains(&target)
    }
    fn emu_business(&self, business: BusinessId) -> bool {
        self.emu_businesses.lock().unwrap().contains(&business.0)
    }
    fn credential_reads_audit_log(&self, principal: &Principal, _target: Target) -> bool {
        principal.actor_id().is_some_and(|id| self.scoped_credentials.lock().unwrap().contains(&id))
    }
    fn now(&self) -> Millis {
        self.clock.load(Ordering::SeqCst)
    }
}
