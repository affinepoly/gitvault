//! Ports beyond the domain's engine ports (`gitvault_security::ports`).
//! State changes of code scanning and secret scanning alerts go through the
//! domain's `CodeScanningEngine::{close_alert, open_alert}` and
//! `SecretDetector::{resolve_alert, allow_secret}`; these ports hold the
//! surrounding read models and settings.

use std::future::Future;

use gitvault_core::auth::{CredentialGrant, RepoFacts};
use gitvault_core::RepoId;
use gitvault_security::code_scanning::DismissedReason;
use gitvault_security::permissions::{OrgSecurityRole, SecurityActor};
use gitvault_security::SecurityError;

use crate::access::Perm;
use crate::model::{
    Analysis, BypassPlaceholder, CodeScanningAlertMeta, DependabotRecord, RepoSettings, SecretAlertMeta,
    SecurityOrg, SecurityRepo, SimpleUser,
};

/// Repositories, organizations, users and settings.
pub trait SecurityDirectory: Send + Sync {
    fn repo(&self, id: RepoId) -> impl Future<Output = Result<Option<SecurityRepo>, SecurityError>> + Send + '_;
    fn org(&self, id: u64) -> impl Future<Output = Result<Option<SecurityOrg>, SecurityError>> + Send + '_;
    /// Repositories owned by the organization.
    fn org_repos(&self, org: u64) -> impl Future<Output = Result<Vec<SecurityRepo>, SecurityError>> + Send + '_;
    fn user(&self, id: u64) -> impl Future<Output = Result<Option<SimpleUser>, SecurityError>> + Send + '_;
    /// Applies new settings. `Err(message)` is the legacy `error_to_message`
    /// of a refused change, rendered as 422.
    fn update_settings(
        &self,
        repo: RepoId,
        settings: RepoSettings,
        actor: u64,
    ) -> impl Future<Output = Result<Result<(), String>, SecurityError>> + Send + '_;
}

/// The organization as seen by one user.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OrgActor {
    pub user: u64,
    pub admin: bool,
    pub role: Option<OrgSecurityRole>,
}

/// Authorization facts. The user layer is decided from these facts with the
/// domain's permission functions; the credential layer by
/// [`SecurityAuthz::credential_permits`].
pub trait SecurityAuthz: Send + Sync {
    /// Facts about `user` on `repo` (role, org security role, site admin).
    fn actor<'a>(&'a self, user: u64, repo: &'a SecurityRepo) -> impl Future<Output = Result<SecurityActor, SecurityError>> + Send + 'a;
    fn org_actor<'a>(&'a self, user: u64, org: &'a SecurityOrg) -> impl Future<Output = Result<OrgActor, SecurityError>> + Send + 'a;
    /// Whether a narrowing credential allows `perm`. Classic scopes:
    /// `security_events` (or `public_repo` on public repositories) for alert
    /// reads and writes, `repo` for settings
    /// (config/access_control/roles.rb:5264-5300); fine-grained and app
    /// grants: `security_events`, `vulnerability_alerts`, `administration`.
    /// `repo` is `None` for organization-level permissions.
    fn credential_permits(&self, grant: &dyn CredentialGrant, perm: Perm, repo: Option<&RepoFacts>) -> bool;
    /// `DelegatedAlertClosuresService.is_valid_reviewer?`
    fn secret_closure_reviewer<'a>(&'a self, user: u64, repo: &'a SecurityRepo) -> impl Future<Output = Result<bool, SecurityError>> + Send + 'a;
    /// `DelegatedBypassService.can_review_bypass_request?` (the caller resolves
    /// bypassers and matches with `push_protection::can_review_bypass_request`).
    fn bypass_reviewer<'a>(&'a self, user: u64, repo: &'a SecurityRepo) -> impl Future<Output = Result<bool, SecurityError>> + Send + 'a;
    /// `Dependabot::SecurityProduct::DelegatedClosures#requires_dismissal_request?`
    fn dependabot_requires_dismissal_request<'a>(&'a self, user: u64, repo: &'a SecurityRepo) -> impl Future<Output = Result<bool, SecurityError>> + Send + 'a;
}

/// Code scanning read models and dismissal requests.
pub trait CodeScanningStore: Send + Sync {
    fn meta(&self, repo: RepoId, number: u64) -> impl Future<Output = Result<Option<CodeScanningAlertMeta>, SecurityError>> + Send + '_;
    fn put_meta(&self, repo: RepoId, number: u64, meta: CodeScanningAlertMeta) -> impl Future<Output = Result<(), SecurityError>> + Send + '_;
    fn analyses(&self, repo: RepoId) -> impl Future<Output = Result<Vec<Analysis>, SecurityError>> + Send + '_;
    /// `AlertDismissalService.has_pending_request?`
    fn pending_request(&self, repo: RepoId, number: u64) -> impl Future<Output = Result<bool, SecurityError>> + Send + '_;
    /// `AlertDismissalService.request_dismissal`. A pending request is
    /// `SecurityError::Api` 409 (`pending_request_exists`).
    fn request_dismissal(
        &self,
        repo: RepoId,
        number: u64,
        requester: u64,
        reason: DismissedReason,
        comment: String,
    ) -> impl Future<Output = Result<(), SecurityError>> + Send + '_;
}

/// Secret scanning read models and bypass placeholders.
pub trait SecretScanningStore: Send + Sync {
    fn meta(&self, repo: RepoId, number: u64) -> impl Future<Output = Result<Option<SecretAlertMeta>, SecurityError>> + Send + '_;
    fn put_meta(&self, repo: RepoId, number: u64, meta: SecretAlertMeta) -> impl Future<Output = Result<(), SecurityError>> + Send + '_;
    fn placeholder<'a>(&'a self, repo: RepoId, id: &'a str) -> impl Future<Output = Result<Option<BypassPlaceholder>, SecurityError>> + Send + 'a;
    /// Consumes the placeholder once promoted.
    fn remove_placeholder<'a>(&'a self, repo: RepoId, id: &'a str) -> impl Future<Output = Result<(), SecurityError>> + Send + 'a;
}

/// `repository_vulnerability_alerts`.
pub trait DependabotStore: Send + Sync {
    fn alerts(&self, repo: RepoId) -> impl Future<Output = Result<Vec<DependabotRecord>, SecurityError>> + Send + '_;
    fn save(&self, record: DependabotRecord) -> impl Future<Output = Result<(), SecurityError>> + Send + '_;
}
