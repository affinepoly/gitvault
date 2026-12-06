//! `gitvault_apps::AppStore` over the legacy tables.
//!
//! # Storage mapping
//!
//! | Model | Legacy storage |
//! |---|---|
//! | `Integration.id`, `.name`, `.slug` | `integrations` (rows with `deleted_at` set read as absent) |
//! | `Integration.client_id` | `integrations.key` (unique; `utf8mb3_general_ci`, so `=` is case-insensitive) |
//! | `Integration.owner` | `owner_type`/`owner_id`; `User` is split into user/org by `users.type` (usersd) |
//! | `Integration.visibility`, `.state` | `visibility` tinyint, `state` int + `suspended_reason` ([`crate::credentials::legacy`]) |
//! | `Integration.gitvault_owned` | `owner_id == GitVault.trusted_apps_owner_id` (integration.rb:885-887), configured with [`MysqlAppStore::with_trusted_apps_owner`] |
//! | `Integration.latest_version` | `MAX(integration_versions.number)` |
//! | public keys | `integration_keys.public_pem` (authnd), oldest first |
//! | `IntegrationVersion.permissions` | `default_integration_permissions` (`resource`, `action`) by `integration_version_id` |
//! | `IntegrationVersion.events`, `Installation.events` | `hook_event_subscriptions` (`subscriber_type` `IntegrationVersion` / `IntegrationInstallation`) |
//! | `Installation` row | `integration_installations` (authnd); `target_type` is the STI base class |
//! | `Installation.permissions`, `.repository_selection` | `permissions` rows with `actor_type = 'IntegrationInstallation'` (`permission_results`, permission_grantable.rb:61-77); `User/repositories/<r>` means all repositories, `Repository/<r>` one repository |
//! | suspension | `integrator_suspended(_at)`, `user_suspended_by_id`, `user_suspended_at` (Unix seconds) |
//!
//! `connect_app` and `attribution_only` have no column here (enterprise
//! installations and `Apps::Privileged` live elsewhere); they read `false`.
//!
//! # Atomicity
//!
//! `save_installation` writes three keyspaces, one transaction each, in this order:
//! 1. `authnd`: the target's existing row is locked (`SELECT ... FOR UPDATE`
//!    on the unique `(integration_id, target_id, target_type)` key); a
//!    different id there is `Conflict`. The row is then upserted together with
//!    `permissions_cache` and `repository_selection_cache`.
//! 2. `permissions`: the installation's rows are locked, deleted and rewritten.
//! 3. `apps` (`hook_event_subscriptions`): the installation's events are replaced.
//!
//! A failure after step 1 leaves the row with its old permissions or events;
//! saving again converges. Legacy has the same split (Vitess cross-keyspace,
//! `autosave_has_many_after_commit`, integration_version.rb:35-40).

use std::collections::{BTreeMap, BTreeSet};

use gitvault_apps::installation::{Installation, InstallationId, RepositorySelection};
use gitvault_apps::integration::{Integration, IntegrationId};
use gitvault_apps::ports::AppStore;
use gitvault_apps::version::IntegrationVersion;
use gitvault_apps::Level;
use gitvault_core::{RepoId, StorageError};
use sqlx::{MySql, MySqlPool, Row, Transaction};

use crate::credentials::legacy::{self, actor_type, subscriber_type, PermissionRow};
use crate::credentials::{bad_data, map_error, CredentialPools};

#[derive(Clone)]
pub struct MysqlAppStore {
    pub(crate) pools: CredentialPools,
    trusted_apps_owner_id: Option<u64>,
}

// ---------------------------------------------------------------------------
// Rows and pure mappings
// ---------------------------------------------------------------------------

/// An `integrations` row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IntegrationRow {
    pub id: u64,
    pub owner_id: u64,
    pub owner_type: String,
    pub name: String,
    pub slug: String,
    pub key: Option<String>,
    pub visibility: i64,
    pub state: i64,
    pub suspended_reason: Option<String>,
}

pub fn integration_from_row(
    row: IntegrationRow,
    owner_users_type: Option<&str>,
    latest_version: u32,
    trusted_apps_owner_id: Option<u64>,
) -> Result<Integration, StorageError> {
    Ok(Integration {
        id: IntegrationId(row.id),
        client_id: row
            .key
            .ok_or_else(|| bad_data(format!("integration {} has no key", row.id)))?,
        name: row.name,
        slug: row.slug,
        owner: legacy::account(&row.owner_type, row.owner_id, owner_users_type)?,
        visibility: legacy::visibility(row.visibility)?,
        state: legacy::app_state(row.state, row.suspended_reason)?,
        gitvault_owned: trusted_apps_owner_id == Some(row.owner_id),
        connect_app: false,
        attribution_only: false,
        latest_version,
    })
}

pub fn version_from_rows(
    integration_id: u64,
    number: u32,
    permissions: &[(String, i64)],
    events: Vec<String>,
) -> Result<IntegrationVersion, StorageError> {
    let mut p = BTreeMap::new();
    for (resource, a) in permissions {
        p.insert(resource.clone(), legacy::level(*a)?);
    }
    Ok(IntegrationVersion {
        integration_id: IntegrationId(integration_id),
        number,
        permissions: p,
        events,
    })
}

/// An `integration_installations` row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstallationRow {
    pub id: u64,
    pub integration_id: u64,
    pub target_id: u64,
    pub target_type: String,
    pub integration_version_number: i64,
    pub repository_selection_cache: Option<String>,
    pub user_suspended_by_id: Option<u64>,
    pub user_suspended_at: Option<i64>,
    pub integrator_suspended: bool,
    pub integrator_suspended_at: Option<i64>,
}

/// Builds an `Installation`. Repository coverage comes from the permission
/// rows; with no repository rows, `repository_selection_cache` decides
/// between all and an empty selection.
pub fn installation_from_rows(
    row: InstallationRow,
    target_users_type: Option<&str>,
    permissions: &[PermissionRow],
    events: Vec<String>,
) -> Result<Installation, StorageError> {
    let decoded = legacy::decode_permissions(permissions)?;
    let selection = if decoded.all_repositories {
        RepositorySelection::All
    } else if !decoded.repository_ids.is_empty() {
        RepositorySelection::Selected(repo_ids(&decoded.repository_ids)?)
    } else {
        match row.repository_selection_cache.as_deref() {
            Some(legacy::REPO_SELECTION_ALL) => RepositorySelection::All,
            Some(legacy::REPO_SELECTION_SELECTED) | None => {
                RepositorySelection::Selected(BTreeSet::new())
            }
            Some(other) => {
                return Err(bad_data(format!(
                    "unknown repository_selection_cache {other}"
                )))
            }
        }
    };
    let user_suspended = match (row.user_suspended_by_id, row.user_suspended_at) {
        (Some(by), Some(at)) => Some((by, at)),
        (None, None) => None,
        _ => {
            return Err(bad_data(format!(
                "installation {} has half a user suspension",
                row.id
            )))
        }
    };
    let integrator_suspended_at = match (row.integrator_suspended, row.integrator_suspended_at) {
        (true, Some(at)) => Some(at),
        (false, _) => None,
        (true, None) => {
            return Err(bad_data(format!(
                "installation {} is suspended without a time",
                row.id
            )))
        }
    };
    Ok(Installation {
        id: InstallationId(row.id),
        integration_id: IntegrationId(row.integration_id),
        target: legacy::account(&row.target_type, row.target_id, target_users_type)?,
        repository_selection: selection,
        version_number: u32::try_from(row.integration_version_number)
            .map_err(|_| bad_data(format!("installation {} has a bad version number", row.id)))?,
        permissions: decoded.permissions,
        events,
        integrator_suspended_at,
        user_suspended,
    })
}

/// Repository ids as `RepoId`s; 0 is not a valid id.
pub(crate) fn repo_ids<'a>(
    ids: impl IntoIterator<Item = &'a u64>,
) -> Result<BTreeSet<RepoId>, StorageError> {
    ids.into_iter()
        .map(|id| RepoId::new(*id).ok_or_else(|| bad_data("repository id 0")))
        .collect()
}

/// The `permissions` rows for an installation.
pub fn installation_permission_rows(
    i: &Installation,
) -> Result<Vec<(String, u64, i64)>, StorageError> {
    let (all, ids) = match &i.repository_selection {
        RepositorySelection::All => (true, BTreeSet::new()),
        RepositorySelection::Selected(s) => (false, s.iter().map(|r| r.get()).collect()),
    };
    legacy::encode_permissions(&i.permissions, i.target, all, &ids)
}

/// `permissions_cache`: the `permission_results` hash as JSON (integration_installation.rb:962-975).
pub fn permissions_cache(perms: &BTreeMap<String, Level>) -> String {
    let m: serde_json::Map<String, serde_json::Value> = perms
        .iter()
        .map(|(k, v)| (k.clone(), v.as_str().into()))
        .collect();
    serde_json::Value::Object(m).to_string()
}

// ---------------------------------------------------------------------------
// Store
// ---------------------------------------------------------------------------

const INTEGRATION_COLUMNS: &str =
    "id, owner_id, owner_type, name, slug, `key`, visibility, state, suspended_reason";

fn integration_row(r: &sqlx::mysql::MySqlRow) -> Result<IntegrationRow, sqlx::Error> {
    Ok(IntegrationRow {
        id: r.try_get("id")?,
        owner_id: r.try_get("owner_id")?,
        owner_type: r.try_get("owner_type")?,
        name: r.try_get("name")?,
        slug: r.try_get("slug")?,
        key: r.try_get("key")?,
        visibility: i64::from(r.try_get::<i8, _>("visibility")?),
        state: i64::from(r.try_get::<i32, _>("state")?),
        suspended_reason: r.try_get("suspended_reason")?,
    })
}

impl MysqlAppStore {
    pub fn new(pools: CredentialPools) -> Self {
        Self {
            pools,
            trusted_apps_owner_id: None,
        }
    }

    /// `GitVault.trusted_apps_owner_id` (lib/github/config/first_party_apps.rb:67).
    pub fn with_trusted_apps_owner(mut self, owner_id: u64) -> Self {
        self.trusted_apps_owner_id = Some(owner_id);
        self
    }

    async fn users_type(&self, poly_type: &str, id: u64) -> Result<Option<String>, StorageError> {
        if poly_type == "Business" {
            return Ok(None);
        }
        sqlx::query_scalar::<_, String>("SELECT `type` FROM users WHERE id = ?")
            .bind(id)
            .fetch_optional(&self.pools.users)
            .await
            .map_err(|e| map_error(&e, "users"))
    }

    async fn integration_where(
        &self,
        clause: &str,
        arg: QueryArg<'_>,
    ) -> Result<Option<Integration>, StorageError> {
        let sql = format!(
            "SELECT {INTEGRATION_COLUMNS} FROM integrations WHERE {clause} AND deleted_at IS NULL"
        );
        let q = sqlx::query(sqlx::AssertSqlSafe(sql));
        let q = match arg {
            QueryArg::Id(id) => q.bind(id),
            QueryArg::Str(s) => q.bind(s),
        };
        let Some(r) = q
            .fetch_optional(&self.pools.apps)
            .await
            .map_err(|e| map_error(&e, "integrations"))?
        else {
            return Ok(None);
        };
        let row = integration_row(&r).map_err(|e| map_error(&e, "integrations"))?;
        let latest: Option<i32> = sqlx::query_scalar(
            "SELECT MAX(number) FROM integration_versions WHERE integration_id = ?",
        )
        .bind(row.id)
        .fetch_one(&self.pools.apps)
        .await
        .map_err(|e| map_error(&e, "integration_versions"))?;
        let latest =
            u32::try_from(latest.unwrap_or(0)).map_err(|_| bad_data("negative version number"))?;
        let ut = self.users_type(&row.owner_type, row.owner_id).await?;
        integration_from_row(row, ut.as_deref(), latest, self.trusted_apps_owner_id).map(Some)
    }

    async fn events(&self, subscriber: &str, id: u64) -> Result<Vec<String>, StorageError> {
        sqlx::query_scalar(
            "SELECT name FROM hook_event_subscriptions WHERE subscriber_type = ? AND subscriber_id = ? ORDER BY name",
        )
        .bind(subscriber)
        .bind(id)
        .fetch_all(&self.pools.apps)
        .await
        .map_err(|e| map_error(&e, "hook_event_subscriptions"))
    }

    pub(crate) async fn load_installation(
        &self,
        id: u64,
    ) -> Result<Option<Installation>, StorageError> {
        let r = sqlx::query(
            "SELECT id, integration_id, target_id, target_type, integration_version_number, \
             repository_selection_cache, user_suspended_by_id, user_suspended_at, \
             integrator_suspended, integrator_suspended_at \
             FROM integration_installations WHERE id = ?",
        )
        .bind(id as i64)
        .fetch_optional(&self.pools.authnd)
        .await
        .map_err(|e| map_error(&e, "integration_installations"))?;
        let Some(r) = r else { return Ok(None) };
        let row = (|| -> Result<InstallationRow, sqlx::Error> {
            Ok(InstallationRow {
                id: r.try_get::<i64, _>("id")? as u64,
                integration_id: r.try_get("integration_id")?,
                target_id: r.try_get("target_id")?,
                target_type: r.try_get("target_type")?,
                integration_version_number: i64::from(
                    r.try_get::<i32, _>("integration_version_number")?,
                ),
                repository_selection_cache: r.try_get("repository_selection_cache")?,
                user_suspended_by_id: r.try_get("user_suspended_by_id")?,
                user_suspended_at: r.try_get("user_suspended_at")?,
                integrator_suspended: r.try_get("integrator_suspended")?,
                integrator_suspended_at: r.try_get("integrator_suspended_at")?,
            })
        })()
        .map_err(|e| map_error(&e, "integration_installations"))?;
        let perms =
            permission_rows(&self.pools.permissions, actor_type::INSTALLATION, row.id).await?;
        let events = self.events(subscriber_type::INSTALLATION, row.id).await?;
        let ut = self.users_type(&row.target_type, row.target_id).await?;
        installation_from_rows(row, ut.as_deref(), &perms, events).map(Some)
    }

    async fn store_installation(&self, i: &Installation) -> Result<(), StorageError> {
        let perm_rows = installation_permission_rows(i)?;
        let version_id: Option<u64> = sqlx::query_scalar(
            "SELECT id FROM integration_versions WHERE integration_id = ? AND number = ? ORDER BY id LIMIT 1",
        )
        .bind(i.integration_id.0)
        .bind(i.version_number)
        .fetch_optional(&self.pools.apps)
        .await
        .map_err(|e| map_error(&e, "integration_versions"))?;
        let version_id = version_id.ok_or_else(|| {
            bad_data(format!(
                "integration {} has no version {}",
                i.integration_id.0, i.version_number
            ))
        })?;
        let target_type = legacy::account_poly_type(i.target.kind);
        let (user_by, user_at) = match i.user_suspended {
            Some((by, at)) => (Some(by), Some(at)),
            None => (None, None),
        };

        // 1. authnd
        let mut tx = self
            .pools
            .authnd
            .begin()
            .await
            .map_err(|e| map_error(&e, "transaction"))?;
        let existing: Option<i64> = sqlx::query_scalar(
            "SELECT id FROM integration_installations \
             WHERE integration_id = ? AND target_id = ? AND target_type = ? FOR UPDATE",
        )
        .bind(i.integration_id.0)
        .bind(i.target.id)
        .bind(target_type)
        .fetch_optional(&mut *tx)
        .await
        .map_err(|e| map_error(&e, "integration_installations"))?;
        if existing.is_some_and(|e| e as u64 != i.id.0) {
            return Err(StorageError::Conflict {
                table: "integration_installations",
            });
        }
        sqlx::query(
            "INSERT INTO integration_installations \
             (id, integration_id, target_id, target_type, created_at, updated_at, integration_version_id, \
              integration_version_number, permissions_cache, repository_selection_cache, \
              user_suspended_by_id, user_suspended_at, integrator_suspended, integrator_suspended_at) \
             VALUES (?, ?, ?, ?, UTC_TIMESTAMP(), UTC_TIMESTAMP(), ?, ?, ?, ?, ?, ?, ?, ?) \
             ON DUPLICATE KEY UPDATE integration_id = VALUES(integration_id), target_id = VALUES(target_id), \
              target_type = VALUES(target_type), updated_at = UTC_TIMESTAMP(), \
              integration_version_id = VALUES(integration_version_id), \
              integration_version_number = VALUES(integration_version_number), \
              permissions_cache = VALUES(permissions_cache), \
              repository_selection_cache = VALUES(repository_selection_cache), \
              user_suspended_by_id = VALUES(user_suspended_by_id), user_suspended_at = VALUES(user_suspended_at), \
              integrator_suspended = VALUES(integrator_suspended), \
              integrator_suspended_at = VALUES(integrator_suspended_at)",
        )
        .bind(i.id.0 as i64)
        .bind(i.integration_id.0)
        .bind(i.target.id)
        .bind(target_type)
        .bind(version_id)
        .bind(i.version_number)
        .bind(permissions_cache(&i.permissions))
        .bind(i.repository_selection.as_str())
        .bind(user_by)
        .bind(user_at)
        .bind(i.integrator_suspended_at.is_some())
        .bind(i.integrator_suspended_at)
        .execute(&mut *tx)
        .await
        .map_err(|e| map_error(&e, "integration_installations"))?;
        tx.commit()
            .await
            .map_err(|e| map_error(&e, "transaction"))?;

        // 2. permissions
        let mut tx = self
            .pools
            .permissions
            .begin()
            .await
            .map_err(|e| map_error(&e, "transaction"))?;
        replace_permissions(&mut tx, actor_type::INSTALLATION, i.id.0, &perm_rows).await?;
        tx.commit()
            .await
            .map_err(|e| map_error(&e, "transaction"))?;

        // 3. events
        let mut tx = self
            .pools
            .apps
            .begin()
            .await
            .map_err(|e| map_error(&e, "transaction"))?;
        sqlx::query(
            "DELETE FROM hook_event_subscriptions WHERE subscriber_type = ? AND subscriber_id = ?",
        )
        .bind(subscriber_type::INSTALLATION)
        .bind(i.id.0)
        .execute(&mut *tx)
        .await
        .map_err(|e| map_error(&e, "hook_event_subscriptions"))?;
        let names: BTreeSet<&String> = i.events.iter().collect();
        for name in names {
            sqlx::query(
                "INSERT INTO hook_event_subscriptions (subscriber_id, subscriber_type, name, created_at) \
                 VALUES (?, ?, ?, UTC_TIMESTAMP())",
            )
            .bind(i.id.0)
            .bind(subscriber_type::INSTALLATION)
            .bind(name)
            .execute(&mut *tx)
            .await
            .map_err(|e| map_error(&e, "hook_event_subscriptions"))?;
        }
        tx.commit().await.map_err(|e| map_error(&e, "transaction"))
    }
}

enum QueryArg<'a> {
    Id(u64),
    Str(&'a str),
}

/// `SELECT subject_type, subject_id, action FROM permissions` for one actor.
pub(crate) async fn permission_rows(
    pool: &MySqlPool,
    actor: &str,
    actor_id: u64,
) -> Result<Vec<PermissionRow>, StorageError> {
    let rows = sqlx::query(
        "SELECT subject_type, subject_id, action FROM permissions WHERE actor_type = ? AND actor_id = ? ORDER BY id",
    )
    .bind(actor)
    .bind(actor_id)
    .fetch_all(pool)
    .await
    .map_err(|e| map_error(&e, "permissions"))?;
    rows.iter()
        .map(|r| {
            Ok((
                r.try_get::<String, _>("subject_type")?,
                r.try_get::<u64, _>("subject_id")?,
                i64::from(r.try_get::<u32, _>("action")?),
            ))
        })
        .collect::<Result<_, sqlx::Error>>()
        .map_err(|e| map_error(&e, "permissions"))
}

/// Locks, deletes and rewrites one actor's `permissions` rows inside `tx`.
pub(crate) async fn replace_permissions(
    tx: &mut Transaction<'_, MySql>,
    actor: &str,
    actor_id: u64,
    rows: &[(String, u64, i64)],
) -> Result<(), StorageError> {
    sqlx::query("SELECT id FROM permissions WHERE actor_type = ? AND actor_id = ? FOR UPDATE")
        .bind(actor)
        .bind(actor_id)
        .fetch_all(&mut **tx)
        .await
        .map_err(|e| map_error(&e, "permissions"))?;
    sqlx::query("DELETE FROM permissions WHERE actor_type = ? AND actor_id = ?")
        .bind(actor)
        .bind(actor_id)
        .execute(&mut **tx)
        .await
        .map_err(|e| map_error(&e, "permissions"))?;
    for (subject_type, subject_id, action) in rows {
        sqlx::query(
            "INSERT INTO permissions (actor_id, actor_type, action, subject_id, subject_type, priority, parent_id, \
             created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?, 0, UTC_TIMESTAMP(), UTC_TIMESTAMP())",
        )
        .bind(actor_id)
        .bind(actor)
        .bind(*action as u32)
        .bind(*subject_id)
        .bind(subject_type)
        .bind(legacy::PRIORITY_DIRECT as u32)
        .execute(&mut **tx)
        .await
        .map_err(|e| map_error(&e, "permissions"))?;
    }
    Ok(())
}

impl AppStore for MysqlAppStore {
    async fn get_integration(
        &self,
        id: IntegrationId,
    ) -> Result<Option<Integration>, StorageError> {
        self.integration_where("id = ?", QueryArg::Id(id.0)).await
    }

    async fn find_integration_by_client_id<'a>(
        &'a self,
        client_id: &'a str,
    ) -> Result<Option<Integration>, StorageError> {
        self.integration_where("`key` = ?", QueryArg::Str(client_id))
            .await
    }

    async fn public_keys(&self, id: IntegrationId) -> Result<Vec<String>, StorageError> {
        sqlx::query_scalar(
            "SELECT public_pem FROM integration_keys WHERE integration_id = ? ORDER BY id",
        )
        .bind(id.0 as i64)
        .fetch_all(&self.pools.authnd)
        .await
        .map_err(|e| map_error(&e, "integration_keys"))
    }

    async fn get_version(
        &self,
        id: IntegrationId,
        number: u32,
    ) -> Result<Option<IntegrationVersion>, StorageError> {
        let vid: Option<u64> = sqlx::query_scalar(
            "SELECT id FROM integration_versions WHERE integration_id = ? AND number = ? ORDER BY id LIMIT 1",
        )
        .bind(id.0)
        .bind(number)
        .fetch_optional(&self.pools.apps)
        .await
        .map_err(|e| map_error(&e, "integration_versions"))?;
        let Some(vid) = vid else { return Ok(None) };
        let perms: Vec<(String, i32)> = sqlx::query_as(
            "SELECT resource, action FROM default_integration_permissions WHERE integration_version_id = ?",
        )
        .bind(vid)
        .fetch_all(&self.pools.apps)
        .await
        .map_err(|e| map_error(&e, "default_integration_permissions"))?;
        let perms: Vec<(String, i64)> = perms.into_iter().map(|(r, a)| (r, i64::from(a))).collect();
        let events = self.events(subscriber_type::VERSION, vid).await?;
        version_from_rows(id.0, number, &perms, events).map(Some)
    }

    async fn get_installation(
        &self,
        id: InstallationId,
    ) -> Result<Option<Installation>, StorageError> {
        self.load_installation(id.0).await
    }

    async fn save_installation<'a>(
        &'a self,
        installation: &'a Installation,
    ) -> Result<(), StorageError> {
        self.store_installation(installation).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gitvault_apps::{Account, AppState, Visibility};

    fn rid(n: u64) -> RepoId {
        RepoId::new(n).unwrap()
    }

    fn irow() -> IntegrationRow {
        IntegrationRow {
            id: 1,
            owner_id: 42,
            owner_type: "User".into(),
            name: "App".into(),
            slug: "app".into(),
            key: Some("Iv1.abc".into()),
            visibility: 0,
            state: 0,
            suspended_reason: None,
        }
    }

    #[test]
    fn integration_maps() {
        let i = integration_from_row(irow(), Some("Organization"), 3, Some(42)).unwrap();
        assert_eq!(i.owner, Account::org(42));
        assert_eq!(i.visibility, Visibility::Public);
        assert_eq!(i.state, AppState::Active);
        assert!(i.gitvault_owned);
        assert_eq!(i.latest_version, 3);
        let i = integration_from_row(irow(), Some("User"), 1, None).unwrap();
        assert!(!i.gitvault_owned);
        let mut r = irow();
        r.key = None;
        assert!(integration_from_row(r, Some("User"), 1, None).is_err());
        let mut r = irow();
        r.state = 7;
        assert!(integration_from_row(r, Some("User"), 1, None).is_err());
    }

    #[test]
    fn version_maps() {
        let v = version_from_rows(1, 2, &[("contents".into(), 1)], vec!["push".into()]).unwrap();
        assert_eq!(v.permissions["contents"], Level::Write);
        assert!(version_from_rows(1, 2, &[("contents".into(), 5)], vec![]).is_err());
    }

    fn inst_row() -> InstallationRow {
        InstallationRow {
            id: 5,
            integration_id: 1,
            target_id: 7,
            target_type: "User".into(),
            integration_version_number: 2,
            repository_selection_cache: None,
            user_suspended_by_id: None,
            user_suspended_at: None,
            integrator_suspended: false,
            integrator_suspended_at: None,
        }
    }

    #[test]
    fn installation_round_trips_through_permission_rows() {
        let mut perms = BTreeMap::new();
        perms.insert("contents".to_owned(), Level::Read);
        perms.insert("members".to_owned(), Level::Write);
        let inst = Installation {
            id: InstallationId(5),
            integration_id: IntegrationId(1),
            target: Account::org(7),
            repository_selection: RepositorySelection::Selected([rid(3), rid(4)].into()),
            version_number: 2,
            permissions: perms,
            events: vec!["push".into()],
            integrator_suspended_at: None,
            user_suspended: Some((9, 100)),
        };
        let rows = installation_permission_rows(&inst).unwrap();
        let mut row = inst_row();
        row.user_suspended_by_id = Some(9);
        row.user_suspended_at = Some(100);
        let back =
            installation_from_rows(row, Some("Organization"), &rows, vec!["push".into()]).unwrap();
        assert_eq!(back, inst);
    }

    #[test]
    fn installation_selection_falls_back_to_cache() {
        let mut row = inst_row();
        row.repository_selection_cache = Some("all".into());
        let i = installation_from_rows(row, Some("User"), &[], vec![]).unwrap();
        assert_eq!(i.repository_selection, RepositorySelection::All);
        let i = installation_from_rows(inst_row(), Some("User"), &[], vec![]).unwrap();
        assert_eq!(
            i.repository_selection,
            RepositorySelection::Selected(BTreeSet::new())
        );
        let mut row = inst_row();
        row.repository_selection_cache = Some("weird".into());
        assert!(installation_from_rows(row, Some("User"), &[], vec![]).is_err());
    }

    #[test]
    fn installation_suspension_consistency() {
        let mut row = inst_row();
        row.integrator_suspended = true;
        assert!(installation_from_rows(row.clone(), Some("User"), &[], vec![]).is_err());
        row.integrator_suspended_at = Some(50);
        assert_eq!(
            installation_from_rows(row, Some("User"), &[], vec![])
                .unwrap()
                .integrator_suspended_at,
            Some(50)
        );
        let mut row = inst_row();
        row.user_suspended_by_id = Some(1);
        assert!(installation_from_rows(row, Some("User"), &[], vec![]).is_err());
    }

    #[test]
    fn cache_json() {
        let mut p = BTreeMap::new();
        p.insert("contents".to_owned(), Level::Write);
        assert_eq!(permissions_cache(&p), r#"{"contents":"write"}"#);
    }
}
