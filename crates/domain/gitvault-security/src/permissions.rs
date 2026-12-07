//! Who may view or dismiss alerts, as pure functions over facts the caller
//! resolves (the authorization service is external).
//!
//! Grants come from config/system_roles.yml:
//! * `read_code_scanning`/`write_code_scanning`: write (:33-34), admin (:103-104),
//!   maintain (inherits write, :234), security_manager (:360-361);
//!   security_viewer read only (:383).
//! * `view_/resolve_dependabot_alerts`: write (:50-51), admin (:123-124),
//!   maintain, security_manager (:367-368); security_viewer view only (:386).
//! * `view_/resolve_secret_scanning_alerts`: admin (:108-109),
//!   security_manager (:365-366); security_viewer view only (:385).
//! * `manage_repo_security_products`: admin (:126), security_manager (:352).
//!
//! The security manager role is an organization role (`security_manager`,
//! system_roles.yml:348-378), granted to teams
//! (packages/security_products/app/models/security_product/security_managers.rb).

use gitvault_authz::RepoRole;

/// Organization-level security roles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OrgSecurityRole {
    SecurityManager,
    SecurityViewer,
}

/// The actor as seen by one repository.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SecurityActor {
    pub user: u64,
    pub site_admin: bool,
    /// A bot or app actor; `RepoAuthz#async_allow?` rejects non-users
    /// (packages/security_products/app/models/security_product/permissions/repo_authz.rb:73).
    pub is_bot: bool,
    pub repo_role: Option<RepoRole>,
    pub org_role: Option<OrgSecurityRole>,
    /// Explicit per-repository alert access (`Repository::VulnerabilityManagement`
    /// abilities, packages/security_products/app/models/repository/vulnerability_management.rb).
    pub vulnerability_manager: bool,
    /// The repository is owned by an organization (user-owned repos fall back to repo admin).
    /// Organization owners must be passed as `repo_role: Some(Admin)`.
    pub org_owned: bool,
    /// Advisory workspace / temporary private fork: no security pages (repo_authz.rb:74).
    pub advisory_workspace: bool,
}

impl SecurityActor {
    fn role_at_least(&self, r: RepoRole) -> bool {
        self.repo_role.is_some_and(|have| have >= r)
    }
    fn manager(&self) -> bool {
        self.org_owned && self.org_role == Some(OrgSecurityRole::SecurityManager)
    }
    fn viewer(&self) -> bool {
        self.org_owned && self.org_role.is_some()
    }
}

/// `RepoAuthz#can_manage_repo_security_products?` (repo_authz.rb:13-26): repo
/// admins on user-owned repos; admin or security manager on org repos.
pub fn can_manage_repo_security_products(a: &SecurityActor) -> bool {
    if a.is_bot || a.advisory_workspace {
        return false;
    }
    a.role_at_least(RepoRole::Admin) || a.manager()
}

/// `can_view_vulnerability_alerts?` (packages/security_products/app/models/repository/vulnerability_dependency.rb:93-116),
/// non-FGP branch: manage security products, explicit grant, or the
/// vulnerability alerts resource (write and up).
pub fn can_view_dependabot_alerts(a: &SecurityActor) -> bool {
    a.site_admin
        || can_manage_repo_security_products(a)
        || a.vulnerability_manager
        || a.role_at_least(RepoRole::Write)
        || a.viewer()
}

/// `can_resolve_vulnerability_alerts?` (vulnerability_dependency.rb:119-125).
/// Security viewers can view but not resolve.
pub fn can_resolve_dependabot_alerts(a: &SecurityActor) -> bool {
    if a.org_role == Some(OrgSecurityRole::SecurityViewer) && !a.role_at_least(RepoRole::Write) && !a.vulnerability_manager && !a.site_admin {
        return false;
    }
    can_view_dependabot_alerts(a)
}

/// `vulnerability_alerts_visible_to?` (vulnerability_dependency.rb:62-67):
/// site admins always; others need alerts enabled.
pub fn dependabot_alerts_visible(a: &SecurityActor, alerts_enabled: bool) -> bool {
    a.site_admin || (alerts_enabled && can_view_dependabot_alerts(a))
}

/// `vulnerability_alerts_resolvable_by?` (vulnerability_dependency.rb:76-80).
pub fn dependabot_alerts_resolvable(a: &SecurityActor, alerts_enabled: bool) -> bool {
    alerts_enabled && can_resolve_dependabot_alerts(a)
}

/// `can_view_secret_scanning_alerts?` (packages/secret_scanning/app/models/repository/token_scanning_dependency.rb:91-94).
pub fn can_view_secret_scanning_alerts(a: &SecurityActor) -> bool {
    !a.is_bot && (a.role_at_least(RepoRole::Admin) || a.viewer())
}

/// Per-alert facts for secret scanning resolution.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SecretAlertFacts {
    /// The actor authored one of the alert's commits (`any_commits_authored_by_user?`).
    pub actor_authored_commit: bool,
    /// The actor is the alert's assignee and has access as assignee
    /// (`SecretScanning::AccessControl::AlertAssignee#has_access_as_assignee?`).
    pub actor_is_assignee_with_access: bool,
}

/// `can_resolve_secret_scanning_alerts?` (token_scanning_dependency.rb:104-109)
/// with `has_repo_security_role?`
/// (packages/secret_scanning/app/public/secret_scanning/access_control/role.rb:7-10).
pub fn can_resolve_secret_scanning_alerts(a: &SecurityActor, f: &SecretAlertFacts) -> bool {
    let security_role = !a.is_bot && (a.role_at_least(RepoRole::Admin) || a.manager() || a.vulnerability_manager);
    security_role || f.actor_authored_commit || f.actor_is_assignee_with_access
}

/// `read_code_scanning`.
pub fn can_read_code_scanning(a: &SecurityActor) -> bool {
    a.role_at_least(RepoRole::Write) || a.viewer()
}

/// `write_code_scanning` (dismiss/reopen code scanning alerts;
/// packages/code_scanning/app/public/code_scanning/repository_permissions.rb:13-16).
pub fn can_write_code_scanning(a: &SecurityActor) -> bool {
    a.role_at_least(RepoRole::Write) || a.manager()
}

/// `code_scanning_analyses_deletable_by?` for users and classic
/// credentials (`delete_alerts_code_scanning`, system_roles.yml: admin and
/// security_manager). Credentials with granular permissions (apps,
/// fine-grained tokens) are decided by `security_events: write` instead
/// (config/access_control/roles.rb, `code_scanning_analysis_deleter`).
pub fn can_delete_code_scanning_analyses(a: &SecurityActor) -> bool {
    !a.is_bot && (a.role_at_least(RepoRole::Admin) || a.manager())
}

/// `OrgAuthz#can_view_all_alerts?` (packages/security_products/app/models/security_product/permissions/org_authz.rb:78-91):
/// all three view permissions at the organization.
pub fn can_view_all_org_alerts(org_role: Option<OrgSecurityRole>, org_admin: bool) -> bool {
    org_admin || org_role.is_some()
}
