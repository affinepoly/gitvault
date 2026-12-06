//! Authentication and access tokens (unit 2b).
//!
//! Ports the legacy token model from `packages/oauth_access_tokens`,
//! `packages/access_tokens`, `packages/programmatic_access_tokens` and
//! `packages/programmatic_access`:
//!
//! - [`format`]: token prefixes, checksums, generation and hashing.
//! - [`scopes`]: classic OAuth / PAT scopes and their hierarchy.
//! - [`token`]: the stored token record (expiry, revocation, last use) and the
//!   fine-grained grant data model.
//! - [`store`]: the `TokenStore` port and an in-memory adapter.
//! - [`credential`]: what a token permits (`CredentialGrant`).
//! - [`authn`]: an implementation of `gitvault_core::auth::Authenticator`.
//!
//! Raw tokens are never stored and never logged. `Debug` on types that may
//! hold a raw token redacts it.

pub mod authn;
pub mod credential;
pub mod format;
pub mod scopes;
pub mod store;
pub mod token;

pub use credential::TokenGrant;
pub use authn::{Clock, FixedClock, SystemClock, TokenAuthenticator, TokenInfo};
pub use format::{ct_eq, hash_token, TokenKind};
pub use store::{MemTokenStore, StoreError, TokenStore};
pub use token::{
    FineGrantedAccess, Grant, PermissionLevel, RepositorySelection, StoredToken, Target,
    TokenAccess,
};
