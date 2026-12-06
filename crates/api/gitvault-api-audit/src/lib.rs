//! Organization and enterprise audit log endpoints.
//!
//! Ported from `app/api/audit_log/organization.rb`,
//! `app/api/audit_log/enterprise.rb` and `app/api/audit_log/helpers.rb`;
//! the query language, retention and redaction are `gitvault_audit`.
//!
//! | Route (internal) | Legacy operation |
//! |---|---|
//! | `GET /organizations/{id}/audit-log` | `orgs/get-audit-log` |
//! | `GET /enterprises/{id}/audit-log` | `enterprise-admin/get-audit-log` |
//!
//! Query parameters: `phrase`, `include` (`web`, `git`, `all`; anything else
//! is `web`), `after` / `before` (opaque cursors from the `Link` header),
//! `order` (also `sort`, `sort_dir`; `asc` or the default `desc`),
//! `per_page` (default 30, at most 100).
//!
//! Paths take the numeric id (legacy also accepts an organization login or
//! enterprise slug; the public-path rewrite layer resolves those). Mount with
//! `.merge(gitvault_api_audit::routes::<B>().with_state(backend))`.

mod handlers;
pub mod memory;

use std::sync::Arc;

use axum::routing::get;
use axum::Router;

use gitvault_audit::redact::Deployment;
use gitvault_audit::search::{AuditSearch, Target};
use gitvault_audit::time::Millis;
use gitvault_core::auth::Principal;
use gitvault_orgs::{BusinessId, OrgStore, Organization};

/// The audit domain [`AuditBackend::Log`] stores implement, for assemblies
/// that do not depend on it directly.
pub use gitvault_audit;

/// Deployment-wide switches.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuditSettings {
    /// `Server` is legacy `GitVault.single_business_environment?`.
    pub deployment: Deployment,
    /// `GitVault.driftwood_enabled?`: the cloud query service is available.
    /// Without it a cloud deployment has no audit log API (`audit_api_enabled?`,
    /// helpers.rb:192-197).
    pub query_service_enabled: bool,
    /// `AuditLogSettings.git_events_enabled?` (server only).
    pub git_events_enabled: bool,
}

impl Default for AuditSettings {
    fn default() -> Self {
        Self { deployment: Deployment::Cloud, query_service_enabled: true, git_events_enabled: false }
    }
}

impl AuditSettings {
    pub fn server(&self) -> bool {
        self.deployment == Deployment::Server
    }

    /// `audit_api_enabled?` (helpers.rb:192-197): the `web` query.
    pub fn audit_api_enabled(&self) -> bool {
        self.server() || self.audit_rest_api_enabled()
    }

    /// `audit_rest_api_enabled?` (helpers.rb:199-203): the `git` and `all` queries.
    pub fn audit_rest_api_enabled(&self) -> bool {
        (self.server() && self.git_events_enabled) || self.query_service_enabled
    }
}

/// What the audit log handlers need.
pub trait AuditBackend: Send + Sync + 'static {
    type Api: gitvault_api::Backend;
    type Orgs: OrgStore + Send + Sync;
    type Log: AuditSearch;

    fn api(&self) -> &Self::Api;
    fn orgs(&self) -> &Self::Orgs;
    fn log(&self) -> &Self::Log;
    fn settings(&self) -> &AuditSettings;
    /// `org_api_enabled?` (organization.rb:62-64): the organization is on the
    /// enterprise plan (`business_plus?`). Server deployments skip this check.
    fn org_audit_api_enabled(&self, org: &Organization) -> bool;
    /// `can_enable_audit_log_ip_disclosure? && source_ip_disclosure_enabled?`
    /// for the target (`results_view.rb:120-124`; `audit_log_query.rb:258-263`).
    fn ip_disclosure_enabled(&self, target: Target) -> bool;
    /// `enterprise_managed_user_enabled?` (EMU entries always disclose the IP).
    fn emu_business(&self, business: BusinessId) -> bool;
    /// Whether a narrowing credential (token or installation) may read the
    /// log. Legacy needs `read:audit_log` or `admin:org` on classic tokens and
    /// organization administration read on apps (`org_audit_log_reader`,
    /// `config/access_control/roles.rb:2326-2335`). The core grant port only
    /// answers repository actions, so the default denies.
    fn credential_reads_audit_log(&self, _principal: &Principal, _target: Target) -> bool {
        false
    }
    /// Milliseconds since the epoch.
    fn now(&self) -> Millis;
}

pub fn routes<B: AuditBackend>() -> Router<Arc<B>> {
    Router::new()
        // orgs/get-audit-log (organization.rb:8)
        .route("/organizations/{id}/audit-log", get(handlers::org_audit_log::<B>))
        // enterprise-admin/get-audit-log (enterprise.rb:8)
        .route("/enterprises/{id}/audit-log", get(handlers::enterprise_audit_log::<B>))
}
