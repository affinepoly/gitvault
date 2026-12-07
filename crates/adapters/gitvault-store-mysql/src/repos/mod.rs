//! MySQL adapters for repositories and rulesets, reading and writing the
//! legacy tables in place:
//!
//! - [`repo::MysqlRepoStore`]: `gitvault_repos::RepoStore`, plus
//!   `gitvault_core::ports::RepoDirectory` and `gitvault_core::auth::RepoFactsSource`
//!   over the same rows: `repositories`, `repository_networks`,
//!   `repository_redirects`, `internal_repositories` (`schemas/repositories`),
//!   `retired_namespaces` (legacy `users_ballast` keyspace,
//!   db/ballast-structure.sql; not in `schemas/` yet) and
//!   `configuration_entries` (legacy `configurations` keyspace; not in `schemas/` yet).
//! - [`account::MysqlAccounts`]: `gitvault_repos::AccountLookup` over `users`
//!   and `business_organization_memberships` (`schemas/usersd`) and
//!   `configuration_entries`.
//! - [`ruleset::MysqlRulesetStore`]: `gitvault_core::ports::RulesetStore` over
//!   `repository_rulesets`, `repository_rule_configurations`,
//!   `repository_rule_conditions`, `repository_ruleset_bypass_actors`
//!   (`schemas/rulesets`), `repositories`, `business_organization_memberships`
//!   and `roles` (`schemas/iam_abilities`).
//!
//! Every legacy enum and discriminator is in [`legacy`] with its definition
//! cited. Unknown values are storage errors; unknown rule types become
//! `Rule::Unsupported` (fail closed).
//!
//! Each keyspace gets its own pool (fundamental 03, [`Pools`]); pass the same
//! pool more than once when keyspaces share a database.
//!
//! The sync ports (`AccountLookup`, `RepoFactsSource`) run their query with
//! `tokio::task::block_in_place`, so they need a multi-threaded tokio runtime.
//! Called anywhere else they return `None` (deny), never panic.

use std::future::Future;

use gitvault_core::StorageError;
use sqlx::MySqlPool;

pub mod account;
pub mod config;
pub mod legacy;
pub mod repo;
pub mod ruleset;
pub mod ruleset_rows;
pub mod settings;

pub use account::MysqlAccounts;
pub use repo::{DefaultBranchSource, MysqlRepoStore, NoDefaultBranch};
pub use ruleset::MysqlRulesetStore;
pub use ruleset_rows::MysqlRulesetRows;
pub use settings::MysqlRepoSettings;

pub use crate::map_error;

/// One pool per legacy keyspace. Pass the same pool more than once if they share a database.
#[derive(Clone)]
pub struct Pools {
    /// `repositories`: repositories, networks, redirects, internal_repositories, ruleset tables.
    pub repositories: MySqlPool,
    /// `usersd`: users, business_organization_memberships.
    pub users: MySqlPool,
    /// `configurations`: configuration_entries.
    pub configurations: MySqlPool,
    /// `iam_abilities`: roles (repository role bypass actors).
    pub abilities: MySqlPool,
    /// `users_ballast`: retired_namespaces.
    pub ballast: MySqlPool,
}

/// Shorthand for a `StorageError::Other` describing bad legacy data.
pub(crate) fn bad_data(msg: impl Into<String>) -> StorageError {
    StorageError::Other(msg.into())
}

/// Runs a future to completion from sync code. Only possible inside a
/// multi-threaded tokio runtime (`block_in_place`); elsewhere returns `None`.
/// A pool's connections belong to the runtime that opened them, so a fresh
/// runtime is not an option.
pub(crate) fn block_on<F: Future>(f: F) -> Option<F::Output> {
    let handle = tokio::runtime::Handle::try_current().ok()?;
    if handle.runtime_flavor() != tokio::runtime::RuntimeFlavor::MultiThread {
        return None;
    }
    Some(tokio::task::block_in_place(|| handle.block_on(f)))
}

#[cfg(test)]
mod tests {
    #[test]
    fn block_on_outside_a_runtime_is_none() {
        assert_eq!(super::block_on(async { 1 }), None);
    }

    #[tokio::test(flavor = "current_thread")]
    async fn block_on_in_current_thread_runtime_is_none() {
        assert_eq!(super::block_on(async { 1 }), None);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn block_on_in_multi_thread_runtime_runs() {
        assert_eq!(super::block_on(async { 1 }), Some(1));
    }
}
