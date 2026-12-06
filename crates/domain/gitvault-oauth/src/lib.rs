//! OAuth: apps and client secrets, the authorization code flow, the device
//! flow, refresh tokens and the operations behind the application token API.
//!
//! - [`client`]: the OAuth client model (OAuth apps and the OAuth side of
//!   GitVault Apps), client ids, hashed client secrets, callback URL rules.
//! - [`uri`]: an Addressable-compatible URI parser.
//! - [`redirect`]: callback URL registration and `redirect_uri` matching.
//! - [`scopes`], [`pkce`]: request validation.
//! - [`model`]: accesses, authorizations, refresh tokens, device grants.
//! - [`ports`], [`memory`]: storage, limiters, users.
//! - [`service`]: the flows.
//!
//! Codes, tokens, refresh tokens, device codes and client secrets are only
//! ever stored as Base64 SHA-256 hashes; `Debug` redacts plaintexts.

pub mod client;
pub mod memory;
pub mod model;
pub mod pkce;
pub mod ports;
pub mod random;
pub mod redirect;
pub mod scopes;
pub mod service;
pub mod uri;

pub use client::{ClientKind, ClientRef, ClientSecret, OAuthClient};
pub use model::{DeviceGrant, OAuthAccess, OAuthAuthorization, RefreshTokenRecord};
pub use ports::{OAuthStore, RateLimits, Users};
pub use redirect::{CallbackUrl, MatchingStrategy};
pub use service::{
    AuthorizeDecision, AuthorizeMethod, AuthorizeParams, Body, Consent, DeviceCheck, Field, Minted, OAuthConfig,
    OAuthError, OAuthPolicy, OAuthService, ScopedTokenError, TokenOutcome, TokenParams,
};
