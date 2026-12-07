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
//! - [`assertion`]: the SAML assertion verification port; `gitvault-saml`
//!   implements it with libxmlsec1, [`assertion::FailClosedVerifier`]
//!   refuses everything.
//! - [`oidc`]: enterprise OpenID Connect: provider settings, discovery,
//!   JWKS cache, ID token checks and the code exchange.
//! - [`linking`]: linking the signed-in user to the IdP identity, and SSO
//!   sessions.
//! - [`recovery`]: single-use recovery codes, stored as hashes.
//! - [`authorize`]: sealed token authorization requests and grants.
//! - [`login`]: SAML and OIDC sign-in request state: `RelayState` and
//!   `state` bound to the browser, `InResponseTo`, the assertion replay
//!   cache and the OIDC `nonce`.
//! - [`store`]: ports; [`memory`]: in-memory adapters.
//! - [`json`]: an insertion-ordered JSON value (SCIM bodies keep key order).
//!
//! # Gaps
//!
//! - Encrypted SAML assertions (legacy: Enterprise Server only).
//! - Enterprise managed users (EMU) and Enterprise Server SCIM: user account
//!   creation and suspension from SCIM are not ported. Enterprise groups are
//!   the `ExternalGroup` model; their team/org membership reconciliation jobs
//!   are not ported.
//! - Enterprise SCIM `groups` attribute syncing organization invitations
//!   (`provision_and_invite` with groups) is not ported; groups are stored.
//! - Custom attribute mappings, team sync,
//!   IP allow lists and conditional access policies other than SAML.

pub mod access;
pub mod authorize;
pub mod assertion;
pub mod credential;
pub mod enforcement;
pub mod error;
pub mod group;
pub mod identity;
pub mod ids;
pub mod json;
pub mod linking;
pub mod login;
pub mod memory;
pub mod oidc;
pub mod provider;
pub mod provisioning;
pub mod recovery;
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
