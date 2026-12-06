//! SSO REST endpoints and the enforcement responses other endpoints use.
//!
//! - `GET /organizations/{org_id}/credential-authorizations` and
//!   `DELETE /organizations/{org_id}/credential-authorizations/{credential_auth_id}`
//!   (`app/api/organizations_credential_authorizations.rb`, JSON from
//!   `serializer/credential_authorizations_dependency.rb`). The revocation
//!   records `org_credential_authorization.revoke`.
//! - `DELETE /enterprises/{enterprise_id}/memberships/{username}`
//!   (`app/api/enterprise_self_removal.rb`).
//! - [`enforce`]: the SAML credential rule as a response, for crates that
//!   serve organization resources (`organization_credential_authorized?`,
//!   `app/platform/authorization.rb:1808-1874`), and
//!   [`partial_results`] for lists (`set_sso_partial_results_header`).
//!
//! The feature-flagged bulk revocation endpoints (`revoke-all`,
//! `revoke-credential-type`, `{username}/revoke...`) enqueue jobs and are
//! not ported. Legacy has no REST endpoints for listing enterprise members
//! or organizations, or for enterprise default repository permission and
//! member creation policies (those are GraphQL and web only).

mod enforce;
mod handlers;
pub mod memory;

pub use enforce::{enforce, partial_results, sso_forbidden};
/// The SSO domain whose ports [`SsoBackend`] names, for assemblies that do
/// not depend on it directly.
pub use gitvault_sso;

use std::future::Future;
use std::sync::Arc;

use axum::routing::{delete, get};
use axum::Router;

use gitvault_audit::AuditRecorder;
use gitvault_core::StorageError;
use gitvault_orgs::{BusinessId, OrgStore, UserId};
use gitvault_sso::access::AccountGrantPolicy;
use gitvault_sso::store::{AccountFacts, CredentialDirectory, Directory, SsoStore};

/// `Business#remove_member` failures (`InvalidRemovalError`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RemovalError {
    /// 422 with the message.
    Invalid(String),
    Storage(StorageError),
}

/// Enterprise memberships without an organization (`business_user_accounts`),
/// which `gitvault-orgs` does not model yet.
pub trait EnterpriseMembers: Send + Sync {
    /// `exclusive_unaffiliated_member?`: a member of the enterprise with no
    /// organization membership, owner or billing role.
    fn exclusive_unaffiliated_member(
        &self,
        business: BusinessId,
        user: UserId,
    ) -> impl Future<Output = Result<bool, StorageError>> + Send + '_;
    /// `remove_member(user, actor: user, force: true, reason: "self_removed")`.
    fn remove_self(&self, business: BusinessId, user: UserId) -> impl Future<Output = Result<(), RemovalError>> + Send + '_;
}

/// Deployment settings and feature flags.
#[derive(Clone, Debug, Default)]
pub struct SsoSettings {
    /// `stateless_tokens_enabled_for_org?`: JTI authorizations are listed
    /// and revocable.
    pub stateless_tokens: bool,
    /// `org_credential_authorizations_api_all_oauth_tokens`: app tokens are
    /// listed, with their app.
    pub all_oauth_tokens: bool,
    /// `GitVault.multi_tenant_enterprise?` (SSH fingerprints carry a tenant suffix).
    pub multi_tenant: bool,
}

pub trait SsoBackend: Send + Sync + 'static {
    type Api: gitvault_api::Backend;
    type Orgs: OrgStore + Send + Sync;
    type Sso: SsoStore;
    type Facts: AccountFacts;
    type Directory: Directory;
    type Credentials: CredentialDirectory;
    type Members: EnterpriseMembers;
    type Policy: AccountGrantPolicy;
    type Audit: AuditRecorder;

    fn api(&self) -> &Self::Api;
    fn orgs(&self) -> &Self::Orgs;
    fn sso(&self) -> &Self::Sso;
    fn facts(&self) -> &Self::Facts;
    fn directory(&self) -> &Self::Directory;
    fn credentials(&self) -> &Self::Credentials;
    fn members(&self) -> &Self::Members;
    fn policy(&self) -> &Self::Policy;
    fn audit(&self) -> &Self::Audit;
    fn settings(&self) -> &SsoSettings;
    /// Unix seconds.
    fn now(&self) -> i64;
}

pub fn routes<B: SsoBackend>() -> Router<Arc<B>> {
    use handlers::*;
    Router::new()
        // orgs/list-saml-sso-authorizations
        .route("/organizations/{org_id}/credential-authorizations", get(list_authorizations::<B>))
        // orgs/remove-saml-sso-authorization
        .route(
            "/organizations/{org_id}/credential-authorizations/{credential_auth_id}",
            delete(revoke_authorization::<B>),
        )
        // enterprise-admin/remove-membership-for-user
        .route("/enterprises/{enterprise_id}/memberships/{username}", delete(remove_self::<B>))
}
