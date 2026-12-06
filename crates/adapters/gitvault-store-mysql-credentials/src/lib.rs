//! MySQL adapters for credentials, reading and writing the legacy tables in place:
//!
//! - [`auth_tokens::MysqlTokenStore`]: `gitvault_auth::TokenStore` over
//!   `oauth_accesses` (classic OAuth, PAT and user-to-server tokens) and, for
//!   fine-grained PATs, `programmatic_access_tokens` (new; see
//!   `schemas/credentials`) plus `user_programmatic_accesses`, the
//!   programmatic access grants and `permissions` (`schemas/permissions`).
//! - [`apps::MysqlAppStore`]: `gitvault_apps::AppStore` over `integrations`,
//!   `integration_versions`, `integration_keys`, `integration_installations`,
//!   `default_integration_permissions`, `hook_event_subscriptions` and
//!   `permissions`.
//! - [`installation_tokens::MysqlInstallationTokenStore`]:
//!   `gitvault_apps::ports::TokenStore` over `authentication_tokens` and
//!   `scoped_integration_installations`.
//!
//! Only token hashes are stored or read; no type here holds a raw token, and
//! no row type that holds a hash derives `Debug`. Every legacy integer enum and
//! string discriminator is in [`legacy`] with its definition cited; unknown
//! values are storage errors.
//!
//! Each legacy keyspace gets its own pool ([`CredentialPools`]); pass the same
//! pool more than once when keyspaces share a database. Writes that span
//! keyspaces are one transaction per keyspace (see each module).

pub mod apps;
pub mod auth_tokens;
pub mod installation_tokens;
pub mod legacy;

pub use apps::MysqlAppStore;
pub use auth_tokens::MysqlTokenStore;
pub use installation_tokens::MysqlInstallationTokenStore;

pub use gitvault_store_mysql::map_error;

use gitvault_core::StorageError;
use sqlx::MySqlPool;

/// One pool per legacy keyspace.
#[derive(Clone)]
pub struct CredentialPools {
    /// `authnd`: oauth_accesses, integration_installations, integration_keys,
    /// programmatic_access_tokens (new; legacy keeps these hashes in Authnd).
    pub authnd: MySqlPool,
    /// Tables from legacy `db/structure.sql`: integrations,
    /// integration_versions, oauth_applications,
    /// default_integration_permissions, hook_event_subscriptions.
    pub apps: MySqlPool,
    /// `permissions`: permissions, user_programmatic_accesses and the grants.
    pub permissions: MySqlPool,
    /// `lodge`: authentication_tokens.
    pub lodge: MySqlPool,
    /// `collab`: scoped_integration_installations.
    pub collab: MySqlPool,
    /// `usersd`: users (STI `type`, to tell organizations from users).
    pub users: MySqlPool,
}

impl CredentialPools {
    /// Every keyspace in one database.
    pub fn single(pool: MySqlPool) -> Self {
        CredentialPools {
            authnd: pool.clone(),
            apps: pool.clone(),
            permissions: pool.clone(),
            lodge: pool.clone(),
            collab: pool.clone(),
            users: pool,
        }
    }
}

/// Shorthand for a `StorageError::Other` describing bad legacy data.
pub(crate) fn bad_data(msg: impl Into<String>) -> StorageError {
    StorageError::Other(msg.into())
}
