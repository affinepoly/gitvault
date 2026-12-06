//! `gitvault-api-scim`: SCIM 2.0 provisioning for organizations and
//! enterprises.
//!
//! The identity stores, plan facts, user directory and account grant
//! policy are sso's ([`super::sso::Stores`]), so an identity provisioned
//! here is the one sso lists; organizations are the core `MemOrgStore`,
//! and audit events go to the group's one audit log. Organization
//! invitations are in memory here (`gitvault-orgs` does not model them).

use std::sync::Arc;

use axum::Router;

use gitvault_api_audit::gitvault_audit::MemAuditLog;
use gitvault_api_scim::ScimBackend;
use gitvault_api_sso::gitvault_sso::access::MemAccountGrants;
use gitvault_api_sso::gitvault_sso::memory::{MemFacts, MemInvitations, MemSso};
use gitvault_orgs::MemOrgStore;

use super::sso::UserNames;
use crate::state::Full;

#[derive(Default)]
pub struct Stores {
    pub invitations: MemInvitations,
}

impl ScimBackend for Full {
    type Api = Full;
    type Orgs = MemOrgStore;
    type Sso = MemSso;
    type Facts = MemFacts;
    type Directory = UserNames;
    type Invitations = MemInvitations;
    type Policy = MemAccountGrants;
    type Audit = MemAuditLog;

    fn api(&self) -> &Full {
        self
    }
    fn orgs(&self) -> &MemOrgStore {
        &self.core.orgs
    }
    fn sso(&self) -> &MemSso {
        &self.people.sso.sso
    }
    fn facts(&self) -> &MemFacts {
        &self.people.sso.facts
    }
    fn directory(&self) -> &UserNames {
        &self.people.sso.names
    }
    fn invitations(&self) -> &MemInvitations {
        &self.people.scim.invitations
    }
    fn policy(&self) -> &MemAccountGrants {
        &self.people.sso.policy
    }
    fn audit(&self) -> &MemAuditLog {
        &self.people.audit_log
    }
    fn now(&self) -> i64 {
        Full::now(self)
    }
}

pub fn routes() -> Router<Arc<Full>> {
    gitvault_api_scim::routes::<Full>()
}
