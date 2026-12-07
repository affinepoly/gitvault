//! Enterprise identity (legacy `packages/external_identities` and
//! `app/platform/provisioning`).
//!
//! - [`provider`]: SAML SSO configuration per organization or enterprise
//!   (IdP metadata, the certificate as data, enforcement, session length).
//! - [`identity`]: linked external identities and their uniqueness rules.
//! - [`user_data`]: IdP attributes, SCIM User/Group bodies in and out.
//! - [`scim`]: SCIM protocol pieces: errors, filters, pagination, PATCH.
//! - [`group`]: SCIM-provisioned enterprise groups.
//! - [`provisioning`]: the organization and enterprise identity provisioners
//!   and the enterprise group provisioner, with legacy result codes.
//! - [`credential`]: credential authorizations (tokens and SSH keys
//!   authorized for an SSO organization).
//! - [`enforcement`]: who must satisfy SAML, the credential rule behind the
//!   `X-GitVault-SSO` header, and partial results on lists.
//! - [`session`]: SSO sessions.
//! - [`assertion`]: the SAML assertion verification port (fails closed).
//! - [`login`]: SAML and OIDC sign-in request state: `RelayState` and
//!   `state` bound to the browser, `InResponseTo`, the assertion replay
//!   cache and the OIDC `nonce`.
//! - [`store`]: ports; [`memory`]: in-memory adapters.
//! - [`json`]: an insertion-ordered JSON value (SCIM bodies keep key order).
//!
//! # Gaps
//!
//! - SAML assertion parsing and XML-DSig signature verification: no offline
//!   XML canonicalization crate is available, so [`assertion`] is a port
//!   whose only adapter rejects every assertion.
//! - Enterprise managed users (EMU) and Enterprise Server SCIM: user account
//!   creation and suspension from SCIM are not ported. Enterprise groups are
//!   the `ExternalGroup` model; their team/org membership reconciliation jobs
//!   are not ported.
//! - Enterprise SCIM `groups` attribute syncing organization invitations
//!   (`provision_and_invite` with groups) is not ported; groups are stored.
//! - Custom attribute mappings, OIDC providers, recovery codes, team sync,
//!   IP allow lists and conditional access policies other than SAML.

pub mod access;
pub mod assertion;
pub mod credential;
pub mod enforcement;
pub mod error;
pub mod group;
pub mod identity;
pub mod ids;
pub mod json;
pub mod login;
pub mod memory;
pub mod oidc;
pub mod provider;
pub mod provisioning;
pub mod scim;
pub mod session;
pub mod store;
pub mod user_data;

pub use error::SsoError;
pub use ids::{
    BusinessId, CredentialAuthorizationId, GroupId, Guid, IdentityId, OrgId, ProviderId, ProviderTarget, SessionId,
    UserId, UserSessionId,
};
pub use json::Json;
pub use user_data::{Attr, UserData};
