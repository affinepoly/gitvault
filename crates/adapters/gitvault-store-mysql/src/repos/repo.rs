//! `gitvault_repos::RepoStore`, `gitvault_core::ports::RepoDirectory` and
//! `gitvault_core::auth::RepoFactsSource` over the legacy `repositories` rows.
//!
//! # Storage mapping
//!
//! | `Repository` field | Legacy storage |
//! |---|---|
//! | `id` | `repositories.id` (AUTO_INCREMENT; see "Id allocation") |
//! | `owner_id`, `owner_login` | `owner_id`, `owner_login` |
//! | `owner_kind` | organization iff `organization_id = owner_id` (packages/repositories/app/models/repository.rb:553-559); written as `organization_id = owner_id` / `NULL` |
//! | `name` | `name` (`utf8mb3_general_ci`: comparisons are case-insensitive) |
//! | `description` | `description` (mediumblob; invalid UTF-8 is replaced) |
//! | `homepage` | `homepage` |
//! | `visibility` | `public = 1` is public; otherwise internal iff an `internal_repositories` row exists, else private (`async_visibility`, packages/repositories/app/models/repository/visibility_dependency.rb:58-64) |
//! | `archived` | `maintained = 0` (packages/repositories/app/models/repository/archived_dependency.rb:10-11, :25); `archived_at` is stamped when it becomes archived and cleared when not |
//! | `locked` | `locked` |
//! | `default_branch` | not in MySQL: legacy reads git `HEAD` (`default_branch`, packages/refs/app/models/repository/refs_dependency.rb:173-195). Read through [`DefaultBranchSource`], falling back to the owner's `default_new_repo_branch` like legacy does when git is unavailable. Not written. |
//! | `parent_id` | `parent_id` |
//! | `network_id` | `source_id` ("the network_id column is named source_id", repository.rb:1699-1710) |
//! | `active` | `active = 1`; a deleted row has `active = NULL` (repository.rb:424, :1055), so the unique key `(owner_id, name, active)` ignores it; `deleted_at` is stamped on delete |
//! | `is_template` | `template` |
//! | `has_issues`, `has_wiki` | `has_issues`, `has_wiki` (`NULL` reads as false) |
//! | `has_projects` | `!config.enabled?("projects.disable")` (lib/configurable/disable_repository_projects.rb:8-14) with the repository cascade; `update` sets or deletes the repository's entry when the effective value changes |
//! | `created_at`, `updated_at`, `pushed_at` | `datetime` columns, UTC, converted with `TIMESTAMPDIFF` (no session time zone involved); `NULL` `created_at`/`updated_at` read as 0 |
//!
//! # Id and network allocation
//!
//! The port allocates ids before `insert`. `repositories` and
//! `repository_networks` use AUTO_INCREMENT (no Vitess sequence exists for
//! them in db/vt-structure.sql), so allocation inserts a **reservation row**:
//! a `repositories` row with `owner_id = 0, name = NULL, active = NULL`, and a
//! `repository_networks` row with `root_id = 0`. `insert` turns the
//! reservation into the real row and claims the network (`root_id`,
//! `owner_id`, `repository_count`). Reads ignore rows with `name IS NULL`.
//! A reservation whose `insert` never happens stays behind as an inert row.
//!
//! # Atomicity
//!
//! `insert` and `update` are one `repositories`-keyspace transaction each:
//! the target row is locked `FOR UPDATE`, then the active row with the same
//! owner and name (`SELECT ... FOR UPDATE` on the
//! `(owner_id, name, active)` unique key, which takes a next-key lock even
//! when nothing matches, so a concurrent insert of the same name waits),
//! then the row, its `internal_repositories` row and the network counter are
//! written. The unique key backs this up: a duplicate entry is `NameTaken`.
//! The owner's business (for internal visibility) is read from `usersd`
//! before the transaction.

use std::future::Future;

use gitvault_core::auth::{RepoFacts as CoreRepoFacts, RepoFactsSource};
use gitvault_core::ports::{RepoDirectory, RepoInfo};
use gitvault_core::{RepoId, StorageError};
use gitvault_repos::{AccountKind, NetworkId, RepoStore, Repository, StoreError, Visibility};
use sqlx::mysql::MySqlRow;
use sqlx::{MySql, Row, Transaction};

use crate::repos::account::business_of;
use crate::repos::legacy::{self, config_key};
use crate::repos::{bad_data, block_on, config, map_error, Pools};

/// Where the default branch comes from (git `HEAD`). `None` means unknown.
pub trait DefaultBranchSource: Send + Sync {
    fn default_branch(&self, repo: RepoId) -> impl Future<Output = Option<String>> + Send + '_;
}

/// No git access: every repository uses its owner's `default_new_repo_branch`.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoDefaultBranch;

impl DefaultBranchSource for NoDefaultBranch {
    async fn default_branch(&self, _repo: RepoId) -> Option<String> {
        None
    }
}

// ---------------------------------------------------------------------------
// Rows and pure mappings
// ---------------------------------------------------------------------------

/// The `repositories` columns the model needs. Flags are the raw integers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepoRow {
    pub id: u64,
    pub name: String,
    pub owner_id: u64,
    pub owner_login: Option<String>,
    pub organization_id: Option<u64>,
    pub parent_id: Option<u64>,
    pub source_id: Option<u64>,
    pub public: Option<i64>,
    pub description: Option<Vec<u8>>,
    pub homepage: Option<String>,
    pub locked: Option<i64>,
    pub maintained: i64,
    pub active: Option<i64>,
    pub template: i64,
    pub has_issues: Option<i64>,
    pub has_wiki: Option<i64>,
    pub created_at: Option<i64>,
    pub updated_at: Option<i64>,
    pub pushed_at: Option<i64>,
    /// An `internal_repositories` row exists.
    pub internal: bool,
}

pub(crate) const REPO_COLUMNS: &str = "r.id, r.name, r.owner_id, r.owner_login, r.organization_id, r.parent_id, r.source_id, \
     CAST(r.public AS SIGNED) AS public, r.description, r.homepage, CAST(r.locked AS SIGNED) AS locked, \
     CAST(r.maintained AS SIGNED) AS maintained, CAST(r.active AS SIGNED) AS active, CAST(r.template AS SIGNED) AS template, \
     CAST(r.has_issues AS SIGNED) AS has_issues, CAST(r.has_wiki AS SIGNED) AS has_wiki, \
     TIMESTAMPDIFF(SECOND, '1970-01-01 00:00:00', r.created_at) AS created_s, \
     TIMESTAMPDIFF(SECOND, '1970-01-01 00:00:00', r.updated_at) AS updated_s, \
     TIMESTAMPDIFF(SECOND, '1970-01-01 00:00:00', r.pushed_at) AS pushed_s, \
     CAST(EXISTS (SELECT 1 FROM internal_repositories ir WHERE ir.repository_id = r.id) AS SIGNED) AS internal";

pub(crate) fn read_row(r: &MySqlRow) -> Result<RepoRow, StorageError> {
    (|| {
        Ok::<_, sqlx::Error>(RepoRow {
            id: r.try_get("id")?,
            name: r.try_get::<Option<String>, _>("name")?.unwrap_or_default(),
            owner_id: r.try_get("owner_id")?,
            owner_login: r.try_get("owner_login")?,
            organization_id: r.try_get("organization_id")?,
            parent_id: r.try_get("parent_id")?,
            source_id: r.try_get("source_id")?,
            public: r.try_get("public")?,
            description: r.try_get("description")?,
            homepage: r.try_get("homepage")?,
            locked: r.try_get("locked")?,
            maintained: r.try_get("maintained")?,
            active: r.try_get("active")?,
            template: r.try_get("template")?,
            has_issues: r.try_get("has_issues")?,
            has_wiki: r.try_get("has_wiki")?,
            created_at: r.try_get("created_s")?,
            updated_at: r.try_get("updated_s")?,
            pushed_at: r.try_get("pushed_s")?,
            internal: r.try_get::<i64, _>("internal")? != 0,
        })
    })()
    .map_err(|e| map_error(&e, "repositories"))
}

fn flag(v: Option<i64>) -> bool {
    v.is_some_and(|v| v != 0)
}

/// Legacy visibility from `public` and the `internal_repositories` row.
pub fn visibility_of(public: Option<i64>, internal: bool) -> Visibility {
    if flag(public) {
        Visibility::Public
    } else if internal {
        Visibility::Internal
    } else {
        Visibility::Private
    }
}

/// `repositories` row -> `Repository`. `has_projects` and `default_branch`
/// come from configuration and git.
pub fn repo_from_row(row: RepoRow, default_branch: String, has_projects: bool) -> Result<Repository, StorageError> {
    let id = RepoId::new(row.id).ok_or_else(|| bad_data("repositories.id is 0"))?;
    let owner_login = row.owner_login.ok_or_else(|| bad_data(format!("repository {} has no owner_login", row.id)))?;
    let network = row.source_id.ok_or_else(|| bad_data(format!("repository {} has no source_id (network)", row.id)))?;
    let parent_id = match row.parent_id {
        None => None,
        Some(p) => Some(RepoId::new(p).ok_or_else(|| bad_data(format!("repository {} has parent_id 0", row.id)))?),
    };
    Ok(Repository {
        id,
        owner_id: row.owner_id,
        owner_login,
        owner_kind: if row.organization_id == Some(row.owner_id) { AccountKind::Organization } else { AccountKind::User },
        name: row.name,
        description: row.description.map(|d| String::from_utf8_lossy(&d).into_owned()),
        homepage: row.homepage,
        visibility: visibility_of(row.public, row.internal),
        archived: row.maintained == 0,
        locked: flag(row.locked),
        default_branch,
        parent_id,
        network_id: NetworkId(network),
        active: row.active == Some(1),
        is_template: row.template != 0,
        has_issues: flag(row.has_issues),
        has_projects,
        has_wiki: flag(row.has_wiki),
        created_at: row.created_at.unwrap_or(0),
        updated_at: row.updated_at.unwrap_or(0),
        pushed_at: row.pushed_at,
    })
}

/// Unix seconds -> MySQL `DATETIME` literal (UTC).
pub fn datetime(secs: i64) -> String {
    gitvault_repos::time::xmlschema(secs).replacen('T', " ", 1).trim_end_matches('Z').to_owned()
}

/// Legacy rejects names with 4-byte UTF-8 characters before querying
/// (packages/repositories/app/models/repository_redirect.rb:52); the
/// `utf8mb3` columns cannot hold them, so no row can match.
fn fits_utf8mb3(s: &str) -> bool {
    s.chars().all(|c| c.len_utf8() <= 3)
}

/// Maps a storage error to the port's error. A duplicate entry on
/// `repositories` is the `(owner_id, name, active)` unique key.
pub fn store_error(e: StorageError) -> StoreError {
    match e {
        StorageError::Conflict { table: "repositories" } => StoreError::NameTaken,
        other => StoreError::Unavailable(format!("{other:?}")),
    }
}

fn sql_err(table: &'static str) -> impl Fn(sqlx::Error) -> StoreError {
    move |e| store_error(map_error(&e, table))
}

// ---------------------------------------------------------------------------
// Store
// ---------------------------------------------------------------------------

#[derive(Clone)]
pub struct MysqlRepoStore<B = NoDefaultBranch> {
    pools: Pools,
    heads: B,
}

impl MysqlRepoStore<NoDefaultBranch> {
    pub fn new(pools: Pools) -> Self {
        Self { pools, heads: NoDefaultBranch }
    }
}

impl<B: DefaultBranchSource> MysqlRepoStore<B> {
    pub fn with_default_branches(pools: Pools, heads: B) -> Self {
        Self { pools, heads }
    }

    async fn hydrate(&self, row: RepoRow) -> Result<Repository, StorageError> {
        let owner_is_org = row.organization_id == Some(row.owner_id);
        let business = if owner_is_org { business_of(&self.pools.users, row.owner_id).await? } else { None };
        let cfg = config::load(
            &self.pools.configurations,
            &[config_key::PROJECTS_DISABLE, config_key::DEFAULT_NEW_REPO_BRANCH],
            config::Targets { business, user: Some(row.owner_id), repository: Some(row.id) },
        )
        .await?;
        let has_projects = cfg.get(config_key::PROJECTS_DISABLE).map(String::as_str) != Some(legacy::CONFIG_TRUE);
        let id = RepoId::new(row.id).ok_or_else(|| bad_data("repositories.id is 0"))?;
        let default_branch = match self.heads.default_branch(id).await {
            Some(b) => b,
            None => cfg
                .get(config_key::DEFAULT_NEW_REPO_BRANCH)
                .filter(|v| !v.is_empty())
                .cloned()
                .unwrap_or_else(|| legacy::FALLBACK_DEFAULT_BRANCH.to_owned()),
        };
        repo_from_row(row, default_branch, has_projects)
    }

    async fn fetch_rows(&self, where_clause: &str, binds: Vec<Bind<'_>>) -> Result<Vec<RepoRow>, StorageError> {
        let sql = format!("SELECT {REPO_COLUMNS} FROM repositories r WHERE r.name IS NOT NULL AND {where_clause}");
        // Built from constants; values are bound.
        let mut q = sqlx::query(sqlx::AssertSqlSafe(sql));
        for b in binds {
            q = match b {
                Bind::U(v) => q.bind(v),
                Bind::S(v) => q.bind(v.to_owned()),
            };
        }
        let rows = q.fetch_all(&self.pools.repositories).await.map_err(|e| map_error(&e, "repositories"))?;
        rows.iter().map(read_row).collect()
    }

    /// Active or deleted row by id.
    pub async fn get_async(&self, id: RepoId) -> Result<Option<Repository>, StorageError> {
        match self.fetch_rows("r.id = ?", vec![Bind::U(id.get())]).await?.into_iter().next() {
            Some(row) => Ok(Some(self.hydrate(row).await?)),
            None => Ok(None),
        }
    }

    async fn find_by_name_async(&self, owner_id: u64, name: &str) -> Result<Option<Repository>, StorageError> {
        if !fits_utf8mb3(name) {
            return Ok(None);
        }
        let rows = self
            .fetch_rows("r.owner_id = ? AND r.name = ? AND r.active = 1 ORDER BY r.id LIMIT 1", vec![Bind::U(owner_id), Bind::S(name)])
            .await?;
        match rows.into_iter().next() {
            Some(row) => Ok(Some(self.hydrate(row).await?)),
            None => Ok(None),
        }
    }

    async fn list_by_owner_async(&self, owner_id: u64) -> Result<Vec<Repository>, StorageError> {
        let rows = self.fetch_rows("r.owner_id = ? AND r.active = 1 ORDER BY r.id", vec![Bind::U(owner_id)]).await?;
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            out.push(self.hydrate(row).await?);
        }
        Ok(out)
    }

    async fn allocate_id_async(&self) -> Result<RepoId, StoreError> {
        let res = sqlx::query(
            "INSERT INTO repositories (owner_id, name, active, created_at, updated_at) \
             VALUES (0, NULL, NULL, UTC_TIMESTAMP(), UTC_TIMESTAMP())",
        )
        .execute(&self.pools.repositories)
        .await
        .map_err(sql_err("repositories"))?;
        RepoId::new(res.last_insert_id()).ok_or_else(|| StoreError::Unavailable("AUTO_INCREMENT returned 0".into()))
    }

    async fn allocate_network_async(&self) -> Result<NetworkId, StoreError> {
        let res = sqlx::query(
            "INSERT INTO repository_networks \
             (root_id, owner_id, repository_count, maintenance_status, last_maintenance_at, pushed_count, \
              pushed_count_since_maintenance, created_at, updated_at) \
             VALUES (0, NULL, 0, ?, UTC_TIMESTAMP(), 0, 0, UTC_TIMESTAMP(), UTC_TIMESTAMP())",
        )
        .bind(legacy::NETWORK_INITIAL_MAINTENANCE_STATUS)
        .execute(&self.pools.repositories)
        .await
        .map_err(sql_err("repository_networks"))?;
        Ok(NetworkId(res.last_insert_id()))
    }

    /// The business an internal repository is attached to.
    async fn internal_business(&self, repo: &Repository) -> Result<Option<u64>, StoreError> {
        if repo.visibility != Visibility::Internal {
            return Ok(None);
        }
        let business = if repo.owner_kind == AccountKind::Organization {
            business_of(&self.pools.users, repo.owner_id).await.map_err(store_error)?
        } else {
            None
        };
        business
            .map(Some)
            .ok_or_else(|| StoreError::Unavailable(format!("internal repository {} needs an owner business", repo.id.get())))
    }

    async fn insert_async(&self, repo: Repository) -> Result<(), StoreError> {
        let business = self.internal_business(&repo).await?;
        let mut tx = self.pools.repositories.begin().await.map_err(sql_err("transaction"))?;
        let existing = sqlx::query(
            "SELECT CAST(name IS NULL AND owner_id = 0 AND active IS NULL AS SIGNED) AS reserved FROM repositories WHERE id = ? FOR UPDATE",
        )
        .bind(repo.id.get())
        .fetch_optional(&mut *tx)
        .await
        .map_err(sql_err("repositories"))?;
        let reserved = match existing {
            None => false,
            Some(r) if r.try_get::<i64, _>("reserved").map_err(sql_err("repositories"))? != 0 => true,
            Some(_) => return Err(StoreError::Unavailable(format!("repository id {} already exists", repo.id.get()))),
        };
        name_check(&mut tx, &repo).await?;
        if !reserved {
            sqlx::query("INSERT INTO repositories (id, owner_id, created_at) VALUES (?, ?, ?)")
                .bind(repo.id.get())
                .bind(repo.owner_id)
                .bind(datetime(repo.created_at))
                .execute(&mut *tx)
                .await
                .map_err(sql_err("repositories"))?;
        }
        write_row(&mut tx, &repo, true).await?;
        sync_internal(&mut tx, &repo, business).await?;
        // Claim the network (root on first use) and count the repository.
        // MySQL evaluates single-table SET clauses left to right, so owner_id
        // is set before root_id changes.
        let res = sqlx::query(
            "UPDATE repository_networks SET \
               owner_id = IF(root_id = 0, ?, owner_id), \
               root_id = IF(root_id = 0, ?, root_id), \
               repository_count = COALESCE(repository_count, 0) + 1, \
               updated_at = UTC_TIMESTAMP() \
             WHERE id = ?",
        )
        .bind(repo.owner_id)
        .bind(repo.id.get())
        .bind(repo.network_id.0)
        .execute(&mut *tx)
        .await
        .map_err(sql_err("repository_networks"))?;
        if res.rows_affected() == 0 {
            return Err(StoreError::Unavailable(format!("network {} does not exist", repo.network_id.0)));
        }
        // The issue/pull request number sequence, created with the
        // repository (legacy `after_create :create_sequence`,
        // packages/repositories/app/models/repository/sequence.rb:12-15).
        // IGNORE keeps an existing row (and its number) on a re-insert.
        sqlx::query(
            "INSERT IGNORE INTO repository_sequences (repository_id, number, created_at, updated_at) \
             VALUES (?, 0, UTC_TIMESTAMP(), UTC_TIMESTAMP())",
        )
        .bind(repo.id.get())
        .execute(&mut *tx)
        .await
        .map_err(sql_err("repository_sequences"))?;
        tx.commit().await.map_err(sql_err("commit"))
    }

    async fn update_async(&self, repo: Repository) -> Result<(), StoreError> {
        let business = self.internal_business(&repo).await?;
        let mut tx = self.pools.repositories.begin().await.map_err(sql_err("transaction"))?;
        let found: Option<u64> = sqlx::query_scalar("SELECT id FROM repositories WHERE id = ? AND name IS NOT NULL FOR UPDATE")
            .bind(repo.id.get())
            .fetch_optional(&mut *tx)
            .await
            .map_err(sql_err("repositories"))?;
        if found.is_none() {
            return Err(StoreError::NotFound);
        }
        name_check(&mut tx, &repo).await?;
        write_row(&mut tx, &repo, false).await?;
        sync_internal(&mut tx, &repo, business).await?;
        tx.commit().await.map_err(sql_err("commit"))?;
        self.write_projects_setting(&repo).await
    }

    /// Writes `has_projects` as legacy's `disable_repository_projects` /
    /// `enable_repository_projects` (lib/configurable/disable_repository_projects.rb)
    /// do without `force`: only when the effective value changes, disabling
    /// sets the repository's `projects.disable` entry to `true` and enabling
    /// deletes it.
    ///
    /// # Parameters:
    /// - `repo`: the repository as just saved.
    ///
    /// # Note
    /// The port carries no actor, so `updater_id` is the repository owner.
    ///
    /// # Errors
    /// When `configuration_entries` cannot be read or written.
    async fn write_projects_setting(&self, repo: &Repository) -> Result<(), StoreError> {
        let business = if repo.owner_kind == AccountKind::Organization {
            business_of(&self.pools.users, repo.owner_id).await.map_err(store_error)?
        } else {
            None
        };
        let cfg = config::load(
            &self.pools.configurations,
            &[config_key::PROJECTS_DISABLE],
            config::Targets { business, user: Some(repo.owner_id), repository: Some(repo.id.get()) },
        )
        .await
        .map_err(store_error)?;
        let current = cfg.get(config_key::PROJECTS_DISABLE).map(String::as_str) != Some(legacy::CONFIG_TRUE);
        if current == repo.has_projects {
            return Ok(());
        }
        let q = if repo.has_projects {
            sqlx::query(
                "DELETE FROM configuration_entries WHERE target_type = 'Repository' AND target_id = ? AND name = ?",
            )
            .bind(repo.id.get())
            .bind(config_key::PROJECTS_DISABLE)
        } else {
            sqlx::query(
                "INSERT INTO configuration_entries (target_id, target_type, updater_id, name, value, final, created_at, updated_at) \
                 VALUES (?, 'Repository', ?, ?, ?, 0, UTC_TIMESTAMP(), UTC_TIMESTAMP()) \
                 ON DUPLICATE KEY UPDATE value = VALUES(value), updater_id = VALUES(updater_id), updated_at = UTC_TIMESTAMP()",
            )
            .bind(repo.id.get())
            .bind(repo.owner_id)
            .bind(config_key::PROJECTS_DISABLE)
            .bind(legacy::CONFIG_TRUE)
        };
        q.execute(&self.pools.configurations).await.map_err(sql_err("configuration_entries"))?;
        Ok(())
    }

    async fn add_redirect_async(&self, from_nwo: &str, repo: RepoId) -> Result<(), StoreError> {
        sqlx::query("INSERT INTO repository_redirects (repository_id, repository_name, created_at) VALUES (?, ?, UTC_TIMESTAMP())")
            .bind(repo.get())
            .bind(from_nwo.to_owned())
            .execute(&self.pools.repositories)
            .await
            .map_err(sql_err("repository_redirects"))?;
        Ok(())
    }

    async fn delete_redirects_async(&self, nwo: &str) -> Result<(), StoreError> {
        if !fits_utf8mb3(nwo) {
            return Ok(());
        }
        sqlx::query("DELETE FROM repository_redirects WHERE repository_name = ?")
            .bind(nwo.to_owned())
            .execute(&self.pools.repositories)
            .await
            .map_err(sql_err("repository_redirects"))?;
        Ok(())
    }

    /// `RepositoryRedirect.find_redirected_repository`
    /// (packages/repositories/app/models/repository_redirect.rb:49-64): joined
    /// to an existing repository, newest first (`created_at DESC, id DESC`).
    async fn resolve_redirect_async(&self, nwo: &str) -> Result<Option<RepoId>, StoreError> {
        if nwo.is_empty() || !fits_utf8mb3(nwo) {
            return Ok(None);
        }
        let id: Option<u64> = sqlx::query_scalar(
            "SELECT rr.repository_id FROM repository_redirects rr \
             JOIN repositories r ON r.id = rr.repository_id AND r.name IS NOT NULL \
             WHERE rr.repository_name = ? ORDER BY rr.created_at DESC, rr.id DESC LIMIT 1",
        )
        .bind(nwo.to_owned())
        .fetch_optional(&self.pools.repositories)
        .await
        .map_err(sql_err("repository_redirects"))?;
        Ok(id.and_then(RepoId::new))
    }

    /// `RetiredNamespace.for` (packages/community_and_safety/app/models/retired_namespace.rb:42,
    /// downcased lookup). `claimable_by?` (:274) needs the actor and is not applied.
    async fn is_retired_async(&self, owner_login: &str, name: &str) -> Result<bool, StoreError> {
        if !fits_utf8mb3(owner_login) || !fits_utf8mb3(name) {
            return Ok(false);
        }
        let hit: Option<i32> = sqlx::query_scalar("SELECT 1 FROM retired_namespaces WHERE owner_login = ? AND name = ? LIMIT 1")
            .bind(owner_login.to_lowercase())
            .bind(name.to_lowercase())
            .fetch_optional(&self.pools.ballast)
            .await
            .map_err(sql_err("retired_namespaces"))?;
        Ok(hit.is_some())
    }

    /// Ids of every active repository, ascending (startup jobs such as
    /// rebuilding the in-memory search index).
    ///
    /// # Returns
    /// Ok() and the ids on success, Err() otherwise.
    ///
    /// # Errors
    /// When `repositories` cannot be read.
    pub async fn active_ids(&self) -> Result<Vec<RepoId>, StorageError> {
        let ids: Vec<u64> =
            sqlx::query_scalar("SELECT id FROM repositories WHERE active = 1 AND name IS NOT NULL ORDER BY id")
                .fetch_all(&self.pools.repositories)
                .await
                .map_err(|e| crate::map_error(&e, "repositories"))?;
        Ok(ids.into_iter().filter_map(RepoId::new).collect())
    }

    async fn active_row(&self, repo: RepoId) -> Result<Option<RepoRow>, StorageError> {
        Ok(self.fetch_rows("r.id = ? AND r.active = 1", vec![Bind::U(repo.get())]).await?.into_iter().next())
    }
}

enum Bind<'a> {
    U(u64),
    S(&'a str),
}

/// Locks the active row with the same owner and name; `NameTaken` if it is another repository.
async fn name_check(tx: &mut Transaction<'static, MySql>, repo: &Repository) -> Result<(), StoreError> {
    if !repo.active {
        return Ok(());
    }
    let other: Option<u64> = sqlx::query_scalar(
        "SELECT id FROM repositories WHERE owner_id = ? AND name = ? AND active = 1 AND id <> ? LIMIT 1 FOR UPDATE",
    )
    .bind(repo.owner_id)
    .bind(repo.name.clone())
    .bind(repo.id.get())
    .fetch_optional(&mut **tx)
    .await
    .map_err(sql_err("repositories"))?;
    if other.is_some() {
        return Err(StoreError::NameTaken);
    }
    Ok(())
}

async fn write_row(tx: &mut Transaction<'static, MySql>, repo: &Repository, created: bool) -> Result<(), StoreError> {
    let created_clause = if created { "created_at = ?, " } else { "" };
    let sql = format!(
        "UPDATE repositories SET {created_clause}\
           name = ?, owner_id = ?, owner_login = ?, organization_id = ?, description = ?, homepage = ?, \
           public = ?, maintained = ?, archived_at = IF(?, COALESCE(archived_at, UTC_TIMESTAMP(6)), NULL), \
           locked = ?, parent_id = ?, source_id = ?, active = ?, \
           deleted_at = IF(?, NULL, COALESCE(deleted_at, UTC_TIMESTAMP(6))), \
           template = ?, has_issues = ?, has_wiki = ?, updated_at = ?, pushed_at = ? \
         WHERE id = ?"
    );
    // Built from constants; values are bound.
    let mut q = sqlx::query(sqlx::AssertSqlSafe(sql));
    if created {
        q = q.bind(datetime(repo.created_at));
    }
    q.bind(repo.name.clone())
        .bind(repo.owner_id)
        .bind(repo.owner_login.clone())
        .bind((repo.owner_kind == AccountKind::Organization).then_some(repo.owner_id))
        .bind(repo.description.clone().map(String::into_bytes))
        .bind(repo.homepage.clone())
        .bind(repo.visibility.is_public())
        .bind(!repo.archived)
        .bind(repo.archived)
        .bind(repo.locked)
        .bind(repo.parent_id.map(RepoId::get))
        .bind(repo.network_id.0)
        // Deleted rows hold NULL, not 0 (repository.rb:1055).
        .bind(repo.active.then_some(true))
        .bind(repo.active)
        .bind(repo.is_template)
        .bind(repo.has_issues)
        .bind(repo.has_wiki)
        .bind(datetime(repo.updated_at))
        .bind(repo.pushed_at.map(datetime))
        .bind(repo.id.get())
        .execute(&mut **tx)
        .await
        .map_err(sql_err("repositories"))?;
    Ok(())
}

/// Keeps `internal_repositories` in step with the visibility.
async fn sync_internal(tx: &mut Transaction<'static, MySql>, repo: &Repository, business: Option<u64>) -> Result<(), StoreError> {
    sqlx::query("DELETE FROM internal_repositories WHERE repository_id = ? AND business_id <> ?")
        .bind(repo.id.get())
        .bind(business.unwrap_or(0))
        .execute(&mut **tx)
        .await
        .map_err(sql_err("internal_repositories"))?;
    if let Some(b) = business {
        sqlx::query(
            "INSERT IGNORE INTO internal_repositories (repository_id, business_id, created_at, updated_at) \
             VALUES (?, ?, UTC_TIMESTAMP(), UTC_TIMESTAMP())",
        )
        .bind(repo.id.get())
        .bind(b)
        .execute(&mut **tx)
        .await
        .map_err(sql_err("internal_repositories"))?;
    }
    Ok(())
}

impl<B: DefaultBranchSource> RepoStore for MysqlRepoStore<B> {
    async fn get(&self, id: RepoId) -> Result<Option<Repository>, StoreError> {
        self.get_async(id).await.map_err(store_error)
    }

    async fn find_by_name<'a>(&'a self, owner_id: u64, name: &'a str) -> Result<Option<Repository>, StoreError> {
        self.find_by_name_async(owner_id, name).await.map_err(store_error)
    }

    async fn list_by_owner(&self, owner_id: u64) -> Result<Vec<Repository>, StoreError> {
        self.list_by_owner_async(owner_id).await.map_err(store_error)
    }

    fn allocate_id(&self) -> impl Future<Output = Result<RepoId, StoreError>> + Send + '_ {
        self.allocate_id_async()
    }

    fn allocate_network(&self) -> impl Future<Output = Result<NetworkId, StoreError>> + Send + '_ {
        self.allocate_network_async()
    }

    fn insert(&self, repo: Repository) -> impl Future<Output = Result<(), StoreError>> + Send + '_ {
        self.insert_async(repo)
    }

    fn update(&self, repo: Repository) -> impl Future<Output = Result<(), StoreError>> + Send + '_ {
        self.update_async(repo)
    }

    fn add_redirect<'a>(&'a self, from_nwo: &'a str, repo: RepoId) -> impl Future<Output = Result<(), StoreError>> + Send + 'a {
        self.add_redirect_async(from_nwo, repo)
    }

    fn delete_redirects<'a>(&'a self, nwo: &'a str) -> impl Future<Output = Result<(), StoreError>> + Send + 'a {
        self.delete_redirects_async(nwo)
    }

    fn resolve_redirect<'a>(&'a self, nwo: &'a str) -> impl Future<Output = Result<Option<RepoId>, StoreError>> + Send + 'a {
        self.resolve_redirect_async(nwo)
    }

    fn is_retired<'a>(&'a self, owner_login: &'a str, name: &'a str) -> impl Future<Output = Result<bool, StoreError>> + Send + 'a {
        self.is_retired_async(owner_login, name)
    }
}

/// Active repositories only; deleted or unknown ones (and storage errors) are `None`.
impl<B: DefaultBranchSource> RepoDirectory for MysqlRepoStore<B> {
    async fn get(&self, repo: RepoId) -> Option<RepoInfo> {
        let row = self.active_row(repo).await.ok()??;
        Some(self.hydrate(row).await.ok()?.repo_info())
    }
}

/// `RepoFacts` for credentials: active repositories only. Sync port, so it
/// needs a multi-threaded runtime; anything else is `None` (deny).
pub fn core_facts(row: &RepoRow) -> Option<CoreRepoFacts> {
    Some(CoreRepoFacts {
        id: RepoId::new(row.id)?,
        public: flag(row.public),
        owner_id: row.owner_id,
        owner_is_org: row.organization_id == Some(row.owner_id),
    })
}

impl<B: DefaultBranchSource> RepoFactsSource for MysqlRepoStore<B> {
    fn facts(&self, repo: RepoId) -> Option<CoreRepoFacts> {
        let row = block_on(self.active_row(repo))?.ok()??;
        core_facts(&row)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row() -> RepoRow {
        RepoRow {
            id: 5,
            name: "Hello".into(),
            owner_id: 9,
            owner_login: Some("acme".into()),
            organization_id: Some(9),
            parent_id: None,
            source_id: Some(3),
            public: Some(1),
            description: Some(b"d\xff".to_vec()),
            homepage: None,
            locked: None,
            maintained: 1,
            active: Some(1),
            template: 0,
            has_issues: Some(1),
            has_wiki: None,
            created_at: Some(10),
            updated_at: None,
            pushed_at: Some(20),
            internal: false,
        }
    }

    #[test]
    fn maps_a_row() {
        let r = repo_from_row(row(), "main".into(), true).unwrap();
        assert_eq!(r.id.get(), 5);
        assert_eq!(r.owner_kind, AccountKind::Organization);
        assert_eq!(r.visibility, Visibility::Public);
        assert_eq!(r.description.as_deref(), Some("d\u{fffd}"));
        assert!(!r.archived && !r.locked && r.active && r.has_issues && !r.has_wiki && r.has_projects);
        assert_eq!(r.network_id, NetworkId(3));
        assert_eq!((r.created_at, r.updated_at, r.pushed_at), (10, 0, Some(20)));
        assert_eq!(r.name_with_owner(), "acme/Hello");
    }

    #[test]
    fn owner_kind_visibility_archived_deleted() {
        let r = repo_from_row(RepoRow { organization_id: None, ..row() }, "main".into(), false).unwrap();
        assert_eq!(r.owner_kind, AccountKind::User);
        let r = repo_from_row(RepoRow { organization_id: Some(1), ..row() }, "main".into(), false).unwrap();
        assert_eq!(r.owner_kind, AccountKind::User, "organization_id must equal owner_id");
        assert_eq!(visibility_of(Some(0), true), Visibility::Internal);
        assert_eq!(visibility_of(Some(0), false), Visibility::Private);
        assert_eq!(visibility_of(None, false), Visibility::Private);
        assert_eq!(visibility_of(Some(1), true), Visibility::Public);
        let r = repo_from_row(RepoRow { maintained: 0, active: None, locked: Some(1), parent_id: Some(2), ..row() }, "m".into(), false).unwrap();
        assert!(r.archived && !r.active && r.locked);
        assert_eq!(r.parent_id.map(RepoId::get), Some(2));
    }

    #[test]
    fn bad_rows_are_errors() {
        assert!(repo_from_row(RepoRow { owner_login: None, ..row() }, "m".into(), true).is_err());
        assert!(repo_from_row(RepoRow { source_id: None, ..row() }, "m".into(), true).is_err());
        assert!(repo_from_row(RepoRow { id: 0, ..row() }, "m".into(), true).is_err());
        assert!(repo_from_row(RepoRow { parent_id: Some(0), ..row() }, "m".into(), true).is_err());
    }

    #[test]
    fn helpers() {
        assert_eq!(datetime(1_700_000_000), "2023-11-14 22:13:20");
        assert!(fits_utf8mb3("é/ü"));
        assert!(!fits_utf8mb3("a\u{1F600}"));
        assert_eq!(store_error(StorageError::Conflict { table: "repositories" }), StoreError::NameTaken);
        assert!(matches!(store_error(StorageError::Conflict { table: "x" }), StoreError::Unavailable(_)));
        let f = core_facts(&RepoRow { public: Some(0), ..row() }).unwrap();
        assert!(!f.public && f.owner_is_org && f.owner_id == 9);
    }
}
