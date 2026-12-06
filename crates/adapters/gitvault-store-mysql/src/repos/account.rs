//! `gitvault_repos::AccountLookup` over the legacy accounts tables.
//!
//! | `Account` field | Legacy storage |
//! |---|---|
//! | `id`, `login` | `users.id`, `users.login` (`utf8mb4_unicode_520_ci`, so `=` is case-insensitive) |
//! | `kind` | `users.type`: `'Organization'` (STI) or `'User'`; anything else (bots, mannequins) is not a repository owner here and reads as `None` |
//! | `has_business` | organization: a `business_organization_memberships` row; user: `false` (enterprise managed users are not modelled) |
//! | `archived` | organization: `users.archived_at IS NOT NULL` (packages/orgs/app/models/organization/archived_dependency.rb:12-14) |
//! | `members_can_create_repositories` | organization: `disable_members_can_create_repositories` not in `ALL_ALIASES` (lib/configurable/members_can_create_repositories.rb:11-16, :289-291) |
//! | `members_can_delete_repositories` | organization: `!config.enabled?("disable_members_can_delete_repositories")` (lib/configurable/members_can_delete_repositories.rb:76-80) |
//! | `default_new_repo_branch` | `default_new_repo_branch` entry, else `"main"` (lib/configurable/default_new_repo_branch.rb:89-97) |
//! | `created_at`, `updated_at` | not read here (`None`); the users adapter (`gitvault-store-mysql::accounts`) reads them for the account bodies |
//!
//! Configuration values cascade global < Business < User ([`crate::repos::config`]).

use std::collections::BTreeMap;

use gitvault_core::StorageError;
use gitvault_repos::{Account, AccountKind, AccountLookup};
use sqlx::{MySqlPool, Row};

use crate::repos::legacy::{self, config_key};
use crate::repos::{block_on, config, map_error, Pools};

/// The `users` columns this lookup reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserRow {
    pub id: u64,
    pub login: String,
    pub user_type: String,
    pub archived: bool,
}

/// Builds an `Account`. `None` for account types that do not own repositories here.
pub fn account_from_rows(row: UserRow, business: Option<u64>, cfg: &BTreeMap<String, String>) -> Option<Account> {
    let default_branch = cfg
        .get(config_key::DEFAULT_NEW_REPO_BRANCH)
        .filter(|v| !v.is_empty())
        .cloned()
        .unwrap_or_else(|| legacy::FALLBACK_DEFAULT_BRANCH.to_owned());
    let mut a = match row.user_type.as_str() {
        legacy::USERS_TYPE_USER => Account::user(row.id, &row.login),
        legacy::USERS_TYPE_ORGANIZATION => {
            let mut a = Account::org(row.id, &row.login);
            a.has_business = business.is_some();
            a.archived = row.archived;
            a.members_can_create_repositories = !cfg
                .get(config_key::DISABLE_MEMBERS_CAN_CREATE_REPOSITORIES)
                .is_some_and(|v| legacy::MEMBERS_CREATE_ALL_ALIASES.contains(&v.as_str()));
            a.members_can_delete_repositories = cfg
                .get(config_key::DISABLE_MEMBERS_CAN_DELETE_REPOSITORIES)
                .map(String::as_str)
                != Some(legacy::CONFIG_TRUE);
            a
        }
        _ => return None,
    };
    debug_assert!(matches!(a.kind, AccountKind::User | AccountKind::Organization));
    a.default_new_repo_branch = default_branch;
    Some(a)
}

#[derive(Clone)]
pub struct MysqlAccounts {
    users: MySqlPool,
    configurations: MySqlPool,
}

impl MysqlAccounts {
    pub fn new(pools: &Pools) -> Self {
        Self { users: pools.users.clone(), configurations: pools.configurations.clone() }
    }

    /// Async lookup by login (case-insensitive by collation) or id.
    pub async fn find(&self, login: Option<&str>, id: Option<u64>) -> Result<Option<Account>, StorageError> {
        let sql = "SELECT id, login, type, archived_at IS NOT NULL AS archived FROM users WHERE ";
        let q = match (login, id) {
            (Some(l), _) => sqlx::query(sqlx::AssertSqlSafe(format!("{sql}login = ?"))).bind(l.to_owned()),
            (None, Some(i)) => sqlx::query(sqlx::AssertSqlSafe(format!("{sql}id = ?"))).bind(i),
            (None, None) => return Ok(None),
        };
        let Some(r) = q.fetch_optional(&self.users).await.map_err(|e| map_error(&e, "users"))? else {
            return Ok(None);
        };
        let row = (|| {
            Ok::<_, sqlx::Error>(UserRow {
                id: r.try_get("id")?,
                login: r.try_get("login")?,
                user_type: r.try_get("type")?,
                archived: r.try_get::<i64, _>("archived")? != 0,
            })
        })()
        .map_err(|e| map_error(&e, "users"))?;
        let business = if row.user_type == legacy::USERS_TYPE_ORGANIZATION {
            business_of(&self.users, row.id).await?
        } else {
            None
        };
        let cfg = config::load(
            &self.configurations,
            &[
                config_key::DEFAULT_NEW_REPO_BRANCH,
                config_key::DISABLE_MEMBERS_CAN_CREATE_REPOSITORIES,
                config_key::DISABLE_MEMBERS_CAN_DELETE_REPOSITORIES,
            ],
            config::Targets { business, user: Some(row.id), repository: None },
        )
        .await?;
        Ok(account_from_rows(row, business, &cfg))
    }
}

/// The organization's business (`business_organization_memberships`, unique per org).
pub(crate) async fn business_of(pool: &MySqlPool, org: u64) -> Result<Option<u64>, StorageError> {
    sqlx::query_scalar::<_, i64>("SELECT CAST(business_id AS SIGNED) FROM business_organization_memberships WHERE organization_id = ?")
        .bind(org)
        .fetch_optional(pool)
        .await
        .map(|v| v.map(|b| b as u64))
        .map_err(|e| map_error(&e, "business_organization_memberships"))
}

/// Sync port: errors and calls outside a multi-threaded runtime read as `None`.
impl AccountLookup for MysqlAccounts {
    fn by_login(&self, login: &str) -> Option<Account> {
        block_on(self.find(Some(login), None))?.ok().flatten()
    }

    fn by_id(&self, id: u64) -> Option<Account> {
        block_on(self.find(None, Some(id)))?.ok().flatten()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(t: &str) -> UserRow {
        UserRow { id: 7, login: "acme".into(), user_type: t.into(), archived: true }
    }

    fn cfg(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    #[test]
    fn org_defaults() {
        let a = account_from_rows(row("Organization"), Some(3), &cfg(&[])).unwrap();
        assert_eq!(a.kind, AccountKind::Organization);
        assert!(a.has_business && a.archived);
        assert!(a.members_can_create_repositories && a.members_can_delete_repositories);
        assert_eq!(a.default_new_repo_branch, "main");
    }

    #[test]
    fn org_settings() {
        let c = cfg(&[
            ("disable_members_can_create_repositories", "true"),
            ("disable_members_can_delete_repositories", "true"),
            ("default_new_repo_branch", "trunk"),
        ]);
        let a = account_from_rows(row("Organization"), None, &c).unwrap();
        assert!(!a.has_business);
        assert!(!a.members_can_create_repositories && !a.members_can_delete_repositories);
        assert_eq!(a.default_new_repo_branch, "trunk");
        // Granular restriction still allows some visibility.
        let a = account_from_rows(row("Organization"), None, &cfg(&[("disable_members_can_create_repositories", "public")])).unwrap();
        assert!(a.members_can_create_repositories);
        let a = account_from_rows(row("Organization"), None, &cfg(&[("disable_members_can_delete_repositories", "false")])).unwrap();
        assert!(a.members_can_delete_repositories);
    }

    #[test]
    fn user_and_other_types() {
        let a = account_from_rows(row("User"), Some(3), &cfg(&[])).unwrap();
        assert_eq!(a.kind, AccountKind::User);
        assert!(!a.has_business && !a.archived);
        assert!(account_from_rows(row("Bot"), None, &cfg(&[])).is_none());
    }
}
