//! Who may call which endpoint: the legacy `control_access` abilities of
//! these endpoints, decided as user layer AND credential layer
//! (fundamental 07, decision 5).
//!
//! User layer, from config/access_control/repos_access.rb:196-264,
//! orgs_access.rb:502-549, advisory_database_access.rb:16-19 and the roles
//! behind them, over the domain's permission functions
//! (`gitvault_security::permissions`).

use gitvault_authz::RepoRole;
use gitvault_core::auth::{CredentialKind, Principal};
use gitvault_security::permissions::{self as perms, SecretAlertFacts, SecurityActor};

use crate::model::SecurityRepo;
use crate::ports::OrgActor;

/// The abilities these endpoints check.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Perm {
    /// `:v4_get_repo` / `:get_repo`.
    ReadRepo,
    /// `:read_code_scanning`.
    ReadCodeScanning,
    /// `:write_code_scanning`.
    WriteCodeScanning,
    /// `:delete_code_scanning_analysis` (`code_scanning_analysis_deleter`).
    DeleteCodeScanningAnalysis,
    /// `:view_repo_security_products`.
    ViewRepoSecurityProducts,
    /// `:manage_repo_security_products`.
    ManageRepoSecurityProducts,
    /// `:read_secret_scanning_alerts`.
    ReadSecretScanning,
    /// `:write_secret_scanning_alerts`.
    WriteSecretScanning,
    /// `:bypass_secret_scanning_push_protection`.
    BypassPushProtection,
    /// `:read_vulnerability_alerts`.
    ReadDependabot,
    /// `:write_vulnerability_alerts`.
    WriteDependabot,
    /// `:read_vulnerability_alerts_config`.
    ReadVulnerabilityAlertsConfig,
    /// `:admin_vulnerability_alerts`.
    AdminVulnerabilityAlerts,
    /// `:read_automated_security_fixes` (`repo_administration_reader`).
    ReadAutomatedSecurityFixes,
    /// `:admin_automated_security_fixes` (`repo_administration_writer`).
    AdminAutomatedSecurityFixes,
    /// `:toggle_private_vulnerability_reporting`.
    TogglePrivateVulnerabilityReporting,
    /// `:list_org_code_scanning_alerts`.
    ListOrgCodeScanning,
    /// `:list_org_secret_scanning_alerts`.
    ListOrgSecretScanning,
    /// `:list_org_dependabot_alerts`.
    ListOrgDependabot,
}

/// The outcome of one check.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Allow,
    /// The user may not: rendered as 404 (or the endpoint's forbid message).
    Deny,
    /// The user may, the credential may not: 403 with the credential's message.
    DenyCredential(CredentialKind),
}

impl Verdict {
    pub fn allowed(self) -> bool {
        self == Verdict::Allow
    }
}

fn role_at_least(a: &SecurityActor, r: RepoRole) -> bool {
    a.repo_role.is_some_and(|have| have >= r)
}

/// The user layer for repository abilities.
///
/// `granular` is set for credentials with granular permissions (apps and
/// fine-grained tokens): legacy decides analysis deletion for them by
/// `security_events: write` alone, so the user needs only what that
/// permission lets a user do (write code scanning), not the deleter role.
pub fn user_allows(a: &SecurityActor, repo: &SecurityRepo, perm: Perm, granular: bool) -> bool {
    match perm {
        Perm::DeleteCodeScanningAnalysis if granular => perms::can_write_code_scanning(a),
        Perm::DeleteCodeScanningAnalysis => perms::can_delete_code_scanning_analyses(a),
        Perm::ViewRepoSecurityProducts | Perm::ManageRepoSecurityProducts => perms::can_manage_repo_security_products(a),
        Perm::ReadRepo => {
            repo.public || a.site_admin || a.repo_role.is_some() || (a.org_owned && a.org_role.is_some())
        }
        Perm::ReadCodeScanning => perms::can_read_code_scanning(a),
        Perm::WriteCodeScanning => perms::can_write_code_scanning(a),
        Perm::ReadSecretScanning => perms::can_view_secret_scanning_alerts(a),
        // The ability checks the security role; per-alert facts (commit
        // author, assignee) are not known at this point.
        Perm::WriteSecretScanning => perms::can_resolve_secret_scanning_alerts(a, &SecretAlertFacts::default()),
        // `repo.resources.contents.writable_by?(user)` (roles.rb:5290-5306).
        Perm::BypassPushProtection => !a.is_bot && role_at_least(a, RepoRole::Write),
        Perm::ReadDependabot => perms::can_view_dependabot_alerts(a),
        Perm::WriteDependabot => perms::can_resolve_dependabot_alerts(a),
        Perm::ReadVulnerabilityAlertsConfig
        | Perm::AdminVulnerabilityAlerts
        | Perm::TogglePrivateVulnerabilityReporting => perms::can_manage_repo_security_products(a),
        Perm::ReadAutomatedSecurityFixes | Perm::AdminAutomatedSecurityFixes => role_at_least(a, RepoRole::Admin),
        Perm::ListOrgCodeScanning | Perm::ListOrgSecretScanning | Perm::ListOrgDependabot => false,
    }
}

/// The user layer for organization abilities: owners and the security
/// roles (`OrgAuthz#can_view_all_alerts?`).
pub fn org_user_allows(a: &OrgActor) -> bool {
    perms::can_view_all_org_alerts(a.role, a.admin)
}

/// Whether the principal has a user layer at all (installations are
/// decided by their grant alone).
pub fn has_user_layer(p: &Principal) -> bool {
    !matches!(p, Principal::Installation { .. })
}
