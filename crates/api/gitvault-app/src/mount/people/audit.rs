//! `gitvault-api-audit`: organization and enterprise audit logs.
//!
//! Organizations are the core `AnyOrgs`; the log is one
//! `MemAuditLog` that sso and scim record into ([`super::Stores::audit_log`]).
//!
//! A token reads an organization's log with the `read_org_audit_log_via_api`
//! account scope (`admin:org`, `read:org` or `read:audit_log` on classic
//! tokens, `organization_administration: read` on fine-grained tokens and
//! installations); the crate still requires an owner behind a user token.
//! Enterprise logs stay closed to tokens (enterprise scopes are not
//! modelled).

use gitvault_api::stores::AnyOrgs;
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use axum::Router;

use gitvault_audit::search::Target;
use gitvault_audit::time::Millis;
use gitvault_audit::MemAuditLog;
use gitvault_api_audit::{AuditBackend, AuditSettings};
use gitvault_core::auth::{account, AccountFacts, Principal};
use gitvault_orgs::{BusinessId, Organization};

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
    type Orgs = AnyOrgs;
    type Log = MemAuditLog;

    fn api(&self) -> &Full {
        self
    }
    fn orgs(&self) -> &AnyOrgs {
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
    fn credential_reads_audit_log(&self, principal: &Principal, target: Target) -> bool {
        match target {
            Target::Organization(id) => {
                principal.has_account_scope(&account::READ_ORG_AUDIT_LOG, &AccountFacts { id, is_org: true })
            }
            Target::Business(_) => false,
        }
    }
    fn now(&self) -> Millis {
        Full::now(self) * 1000
    }
}

pub fn routes() -> Router<Arc<Full>> {
    gitvault_api_audit::routes::<Full>()
}
