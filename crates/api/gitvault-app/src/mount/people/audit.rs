//! `gitvault-api-audit`: organization and enterprise audit logs.
//!
//! Organizations are the core `MemOrgStore`; the log is one
//! `MemAuditLog` that sso and scim record into ([`super::Stores::audit_log`]).
//!
//! A narrowing credential never reads the log (the crate's default): legacy
//! accepts `read:audit_log` / `admin:org` on classic tokens and organization
//! administration read on apps, which the core grant port cannot answer.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use axum::Router;

use gitvault_api_audit::gitvault_audit::search::Target;
use gitvault_api_audit::gitvault_audit::time::Millis;
use gitvault_api_audit::gitvault_audit::MemAuditLog;
use gitvault_api_audit::{AuditBackend, AuditSettings};
use gitvault_orgs::{BusinessId, MemOrgStore, Organization};

use crate::state::Full;

#[derive(Default)]
pub struct Stores {
    pub settings: AuditSettings,
    /// Organizations on the enterprise plan (`business_plus?`).
    pub enterprise_plan_orgs: Mutex<BTreeSet<u64>>,
    /// Targets with source IP disclosure enabled.
    pub ip_disclosure: Mutex<Vec<Target>>,
    /// Enterprises with managed users.
    pub emu_businesses: Mutex<BTreeSet<u64>>,
}

impl AuditBackend for Full {
    type Api = Full;
    type Orgs = MemOrgStore;
    type Log = MemAuditLog;

    fn api(&self) -> &Full {
        self
    }
    fn orgs(&self) -> &MemOrgStore {
        &self.core.orgs
    }
    fn log(&self) -> &MemAuditLog {
        &self.people.audit_log
    }
    fn settings(&self) -> &AuditSettings {
        &self.people.audit.settings
    }
    fn org_audit_api_enabled(&self, org: &Organization) -> bool {
        self.people.audit.enterprise_plan_orgs.lock().unwrap().contains(&org.id.0)
    }
    fn ip_disclosure_enabled(&self, target: Target) -> bool {
        self.people.audit.ip_disclosure.lock().unwrap().contains(&target)
    }
    fn emu_business(&self, business: BusinessId) -> bool {
        self.people.audit.emu_businesses.lock().unwrap().contains(&business.0)
    }
    fn now(&self) -> Millis {
        Full::now(self) * 1000
    }
}

pub fn routes() -> Router<Arc<Full>> {
    gitvault_api_audit::routes::<Full>()
}
