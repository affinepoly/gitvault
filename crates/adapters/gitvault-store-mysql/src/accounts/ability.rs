//! `gitvault_authz::AbilityStore` over the legacy permission tables.
//!
//! # What each port method reads
//!
//! | Method | Legacy source |
//! |---|---|
//! | `repo` | `repositories`: org-owned iff `organization_id = owner_id` (packages/repositories/app/models/repository.rb:553-559); `public`; archived iff `maintained = 0` (packages/repositories/app/models/repository/archived_dependency.rb:10-11, :25); locked iff `locked` or `disabled_at IS NOT NULL` or `active = 0` (`writable?`, repository.rb:1818-1824; `disabled?`, packages/repositories/app/models/git_repository_access.rb:256-258) |
//! | `user_grant`, `team_grant` | the direct `abilities` row actor -> `Repository`, overridden by a `user_roles` row on the same target when the role is custom or ranks higher (`direct_roles_for`, packages/repositories/app/models/repository/ability_dependency.rb:798-841) |
//! | `teams_of` | direct `abilities` User -> `Team` (`Team.user_ids_for`, packages/orgs/app/models/team.rb:326-346) |
//! | `parent_team` | `teams.tree_path` (packages/orgs/app/models/team/nested.rb:163-191, lib/arvore/node.rb:113-119) |
//! | `repo_grant_users` | direct `abilities` User -> `Repository` (`member_ids`) |
//! | `org_role` | highest `abilities` action User -> `Organization`, any priority: `admin` is owner (`can_sql_query` owner branch, packages/app_security/app/models/ability.rb:305-315), `read`/`write` member |
//! | `org_base_permission` | `configuration_entries` `default_repository_permission`, cascading global < Business < org with `final` (packages/substrate/app/models/configuration.rb:81-90, :461-477), default `read` (lib/configurable/default_repository_permission.rb:100-102, :269-271) |
//! | `custom_role` | `roles` with `owner_type = 'Organization'` and a preset `base_role_id` (`RepositoryRole#custom?`, packages/app_security/app/models/repository_role.rb:143-145), permissions from `role_permissions.action` |
//!
//! # Sync port, async driver
//!
//! `AbilityStore` is synchronous and sqlx is not. Each method runs its query
//! with `tokio::task::block_in_place` on the current runtime, so callers must
//! be inside a **multi-thread** tokio runtime; anywhere else the method returns
//! `Err` (the authorizer turns that into a deny). The async inherent methods
//! (`*_async`) are the same queries for async callers.

use std::collections::BTreeSet;
use std::future::Future;

use gitvault_authz::{
    AbilityAction, AbilityStore, CustomRole, OrgRole, Owner, RepoFacts, RepoRole, RoleRef, StoreError, Visibility,
};
use gitvault_core::{RepoId, StorageError};
use sqlx::{MySqlPool, Row};

use crate::accounts::legacy::{self, ability_type as at, priority};
use crate::map_error;

/// One pool per legacy keyspace. Pass the same pool more than once if they share a database.
#[derive(Clone)]
pub struct AbilityPools {
    /// `iam_abilities`: abilities, roles, role_permissions, user_roles.
    pub abilities: MySqlPool,
    /// `repositories`: repositories.
    pub repositories: MySqlPool,
    /// `usersd`: teams, business_organization_memberships.
    pub users: MySqlPool,
    /// Legacy `configurations` keyspace: configuration_entries.
    pub configurations: MySqlPool,
}

#[derive(Clone)]
pub struct MysqlAbilityStore {
    pools: AbilityPools,
}

// ---------------------------------------------------------------------------
// Rows and pure mappings
// ---------------------------------------------------------------------------

/// The `repositories` columns that affect authorization.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepoRow {
    pub owner_id: u64,
    pub organization_id: Option<u64>,
    pub public: Option<bool>,
    pub maintained: bool,
    pub locked: Option<bool>,
    /// `disabled_at IS NOT NULL`.
    pub disabled: bool,
    pub active: Option<bool>,
}

pub fn repo_facts(row: &RepoRow) -> RepoFacts {
    let owner = if row.organization_id == Some(row.owner_id) {
        Owner::Org(row.owner_id)
    } else {
        Owner::User(row.owner_id)
    };
    // NULL columns read as Ruby nil, which is falsy: `public? == false`
    // (private, fail closed), `locked == false`, `active? == false` (disabled).
    RepoFacts {
        owner,
        visibility: if row.public == Some(true) { Visibility::Public } else { Visibility::Private },
        archived: !row.maintained,
        locked: row.locked == Some(true) || row.disabled || row.active != Some(true),
    }
}

/// A `roles` row joined to its base role.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoleRow {
    pub id: u64,
    pub name: Vec<u8>,
    pub owner_id: Option<u64>,
    pub owner_type: Option<String>,
    pub target_type: Option<String>,
    /// Name of `base_role_id`'s row, if that row is a preset (no owner).
    pub base_preset_name: Option<Vec<u8>>,
}

impl RoleRow {
    /// `Role#preset?` (packages/app_security/app/models/role.rb:646-649), narrowed
    /// to the repository presets.
    fn preset(&self) -> Option<RepoRole> {
        if self.owner_id.is_none() && self.owner_type.is_none() {
            legacy::preset_repo_role(&self.name)
        } else {
            None
        }
    }

    /// `RepositoryRole#custom?`: not preset and has a base role
    /// (packages/app_security/app/models/repository_role.rb:143-145).
    fn custom(&self) -> bool {
        self.preset().is_none() && self.base_preset_name.is_some()
    }
}

/// `direct_roles_for` (ability_dependency.rb:798-841): the direct ability row
/// decides whether there is a grant at all; a `user_roles` role replaces its
/// action when the role is custom or ranks above it (:832-838).
/// A role that is neither (for example an internal role, or a role for
/// another target type) is ignored; legacy would raise on its nil rank.
pub fn direct_role(action: u64, role: Option<&RoleRow>) -> Result<RoleRef, StorageError> {
    let from_ability = RepoRole::from_action(legacy::ability_action(action)?);
    let Some(role) = role.filter(|r| r.target_type.as_deref() == Some(at::REPOSITORY)) else {
        return Ok(RoleRef::Preset(from_ability));
    };
    if role.custom() {
        return Ok(RoleRef::Custom(role.id));
    }
    Ok(match role.preset() {
        Some(p) if p > from_ability => RoleRef::Preset(p),
        _ => RoleRef::Preset(from_ability),
    })
}

/// Highest action over the user's abilities on the org.
pub fn org_role(max_action: Option<u64>) -> Result<Option<OrgRole>, StorageError> {
    Ok(match max_action.map(legacy::ability_action).transpose()? {
        None => None,
        Some(AbilityAction::Admin) => Some(OrgRole::Owner),
        Some(AbilityAction::Read | AbilityAction::Write) => Some(OrgRole::Member),
    })
}

/// A custom role row plus its permission names. Returns `None` for rows the
/// resolver must not use: not org-owned, or no preset base (fail closed).
pub fn custom_role(row: &RoleRow, permissions: Vec<String>) -> Option<CustomRole> {
    if !row.custom() || row.owner_type.as_deref() != Some(at::ORGANIZATION) {
        return None;
    }
    let base = legacy::preset_repo_role(row.base_preset_name.as_deref()?)?;
    Some(CustomRole { id: row.id, org: row.owner_id?, base, permissions: permissions.into_iter().collect::<BTreeSet<_>>() })
}

/// One `configuration_entries` row for `default_repository_permission`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfigEntry {
    pub target_type: String,
    pub value: String,
    pub is_final: bool,
}

/// `PRIORITY_ORDER_CASE` (configuration.rb:81-90): global 0, Business 1,
/// User 2. Organizations are `users` rows; their entries are matched as
/// `User` or `Organization` (see the crate report).
fn config_priority(target_type: &str) -> Option<u8> {
    match target_type {
        "global" => Some(0),
        "Business" => Some(1),
        "User" | "Organization" => Some(2),
        _ => None,
    }
}

/// `Configuration#async_load_entries` (configuration.rb:461-477): walk from
/// lowest priority up; a `final` entry stops higher ones from replacing it.
/// No entry means the org default, `read`.
pub fn org_base_permission(mut entries: Vec<ConfigEntry>) -> Result<Option<RepoRole>, StorageError> {
    entries.retain(|e| config_priority(&e.target_type).is_some());
    entries.sort_by_key(|e| config_priority(&e.target_type));
    let mut current: Option<&ConfigEntry> = None;
    for e in &entries {
        if current.is_some_and(|c| c.is_final) {
            continue;
        }
        current = Some(e);
    }
    match current {
        None => Ok(Some(RepoRole::Read)),
        Some(e) => legacy::default_permission(&e.value),
    }
}

// ---------------------------------------------------------------------------
// Queries
// ---------------------------------------------------------------------------

fn st(e: StorageError) -> StoreError {
    StoreError(format!("{e:?}"))
}

/// Runs `f` to completion from synchronous code on the current multi-thread runtime.
pub fn block_on<F: Future>(f: F) -> Result<F::Output, StoreError> {
    let handle = tokio::runtime::Handle::try_current()
        .map_err(|_| StoreError("MysqlAbilityStore needs a tokio runtime".into()))?;
    match handle.runtime_flavor() {
        tokio::runtime::RuntimeFlavor::MultiThread => Ok(tokio::task::block_in_place(|| handle.block_on(f))),
        _ => Err(StoreError("MysqlAbilityStore needs a multi-thread tokio runtime".into())),
    }
}

const ROLE_COLUMNS: &str = "r.id AS role_id, r.name AS role_name, r.owner_id AS role_owner_id, \
     r.owner_type AS role_owner_type, r.target_type AS role_target_type, \
     CASE WHEN base.id IS NOT NULL AND base.owner_id IS NULL AND base.owner_type IS NULL \
          THEN base.name END AS base_name";

fn role_row(row: &sqlx::mysql::MySqlRow) -> Result<Option<RoleRow>, sqlx::Error> {
    let Some(id) = row.try_get::<Option<u64>, _>("role_id")? else { return Ok(None) };
    Ok(Some(RoleRow {
        id,
        name: row.try_get("role_name")?,
        owner_id: row.try_get("role_owner_id")?,
        owner_type: row.try_get("role_owner_type")?,
        target_type: row.try_get("role_target_type")?,
        base_preset_name: row.try_get("base_name")?,
    }))
}

impl MysqlAbilityStore {
    pub fn new(pools: AbilityPools) -> Self {
        Self { pools }
    }

    /// Sets (or with `None` removes) the direct `abilities` row
    /// `actor -> subject`, in one `iam_abilities` transaction. Legacy keeps
    /// one direct row per identity (`index_abilities_by_identity`).
    pub async fn set_direct_ability(
        &self,
        actor_type: &'static str,
        actor_id: u64,
        subject_type: &'static str,
        subject_id: u64,
        action: Option<u8>,
    ) -> Result<(), StorageError> {
        let se = |e: sqlx::Error| map_error(&e, "abilities");
        let mut tx = self.pools.abilities.begin().await.map_err(se)?;
        let existing: Option<u64> = sqlx::query_scalar(
            "SELECT id FROM abilities WHERE actor_type = ? AND actor_id = ? AND subject_type = ? \
             AND subject_id = ? AND priority = ? ORDER BY id LIMIT 1 FOR UPDATE",
        )
        .bind(actor_type)
        .bind(actor_id)
        .bind(subject_type)
        .bind(subject_id)
        .bind(priority::DIRECT)
        .fetch_optional(&mut *tx)
        .await
        .map_err(se)?;
        let q = match (existing, action) {
            (None, None) => return Ok(()),
            (Some(id), None) => sqlx::query("DELETE FROM abilities WHERE id = ?").bind(id),
            (Some(id), Some(a)) => {
                sqlx::query("UPDATE abilities SET action = ?, updated_at = UTC_TIMESTAMP() WHERE id = ?").bind(a).bind(id)
            }
            (None, Some(a)) => sqlx::query(
                "INSERT INTO abilities (actor_id, actor_type, action, subject_id, subject_type, priority, \
                 created_at, updated_at, parent_id) VALUES (?, ?, ?, ?, ?, ?, UTC_TIMESTAMP(), UTC_TIMESTAMP(), 0)",
            )
            .bind(actor_id)
            .bind(actor_type)
            .bind(a)
            .bind(subject_id)
            .bind(subject_type)
            .bind(priority::DIRECT),
        };
        q.execute(&mut *tx).await.map_err(se)?;
        tx.commit().await.map_err(se)
    }

    /// A collaborator grant (`Repository#add_member`): the direct
    /// `abilities` row User -> `Repository`. Only the roles an `abilities`
    /// action expresses on its own (read, write, admin) are written; triage,
    /// maintain and custom roles need a `user_roles` row, which this adapter
    /// does not write yet, so they are refused instead of being downgraded.
    pub async fn grant_user_async(&self, user: u64, repo: RepoId, role: RoleRef) -> Result<(), StorageError> {
        let action = match role {
            RoleRef::Preset(RepoRole::Read) => legacy::action::READ,
            RoleRef::Preset(RepoRole::Write) => legacy::action::WRITE,
            RoleRef::Preset(RepoRole::Admin) => legacy::action::ADMIN,
            other => return Err(StorageError::Other(format!("role {other:?} needs user_roles, not written yet"))),
        };
        self.set_direct_ability(at::USER, user, at::REPOSITORY, repo.get(), Some(action)).await
    }

    /// Removes a collaborator's direct grant.
    pub async fn revoke_user_async(&self, user: u64, repo: RepoId) -> Result<(), StorageError> {
        self.set_direct_ability(at::USER, user, at::REPOSITORY, repo.get(), None).await
    }

    /// A team's grant on a repository (`Repository#add_team`): the direct
    /// `abilities` row Team -> `Repository`.
    ///
    /// # Parameters:
    /// - `team`: the team.
    /// - `repo`: the repository.
    /// - `role`: read, write or admin.
    ///
    /// # Returns
    /// Ok() when the row is written, Err() otherwise.
    ///
    /// # Errors
    /// For triage, maintain and custom roles (they need `user_roles`, not
    /// written yet), and on a database error.
    pub async fn grant_team_async(&self, team: u64, repo: RepoId, role: RoleRef) -> Result<(), StorageError> {
        let action = match role {
            RoleRef::Preset(RepoRole::Read) => legacy::action::READ,
            RoleRef::Preset(RepoRole::Write) => legacy::action::WRITE,
            RoleRef::Preset(RepoRole::Admin) => legacy::action::ADMIN,
            other => return Err(StorageError::Other(format!("role {other:?} needs user_roles, not written yet"))),
        };
        self.set_direct_ability(at::TEAM, team, at::REPOSITORY, repo.get(), Some(action)).await
    }

    /// Removes every team's direct grant on a repository (a transfer drops
    /// them).
    ///
    /// # Parameters:
    /// - `repo`: the repository.
    ///
    /// # Returns
    /// Ok() when done, Err() otherwise.
    ///
    /// # Errors
    /// On a database error.
    pub async fn revoke_teams_async(&self, repo: RepoId) -> Result<(), StorageError> {
        sqlx::query(
            "DELETE FROM abilities WHERE actor_type = ? AND subject_type = ? AND subject_id = ? AND priority = ?",
        )
        .bind(at::TEAM)
        .bind(at::REPOSITORY)
        .bind(repo.get())
        .bind(priority::DIRECT)
        .execute(&self.pools.abilities)
        .await
        .map_err(|e| map_error(&e, "abilities"))?;
        Ok(())
    }

    /// Team membership: the direct `abilities` row User -> `Team`, `read`
    /// for a member (`Team#add_member`).
    pub async fn add_team_member_async(&self, team: u64, user: u64) -> Result<(), StorageError> {
        self.set_direct_ability(at::USER, user, at::TEAM, team, Some(legacy::action::READ)).await
    }

    /// Organization role: `admin` for an owner, `read` for a member (see
    /// `org_role`).
    pub async fn set_org_role_async(&self, user: u64, org: u64, role: OrgRole) -> Result<(), StorageError> {
        let action = match role {
            OrgRole::Owner => legacy::action::ADMIN,
            _ => legacy::action::READ,
        };
        self.set_direct_ability(at::USER, user, at::ORGANIZATION, org, Some(action)).await
    }

    pub async fn repo_async(&self, repo: RepoId) -> Result<Option<RepoFacts>, StorageError> {
        let row = sqlx::query(
            "SELECT owner_id, organization_id, public, maintained, locked, \
             disabled_at IS NOT NULL AS disabled, active FROM repositories WHERE id = ?",
        )
        .bind(repo.get())
        .fetch_optional(&self.pools.repositories)
        .await
        .map_err(|e| map_error(&e, "repositories"))?;
        let Some(row) = row else { return Ok(None) };
        let r = (|| -> Result<RepoRow, sqlx::Error> {
            Ok(RepoRow {
                owner_id: row.try_get("owner_id")?,
                organization_id: row.try_get("organization_id")?,
                public: row.try_get("public")?,
                maintained: row.try_get("maintained")?,
                locked: row.try_get("locked")?,
                disabled: row.try_get("disabled")?,
                active: row.try_get("active")?,
            })
        })()
        .map_err(|e| map_error(&e, "repositories"))?;
        Ok(Some(repo_facts(&r)))
    }

    async fn grant(&self, actor_type: &'static str, actor: u64, repo: RepoId) -> Result<Option<RoleRef>, StorageError> {
        // `user_roles` allows one role per actor and target
        // (packages/app_security/app/models/user_role.rb:44-47); ORDER BY keeps it deterministic.
        let sql = format!(
            "SELECT CAST(a.action AS UNSIGNED) AS action, {ROLE_COLUMNS} \
             FROM abilities a \
             LEFT JOIN user_roles ur ON ur.actor_type = ? AND ur.actor_id = a.actor_id \
                  AND ur.target_type = 'Repository' AND ur.target_id = a.subject_id \
             LEFT JOIN roles r ON r.id = ur.role_id \
             LEFT JOIN roles base ON base.id = r.base_role_id \
             WHERE a.actor_type = ? AND a.actor_id = ? AND a.subject_type = 'Repository' \
               AND a.subject_id = ? AND a.priority = ? \
             ORDER BY a.id, ur.id LIMIT 1"
        );
        // The SQL is built from constants only.
        let row = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(actor_type)
            .bind(actor_type)
            .bind(actor)
            .bind(repo.get())
            .bind(priority::DIRECT)
            .fetch_optional(&self.pools.abilities)
            .await
            .map_err(|e| map_error(&e, "abilities"))?;
        let Some(row) = row else { return Ok(None) };
        let action: u64 = row.try_get("action").map_err(|e| map_error(&e, "abilities"))?;
        let role = role_row(&row).map_err(|e| map_error(&e, "roles"))?;
        direct_role(action, role.as_ref()).map(Some)
    }

    pub async fn user_grant_async(&self, user: u64, repo: RepoId) -> Result<Option<RoleRef>, StorageError> {
        self.grant(at::USER, user, repo).await
    }

    pub async fn team_grant_async(&self, team: u64, repo: RepoId) -> Result<Option<RoleRef>, StorageError> {
        self.grant(at::TEAM, team, repo).await
    }

    pub async fn teams_of_async(&self, user: u64) -> Result<Vec<u64>, StorageError> {
        sqlx::query_scalar(
            "SELECT DISTINCT subject_id FROM abilities WHERE actor_type = 'User' AND actor_id = ? \
             AND subject_type = 'Team' AND priority = ? ORDER BY subject_id",
        )
        .bind(user)
        .bind(priority::DIRECT)
        .fetch_all(&self.pools.abilities)
        .await
        .map_err(|e| map_error(&e, "abilities"))
    }

    /// Repositories with a direct `User` ability (collaborators).
    pub async fn user_grant_repos_async(&self, user: u64) -> Result<Vec<RepoId>, StorageError> {
        let ids: Vec<u64> = sqlx::query_scalar(
            "SELECT DISTINCT CAST(subject_id AS UNSIGNED) FROM abilities WHERE actor_type = 'User' AND actor_id = ? \
             AND subject_type = 'Repository' AND priority = ? ORDER BY 1",
        )
        .bind(user)
        .bind(priority::DIRECT)
        .fetch_all(&self.pools.abilities)
        .await
        .map_err(|e| map_error(&e, "abilities"))?;
        Ok(ids.into_iter().filter_map(RepoId::new).collect())
    }

    /// Organizations with any `User` ability row for the user (members hold
    /// read, owners admin; see `org_role`).
    pub async fn orgs_of_async(&self, user: u64) -> Result<Vec<u64>, StorageError> {
        sqlx::query_scalar(
            "SELECT DISTINCT CAST(subject_id AS UNSIGNED) FROM abilities WHERE actor_type = 'User' AND actor_id = ? \
             AND subject_type = 'Organization' ORDER BY 1",
        )
        .bind(user)
        .fetch_all(&self.pools.abilities)
        .await
        .map_err(|e| map_error(&e, "abilities"))
    }

    /// Users with a direct ability on the repository (its collaborators).
    pub async fn repo_grant_users_async(&self, repo: RepoId) -> Result<Vec<u64>, StorageError> {
        sqlx::query_scalar(
            "SELECT DISTINCT CAST(actor_id AS UNSIGNED) FROM abilities WHERE actor_type = 'User' \
             AND subject_type = 'Repository' AND subject_id = ? AND priority = ? ORDER BY 1",
        )
        .bind(repo.get())
        .bind(priority::DIRECT)
        .fetch_all(&self.pools.abilities)
        .await
        .map_err(|e| map_error(&e, "abilities"))
    }

    pub async fn parent_team_async(&self, team: u64) -> Result<Option<u64>, StorageError> {
        let path: Option<Option<Vec<u8>>> = sqlx::query_scalar("SELECT tree_path FROM teams WHERE id = ?")
            .bind(team)
            .fetch_optional(&self.pools.users)
            .await
            .map_err(|e| map_error(&e, "teams"))?;
        legacy::parent_from_tree_path(team, path.flatten().as_deref())
    }

    pub async fn org_role_async(&self, user: u64, org: u64) -> Result<Option<OrgRole>, StorageError> {
        let max: Option<u64> = sqlx::query_scalar(
            "SELECT CAST(MAX(action) AS UNSIGNED) FROM abilities WHERE actor_type = 'User' \
             AND actor_id = ? AND subject_type = 'Organization' AND subject_id = ?",
        )
        .bind(user)
        .bind(org)
        .fetch_one(&self.pools.abilities)
        .await
        .map_err(|e| map_error(&e, "abilities"))?;
        org_role(max)
    }

    pub async fn org_base_permission_async(&self, org: u64) -> Result<Option<RepoRole>, StorageError> {
        // `Organization#async_configuration_owner` is the business, else global
        // (packages/orgs/app/models/organization/configuration_dependency.rb:116-118).
        let business: Option<u64> = sqlx::query_scalar(
            "SELECT CAST(business_id AS UNSIGNED) FROM business_organization_memberships WHERE organization_id = ?",
        )
        .bind(org)
        .fetch_optional(&self.pools.users)
        .await
        .map_err(|e| map_error(&e, "business_organization_memberships"))?;
        let rows = sqlx::query(
            "SELECT target_type, value, final FROM configuration_entries WHERE name = ? AND ( \
               target_type = 'global' \
               OR (target_type = 'Business' AND target_id = ?) \
               OR (target_type IN ('User', 'Organization') AND target_id = ?))",
        )
        .bind(legacy::DEFAULT_REPOSITORY_PERMISSION_KEY)
        // 0 matches no business: ids start at 1.
        .bind(business.unwrap_or(0))
        .bind(org)
        .fetch_all(&self.pools.configurations)
        .await
        .map_err(|e| map_error(&e, "configuration_entries"))?;
        let entries = rows
            .iter()
            .map(|r| {
                Ok(ConfigEntry {
                    target_type: r.try_get("target_type")?,
                    value: r.try_get("value")?,
                    is_final: r.try_get("final")?,
                })
            })
            .collect::<Result<Vec<_>, sqlx::Error>>()
            .map_err(|e| map_error(&e, "configuration_entries"))?;
        org_base_permission(entries)
    }

    /// `update_default_repository_permission`
    /// (lib/configurable/default_repository_permission.rb:56-80): the
    /// organization's own `default_repository_permission` entry. `read`, the
    /// cleared value, removes the entry; `none`, `write` and `admin` are
    /// stored (not final).
    ///
    /// # Parameters:
    /// - `org`: the organization.
    /// - `role`: the base role; `None` is `none`.
    ///
    /// # Note
    /// The updater recorded is the organization itself: the port carries no
    /// actor. Legacy's background sync of per-repository abilities is not
    /// needed here, because [`Self::org_base_permission_async`] reads the
    /// entry directly.
    ///
    /// # Errors
    /// `StorageError::Other` for a role legacy does not allow as a base
    /// permission (triage, maintain); a storage error from the write.
    pub async fn set_org_base_permission_async(&self, org: u64, role: Option<RepoRole>) -> Result<(), StorageError> {
        let value = match role {
            None => "none",
            Some(RepoRole::Read) => {
                sqlx::query("DELETE FROM configuration_entries WHERE target_type = 'User' AND target_id = ? AND name = ?")
                    .bind(org)
                    .bind(legacy::DEFAULT_REPOSITORY_PERMISSION_KEY)
                    .execute(&self.pools.configurations)
                    .await
                    .map_err(|e| map_error(&e, "configuration_entries"))?;
                return Ok(());
            }
            Some(RepoRole::Write) => "write",
            Some(RepoRole::Admin) => "admin",
            Some(other) => {
                return Err(StorageError::Other(format!("default_repository_permission: {other:?} is not a base permission")))
            }
        };
        sqlx::query(
            "INSERT INTO configuration_entries (target_id, target_type, updater_id, name, value, final, created_at, updated_at) \
             VALUES (?, 'User', ?, ?, ?, 0, UTC_TIMESTAMP(), UTC_TIMESTAMP()) \
             ON DUPLICATE KEY UPDATE value = VALUES(value), final = VALUES(final), updater_id = VALUES(updater_id), \
             updated_at = UTC_TIMESTAMP()",
        )
        .bind(org)
        .bind(org)
        .bind(legacy::DEFAULT_REPOSITORY_PERMISSION_KEY)
        .bind(value)
        .execute(&self.pools.configurations)
        .await
        .map_err(|e| map_error(&e, "configuration_entries"))?;
        Ok(())
    }

    pub async fn custom_role_async(&self, id: u64) -> Result<Option<CustomRole>, StorageError> {
        let sql = format!(
            "SELECT {ROLE_COLUMNS} FROM roles r LEFT JOIN roles base ON base.id = r.base_role_id WHERE r.id = ?"
        );
        // The SQL is built from constants only.
        let row = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(id)
            .fetch_optional(&self.pools.abilities)
            .await
            .map_err(|e| map_error(&e, "roles"))?;
        let Some(role) = row.as_ref().map(role_row).transpose().map_err(|e| map_error(&e, "roles"))?.flatten() else {
            return Ok(None);
        };
        let permissions: Vec<String> =
            sqlx::query_scalar("SELECT action FROM role_permissions WHERE role_id = ? ORDER BY id")
                .bind(id)
                .fetch_all(&self.pools.abilities)
                .await
                .map_err(|e| map_error(&e, "role_permissions"))?;
        Ok(custom_role(&role, permissions))
    }
}

impl AbilityStore for MysqlAbilityStore {
    fn repo(&self, repo: RepoId) -> Result<Option<RepoFacts>, StoreError> {
        block_on(self.repo_async(repo))?.map_err(st)
    }
    fn user_grant(&self, user: u64, repo: RepoId) -> Result<Option<RoleRef>, StoreError> {
        block_on(self.user_grant_async(user, repo))?.map_err(st)
    }
    fn team_grant(&self, team: u64, repo: RepoId) -> Result<Option<RoleRef>, StoreError> {
        block_on(self.team_grant_async(team, repo))?.map_err(st)
    }
    fn teams_of(&self, user: u64) -> Result<Vec<u64>, StoreError> {
        block_on(self.teams_of_async(user))?.map_err(st)
    }
    fn parent_team(&self, team: u64) -> Result<Option<u64>, StoreError> {
        block_on(self.parent_team_async(team))?.map_err(st)
    }
    fn org_role(&self, user: u64, org: u64) -> Result<Option<OrgRole>, StoreError> {
        block_on(self.org_role_async(user, org))?.map_err(st)
    }
    fn org_base_permission(&self, org: u64) -> Result<Option<RepoRole>, StoreError> {
        block_on(self.org_base_permission_async(org))?.map_err(st)
    }
    fn custom_role(&self, id: u64) -> Result<Option<CustomRole>, StoreError> {
        block_on(self.custom_role_async(id))?.map_err(st)
    }
    fn user_grant_repos(&self, user: u64) -> Result<Vec<RepoId>, StoreError> {
        block_on(self.user_grant_repos_async(user))?.map_err(st)
    }
    fn orgs_of(&self, user: u64) -> Result<Vec<u64>, StoreError> {
        block_on(self.orgs_of_async(user))?.map_err(st)
    }
    fn repo_grant_users(&self, repo: RepoId) -> Result<Vec<u64>, StoreError> {
        block_on(self.repo_grant_users_async(repo))?.map_err(st)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo_row() -> RepoRow {
        RepoRow {
            owner_id: 7,
            organization_id: None,
            public: Some(true),
            maintained: true,
            locked: Some(false),
            disabled: false,
            active: Some(true),
        }
    }

    #[test]
    fn repo_owner_kind_follows_organization_id() {
        let mut r = repo_row();
        assert_eq!(repo_facts(&r).owner, Owner::User(7));
        r.organization_id = Some(7);
        assert_eq!(repo_facts(&r).owner, Owner::Org(7));
        // A private fork of an org repo carries the org id but is user-owned (repository.rb:553-555).
        r.organization_id = Some(9);
        assert_eq!(repo_facts(&r).owner, Owner::User(7));
    }

    #[test]
    fn repo_state_columns() {
        let r = repo_row();
        let f = repo_facts(&r);
        assert_eq!((f.visibility, f.archived, f.locked), (Visibility::Public, false, false));
        assert_eq!(repo_facts(&RepoRow { public: Some(false), ..r.clone() }).visibility, Visibility::Private);
        assert_eq!(repo_facts(&RepoRow { public: None, ..r.clone() }).visibility, Visibility::Private);
        assert!(repo_facts(&RepoRow { maintained: false, ..r.clone() }).archived);
        assert!(repo_facts(&RepoRow { locked: Some(true), ..r.clone() }).locked);
        assert!(!repo_facts(&RepoRow { locked: None, ..r.clone() }).locked);
        assert!(repo_facts(&RepoRow { disabled: true, ..r.clone() }).locked);
        assert!(repo_facts(&RepoRow { active: Some(false), ..r.clone() }).locked);
        assert!(repo_facts(&RepoRow { active: None, ..r }).locked);
    }

    fn preset(id: u64, name: &str) -> RoleRow {
        RoleRow {
            id,
            name: name.as_bytes().to_vec(),
            owner_id: None,
            owner_type: None,
            target_type: Some("Repository".into()),
            base_preset_name: None,
        }
    }

    fn custom(id: u64, org: u64, base: &str) -> RoleRow {
        RoleRow {
            id,
            name: b"Deployer".to_vec(),
            owner_id: Some(org),
            owner_type: Some("Organization".into()),
            target_type: Some("Repository".into()),
            base_preset_name: Some(base.as_bytes().to_vec()),
        }
    }

    #[test]
    fn direct_role_without_user_role_uses_ability_action() {
        assert_eq!(direct_role(0, None).unwrap(), RoleRef::Preset(RepoRole::Read));
        assert_eq!(direct_role(1, None).unwrap(), RoleRef::Preset(RepoRole::Write));
        assert_eq!(direct_role(2, None).unwrap(), RoleRef::Preset(RepoRole::Admin));
        assert!(direct_role(5, None).is_err());
    }

    #[test]
    fn higher_preset_role_replaces_action_lower_does_not() {
        // triage is stored as a read ability plus a triage user_role.
        assert_eq!(direct_role(0, Some(&preset(3, "triage"))).unwrap(), RoleRef::Preset(RepoRole::Triage));
        assert_eq!(direct_role(1, Some(&preset(4, "maintain"))).unwrap(), RoleRef::Preset(RepoRole::Maintain));
        assert_eq!(direct_role(2, Some(&preset(4, "maintain"))).unwrap(), RoleRef::Preset(RepoRole::Admin));
        assert_eq!(direct_role(1, Some(&preset(3, "triage"))).unwrap(), RoleRef::Preset(RepoRole::Write));
    }

    #[test]
    fn custom_role_always_wins_and_unknown_roles_are_ignored() {
        assert_eq!(direct_role(2, Some(&custom(50, 9, "read"))).unwrap(), RoleRef::Custom(50));
        let internal = preset(6, "vulnerability_reporter");
        assert_eq!(direct_role(0, Some(&internal)).unwrap(), RoleRef::Preset(RepoRole::Read));
        let other_target = RoleRow { target_type: Some("Organization".into()), ..preset(7, "admin") };
        assert_eq!(direct_role(0, Some(&other_target)).unwrap(), RoleRef::Preset(RepoRole::Read));
        // An owned role named like a preset is not preset; without a base it is not custom either.
        let owned_no_base = RoleRow { owner_id: Some(9), owner_type: Some("Organization".into()), ..preset(8, "admin") };
        assert_eq!(direct_role(0, Some(&owned_no_base)).unwrap(), RoleRef::Preset(RepoRole::Read));
    }

    #[test]
    fn org_roles() {
        assert_eq!(org_role(None).unwrap(), None);
        assert_eq!(org_role(Some(0)).unwrap(), Some(OrgRole::Member));
        assert_eq!(org_role(Some(1)).unwrap(), Some(OrgRole::Member));
        assert_eq!(org_role(Some(2)).unwrap(), Some(OrgRole::Owner));
        assert!(org_role(Some(9)).is_err());
    }

    #[test]
    fn custom_role_mapping() {
        let c = custom_role(&custom(50, 9, "write"), vec!["bypass_branch_protection".into()]).unwrap();
        assert_eq!(c.id, 50);
        assert_eq!(c.org, 9);
        assert_eq!(c.base, RepoRole::Write);
        assert!(c.permissions.contains("bypass_branch_protection"));
        // Presets, business-owned roles and roles with a non-preset base are not custom repo roles here.
        assert_eq!(custom_role(&preset(1, "read"), vec![]), None);
        let business = RoleRow { owner_type: Some("Business".into()), ..custom(51, 9, "read") };
        assert_eq!(custom_role(&business, vec![]), None);
        let bad_base = custom(52, 9, "superuser");
        assert_eq!(custom_role(&bad_base, vec![]), None);
        let no_base = RoleRow { base_preset_name: None, ..custom(53, 9, "read") };
        assert_eq!(custom_role(&no_base, vec![]), None);
    }

    fn entry(t: &str, v: &str, f: bool) -> ConfigEntry {
        ConfigEntry { target_type: t.into(), value: v.into(), is_final: f }
    }

    #[test]
    fn base_permission_cascade() {
        assert_eq!(org_base_permission(vec![]).unwrap(), Some(RepoRole::Read));
        assert_eq!(org_base_permission(vec![entry("User", "none", false)]).unwrap(), None);
        assert_eq!(org_base_permission(vec![entry("Organization", "write", false)]).unwrap(), Some(RepoRole::Write));
        // Org overrides a non-final business entry, whatever the row order.
        assert_eq!(
            org_base_permission(vec![entry("User", "admin", false), entry("Business", "read", false)]).unwrap(),
            Some(RepoRole::Admin)
        );
        // A final business policy wins.
        assert_eq!(
            org_base_permission(vec![entry("User", "admin", false), entry("Business", "none", true)]).unwrap(),
            None
        );
        // A final global entry beats both.
        assert_eq!(
            org_base_permission(vec![
                entry("Business", "admin", true),
                entry("global", "read", true),
                entry("User", "write", false)
            ])
            .unwrap(),
            Some(RepoRole::Read)
        );
        assert!(org_base_permission(vec![entry("User", "bogus", false)]).is_err());
        // Unrelated target types are ignored.
        assert_eq!(org_base_permission(vec![entry("Repository", "admin", false)]).unwrap(), Some(RepoRole::Read));
    }

    #[test]
    fn block_on_needs_a_multi_thread_runtime() {
        assert!(block_on(async { 1 }).is_err());
        let rt = tokio::runtime::Builder::new_current_thread().build().unwrap();
        assert!(rt.block_on(async { block_on(async { 1 }) }).is_err());
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(1).build().unwrap();
        assert_eq!(rt.block_on(async { block_on(async { 1 }) }).unwrap(), 1);
    }
}
