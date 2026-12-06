//! Ports. Identity data lives in the legacy `authnd` cluster
//! (`organization_saml_providers`, `business_saml_providers`,
//! `external_identity_sessions`, `organization_credential_authorizations`)
//! and the main cluster (`external_identities`, `external_identity_attributes`,
//! `external_groups`, `external_identity_group_memberships`).

use std::future::Future;

use gitvault_core::StorageError;

use crate::credential::{CredentialAuthorization, CredentialFacts, CredentialRef};
use crate::group::ExternalGroup;
use crate::identity::ExternalIdentity;
use crate::ids::{BusinessId, CredentialAuthorizationId, Guid, IdentityId, OrgId, ProviderTarget, UserId};
use crate::provider::SamlProvider;
use crate::scim::{GroupFilter, IdentityFilter};
use crate::session::ExternalIdentitySession;

/// Which identities to read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IdentityQuery {
    All,
    /// A SCIM filter (column comparisons are case-insensitive).
    Filter(IdentityFilter),
    /// Linked to this user.
    User(UserId),
    /// `name_id` equal, case-insensitive (SAML-provisioned identities).
    NameId(String),
}

pub trait SsoStore: Send + Sync {
    fn provider(&self, target: ProviderTarget) -> impl Future<Output = Result<Option<SamlProvider>, StorageError>> + Send + '_;
    /// Inserts or replaces the target's provider.
    fn save_provider(&self, provider: SamlProvider) -> impl Future<Output = Result<(), StorageError>> + Send + '_;
    /// `true` when a provider was removed. Its identities and groups go too
    /// (`destroy_dependents_in_background`).
    fn delete_provider(&self, target: ProviderTarget) -> impl Future<Output = Result<bool, StorageError>> + Send + '_;

    /// Identities under the provider, soft-deleted included, ordered by id.
    fn identities(
        &self,
        target: ProviderTarget,
        query: IdentityQuery,
    ) -> impl Future<Output = Result<Vec<ExternalIdentity>, StorageError>> + Send + '_;
    fn identity_by_guid<'a>(
        &'a self,
        target: ProviderTarget,
        guid: &'a str,
    ) -> impl Future<Output = Result<Option<ExternalIdentity>, StorageError>> + Send + 'a;
    fn identities_by_ids<'a>(
        &'a self,
        ids: &'a [IdentityId],
    ) -> impl Future<Output = Result<Vec<ExternalIdentity>, StorageError>> + Send + 'a;
    /// Assigns the id and GUID and returns the stored identity.
    fn insert_identity(
        &self,
        identity: ExternalIdentity,
    ) -> impl Future<Output = Result<ExternalIdentity, StorageError>> + Send + '_;
    fn update_identity(&self, identity: ExternalIdentity) -> impl Future<Output = Result<(), StorageError>> + Send + '_;
    /// Removes the identity, its attributes, sessions and group memberships.
    fn delete_identity(&self, id: IdentityId) -> impl Future<Output = Result<(), StorageError>> + Send + '_;

    /// Groups under the provider, soft-deleted included, ordered by id.
    fn groups(
        &self,
        target: ProviderTarget,
        filter: Option<GroupFilter>,
    ) -> impl Future<Output = Result<Vec<ExternalGroup>, StorageError>> + Send + '_;
    fn group_by_guid<'a>(
        &'a self,
        target: ProviderTarget,
        guid: &'a str,
    ) -> impl Future<Output = Result<Option<ExternalGroup>, StorageError>> + Send + 'a;
    /// Assigns the id and GUID. `Conflict` when the external id is taken
    /// under the provider (unique index).
    fn insert_group(&self, group: ExternalGroup) -> impl Future<Output = Result<ExternalGroup, StorageError>> + Send + '_;
    fn update_group(&self, group: ExternalGroup) -> impl Future<Output = Result<(), StorageError>> + Send + '_;

    /// Authorizations for the org, revoked included, ordered by id.
    fn credential_authorizations(
        &self,
        org: OrgId,
    ) -> impl Future<Output = Result<Vec<CredentialAuthorization>, StorageError>> + Send + '_;
    /// Authorizations of one credential in any org, ordered by id.
    fn authorizations_for_credential<'a>(
        &'a self,
        credential: &'a CredentialRef,
    ) -> impl Future<Output = Result<Vec<CredentialAuthorization>, StorageError>> + Send + 'a;
    fn credential_authorization(
        &self,
        id: CredentialAuthorizationId,
    ) -> impl Future<Output = Result<Option<CredentialAuthorization>, StorageError>> + Send + '_;
    /// Assigns the id.
    fn insert_credential_authorization(
        &self,
        auth: CredentialAuthorization,
    ) -> impl Future<Output = Result<CredentialAuthorization, StorageError>> + Send + '_;
    fn update_credential_authorization(
        &self,
        auth: CredentialAuthorization,
    ) -> impl Future<Output = Result<(), StorageError>> + Send + '_;
    /// Deletes every authorization of `actor` in `orgs`; returns how many.
    fn delete_credential_authorizations<'a>(
        &'a self,
        actor: UserId,
        orgs: &'a [OrgId],
    ) -> impl Future<Output = Result<usize, StorageError>> + Send + 'a;

    fn sessions(
        &self,
        identity: IdentityId,
    ) -> impl Future<Output = Result<Vec<ExternalIdentitySession>, StorageError>> + Send + '_;
    fn insert_session(
        &self,
        session: ExternalIdentitySession,
    ) -> impl Future<Output = Result<ExternalIdentitySession, StorageError>> + Send + '_;
}

/// Account facts owned by other domains. Required changes: `gitvault-orgs`
/// does not model plans, soft deletion, enterprise managed users, OIDC or
/// the enterprise SCIM flag yet.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OrgFacts {
    /// `business_plus?`: organization SAML needs the enterprise plan
    /// (saml_sso_enforcement_dependency.rb:8).
    pub business_plus: bool,
    pub soft_deleted: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BusinessFacts {
    /// `enterprise_managed_user_enabled?`.
    pub emu: bool,
    pub oidc: bool,
    /// The `enterprise_idp_provisioning` flag: enterprise SCIM for users.
    pub idp_provisioning: bool,
    /// Enterprise SCIM groups (`ExternalGroup`): EMU with SCIM provisioning
    /// enabled in legacy.
    pub scim_groups: bool,
}

pub trait AccountFacts: Send + Sync {
    fn org(&self, org: OrgId) -> impl Future<Output = Result<OrgFacts, StorageError>> + Send + '_;
    fn business(&self, business: BusinessId) -> impl Future<Output = Result<BusinessFacts, StorageError>> + Send + '_;
}

/// Users, as identity code needs them (owned by `gitvault-users`).
pub trait Directory: Send + Sync {
    fn login(&self, user: UserId) -> impl Future<Output = Result<Option<String>, StorageError>> + Send + '_;
    /// `User#display_name`: the profile name, else the login.
    fn display_name(&self, user: UserId) -> impl Future<Output = Result<Option<String>, StorageError>> + Send + '_;
    fn user_by_login<'a>(&'a self, login: &'a str) -> impl Future<Output = Result<Option<UserId>, StorageError>> + Send + 'a;
}

/// Why an invitation was not sent (`OrganizationInvitation` errors).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InviteError {
    /// `NoAvailableSeatsError` (or `business_or_org_has_seats_for?` false).
    NoSeats,
    /// `AlreadyAcceptedError`, `InvalidError`, `RecordInvalid`: the message.
    Invalid(String),
    Storage(StorageError),
}

/// Organization invitations (owned by the orgs domain; legacy
/// `OrganizationInvitation`).
pub trait Invitations: Send + Sync {
    /// `organization.invite(nil, email:, role: "reinstate", external_identity:,
    /// invitation_source: :scim)`.
    fn invite_identity<'a>(
        &'a self,
        org: OrgId,
        email: &'a str,
        inviter: UserId,
        identity: &'a Guid,
    ) -> impl Future<Output = Result<(), InviteError>> + Send + 'a;
    /// The email of a pending invitation tied to the identity, if any.
    fn pending_identity_invitation<'a>(
        &'a self,
        org: OrgId,
        identity: &'a Guid,
    ) -> impl Future<Output = Result<Option<String>, StorageError>> + Send + 'a;
    /// Cancels pending invitations for the user or any of the emails, and the
    /// identity's own (`with_invitee_or_normalized_email`, then `cancel`).
    fn cancel_pending<'a>(
        &'a self,
        org: OrgId,
        user: Option<UserId>,
        emails: &'a [String],
        identity: &'a Guid,
        actor: UserId,
    ) -> impl Future<Output = Result<(), StorageError>> + Send + 'a;
}

/// Signed authorization requests for the SSO header URL
/// (`Organization::CredentialAuthorization.generate_request`, a
/// `signed_auth_token` with scope `saml:authorized_credential:<Class>:<id>`,
/// valid one hour).
pub trait AuthorizationRequests: Send + Sync {
    fn generate(&self, org: OrgId, target: ProviderTarget, credential: &CredentialRef, actor: UserId) -> String;
}

/// Facts about authorized credentials (tokens and keys domains).
pub trait CredentialDirectory: Send + Sync {
    fn facts<'a>(
        &'a self,
        credential: &'a CredentialRef,
    ) -> impl Future<Output = Result<CredentialFacts, StorageError>> + Send + 'a;
}
