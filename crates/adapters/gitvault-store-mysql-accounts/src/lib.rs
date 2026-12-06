//! MySQL adapters for the accounts ports (unit 2d), reading and writing the
//! legacy tables in place:
//!
//! - [`ability::MysqlAbilityStore`]: `gitvault_authz::AbilityStore` over
//!   `abilities`, `roles`, `role_permissions`, `user_roles` (`iam_abilities`),
//!   `repositories` (`repositories`), `teams` and
//!   `business_organization_memberships` (`usersd`), and
//!   `configuration_entries` (legacy `configurations` keyspace; not yet in
//!   `schemas/`).
//! - [`org::MysqlOrgStore`]: `gitvault_orgs::OrgStore` over `users` (STI
//!   `type = 'Organization'`), `teams`, `businesses`,
//!   `business_organization_memberships` (`usersd`) and `abilities`
//!   (`iam_abilities`) for memberships.
//! - [`user::MysqlUserStore`]: `gitvault_users::UserStore` over `users` (every
//!   STI account type), `user_emails` and `email_roles` (`usersd`), and
//!   `reserved_logins` (`users_ballast`).
//!
//! Every legacy integer enum and string discriminator is in [`legacy`], with
//! its definition cited. Unknown values are storage errors, never guesses.
//!
//! Each keyspace gets its own pool (fundamental 03); pass the same pool more
//! than once when keyspaces share a database. A write that spans keyspaces is
//! one transaction per keyspace, not one transaction overall (see
//! [`org`] for the order and the compensation).

pub mod ability;
pub mod legacy;
pub mod org;
pub mod user;

pub use ability::{AbilityPools, MysqlAbilityStore};
pub use org::{MysqlOrgStore, OrgPools};
pub use user::{MysqlUserStore, UserPools};

pub use gitvault_store_mysql::map_error;

use gitvault_core::StorageError;

/// Shorthand for a `StorageError::Other` describing bad legacy data.
pub(crate) fn bad_data(msg: impl Into<String>) -> StorageError {
    StorageError::Other(msg.into())
}
