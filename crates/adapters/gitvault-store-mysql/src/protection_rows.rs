//! Read and write whole classic branch protections (a `protected_branches`
//! row and its children), for the branch protection API. The read-only
//! `protection` module is what the push rule engine reads; this module is
//! what the API's settings endpoints edit. Both read the same rows.
//!
//! The row type is neutral ([`ProtectionRow`]): the API crate's record type
//! cannot be named here (it depends on `gitvault-api`, which depends on this
//! crate), so `gitvault-app` converts.
//!
//! Tables (DDL in `schemas/repositories/0001_baseline.sql` and
//! `0002_required_deployments.sql`, `schemas/iam_abilities/0001_baseline.sql`):
//!
//! | Field | Storage |
//! |---|---|
//! | scalar settings | `protected_branches` columns of the same name |
//! | `status_checks` | `required_status_checks` (`context`, `integration_id`), in id order |
//! | `required_deployment_environments` | `required_deployments.environment`, in id order |
//! | `dismissal_actors` | `review_dismissal_allowances` (`actor_type`, `actor_id`) |
//! | `pull_request_allowances`, `force_push_allowances` | `branch_actor_allowances`, `policy` 0 / 1 |
//! | `authorized` | direct `abilities` on `ProtectedBranch` with action `write` (`protected_branch.rb:1651`) |
//!
//! Actor types are legacy's `User` and `Team`. Apps are a deviation: legacy
//! stores the app's *installation* (`IntegrationInstallation`, and for
//! authorized pushers a `permissions` row on `ProtectedBranch/contents`),
//! while the API model carries the app id; apps are stored as
//! `Integration` rows with the app id, in the same tables. The rule engine
//! (`protection` module) reads `User` rows only, so these grant nothing at
//! push time.
//!
//! [`MysqlProtectionRows::save`] replaces the children in the same
//! transaction as the row, so a reader never sees half an update.

use gitvault_core::error::StorageError;
use sqlx::{MySql, MySqlPool, Row, Transaction};

use crate::map_error;
use crate::protection::policy;

/// Legacy `Ability.actions[:write]` (`ability.rb:53`).
const ABILITY_ACTION_WRITE: u8 = 1;
/// Legacy `Ability.priorities[:direct]` (`ability.rb:54`).
const ABILITY_PRIORITY_DIRECT: u8 = 1;

/// Polymorphic `actor_type` values.
pub mod actor_type {
    pub const USER: &str = "User";
    pub const TEAM: &str = "Team";
    /// See the module docs: an app id, not an installation.
    pub const APP: &str = "Integration";
}

/// Users, teams and apps, each in insertion order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Actors {
    pub users: Vec<u64>,
    pub teams: Vec<u64>,
    pub apps: Vec<u64>,
}

impl Actors {
    fn rows(&self) -> impl Iterator<Item = (&'static str, u64)> + '_ {
        let u = self.users.iter().map(|id| (actor_type::USER, *id));
        let t = self.teams.iter().map(|id| (actor_type::TEAM, *id));
        let a = self.apps.iter().map(|id| (actor_type::APP, *id));
        u.chain(t).chain(a)
    }

    fn push(&mut self, ty: &str, id: u64) {
        match ty {
            actor_type::USER => self.users.push(id),
            actor_type::TEAM => self.teams.push(id),
            actor_type::APP => self.apps.push(id),
            // Legacy installation rows and other types have no place in the model.
            _ => {}
        }
    }
}

/// A `protected_branches` row with its children. Levels are the legacy
/// integers (`ProtectedBranch::LEVELS`: 0 off, 1 non_admins, 2 everyone).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProtectionRow {
    /// 0 to insert.
    pub id: u64,
    pub repository_id: u64,
    pub name: String,
    pub creator_id: u64,
    /// Unix seconds; set by the store on insert/update.
    pub created_at: i64,
    pub updated_at: i64,
    pub required_status_checks_enforcement_level: i32,
    pub strict_required_status_checks_policy: bool,
    /// `(context, integration_id)`.
    pub status_checks: Vec<(String, Option<u64>)>,
    pub pull_request_reviews_enforcement_level: i32,
    pub dismiss_stale_reviews_on_push: bool,
    pub require_code_owner_review: bool,
    pub required_approving_review_count: u32,
    pub require_last_push_approval: bool,
    pub ignore_approvals_from_contributors: bool,
    pub authorized_dismissal_actors_only: bool,
    pub dismissal_actors: Actors,
    pub pull_request_allowances: Actors,
    pub force_push_allowances: Actors,
    pub signature_requirement_enforcement_level: i32,
    pub linear_history_requirement_enforcement_level: i32,
    pub block_force_pushes_enforcement_level: i32,
    pub block_deletions_enforcement_level: i32,
    pub merge_queue_enforcement_level: i32,
    pub required_deployments_enforcement_level: i32,
    pub required_deployment_environments: Vec<String>,
    pub required_review_thread_resolution_enforcement_level: i32,
    pub lock_branch_enforcement_level: i32,
    pub lock_allows_fetch_and_merge: bool,
    pub create_protected: bool,
    pub admin_enforced: bool,
    pub authorized_actors_only: bool,
    pub authorized: Actors,
}

/// The branch protection rows on one pool (single database: the
/// `repositories` and `iam_abilities` keyspaces together).
#[derive(Clone)]
pub struct MysqlProtectionRows {
    pool: MySqlPool,
}

const SCALARS: &[&str] = &[
    "required_status_checks_enforcement_level",
    "strict_required_status_checks_policy",
    "pull_request_reviews_enforcement_level",
    "dismiss_stale_reviews_on_push",
    "require_code_owner_review",
    "required_approving_review_count",
    "require_last_push_approval",
    "ignore_approvals_from_contributors",
    "authorized_dismissal_actors_only",
    "signature_requirement_enforcement_level",
    "linear_history_requirement_enforcement_level",
    "block_force_pushes_enforcement_level",
    "block_deletions_enforcement_level",
    "merge_queue_enforcement_level",
    "required_deployments_enforcement_level",
    "required_review_thread_resolution_enforcement_level",
    "lock_branch_enforcement_level",
    "lock_allows_fetch_and_merge",
    "create_protected",
    "admin_enforced",
    "authorized_actors_only",
];

macro_rules! bind_scalars {
    ($q:expr, $r:expr) => {
        $q.bind($r.required_status_checks_enforcement_level)
            .bind($r.strict_required_status_checks_policy)
            .bind($r.pull_request_reviews_enforcement_level)
            .bind($r.dismiss_stale_reviews_on_push)
            .bind($r.require_code_owner_review)
            .bind($r.required_approving_review_count as i64)
            .bind($r.require_last_push_approval)
            .bind($r.ignore_approvals_from_contributors)
            .bind($r.authorized_dismissal_actors_only)
            .bind($r.signature_requirement_enforcement_level)
            .bind($r.linear_history_requirement_enforcement_level)
            .bind($r.block_force_pushes_enforcement_level)
            .bind($r.block_deletions_enforcement_level)
            .bind($r.merge_queue_enforcement_level)
            .bind($r.required_deployments_enforcement_level)
            .bind($r.required_review_thread_resolution_enforcement_level)
            .bind($r.lock_branch_enforcement_level)
            .bind($r.lock_allows_fetch_and_merge)
            .bind($r.create_protected)
            .bind($r.admin_enforced)
            .bind($r.authorized_actors_only)
    };
}

const EPOCH: &str = "'1970-01-01 00:00:00'";

impl MysqlProtectionRows {
    /// The store over the application database.
    ///
    /// # Parameters:
    /// - `pool`: the database holding the `repositories` and
    ///   `iam_abilities` tables.
    ///
    /// # Returns
    /// The store.
    pub fn new(pool: MySqlPool) -> Self {
        Self { pool }
    }

    /// Every protection of a repository.
    ///
    /// # Parameters:
    /// - `repository_id`: the repository.
    ///
    /// # Returns
    /// Ok() and the rows with their children, in id order, on success,
    /// Err() otherwise.
    ///
    /// # Errors
    /// On a database error, a non-UTF-8 name or context, or an unknown
    /// allowance policy.
    pub async fn list(&self, repository_id: u64) -> Result<Vec<ProtectionRow>, StorageError> {
        let sql = format!(
            "SELECT id, repository_id, name, creator_id, TIMESTAMPDIFF(SECOND, {EPOCH}, created_at) AS c, \
             TIMESTAMPDIFF(SECOND, {EPOCH}, updated_at) AS u, CAST(required_approving_review_count AS SIGNED) AS rarc, {} \
             FROM protected_branches WHERE repository_id = ? ORDER BY id",
            SCALARS.iter().filter(|c| **c != "required_approving_review_count").copied().collect::<Vec<_>>().join(", ")
        );
        let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(repository_id)
            .fetch_all(&self.pool)
            .await
            .map_err(Self::se("protected_branches"))?;
        let mut out = Vec::with_capacity(rows.len());
        for r in &rows {
            out.push(Self::decode(r).map_err(Self::se("protected_branches"))?);
        }
        for row in &mut out {
            self.load_children(row).await?;
        }
        Ok(out)
    }

    async fn load_children(&self, row: &mut ProtectionRow) -> Result<(), StorageError> {
        let id = row.id;
        let checks: Vec<(Vec<u8>, Option<u64>)> =
            sqlx::query_as("SELECT context, integration_id FROM required_status_checks WHERE protected_branch_id = ? ORDER BY id")
                .bind(id)
                .fetch_all(&self.pool)
                .await
                .map_err(Self::se("required_status_checks"))?;
        row.status_checks = checks
            .into_iter()
            .map(|(c, app)| Ok((Self::utf8(c, "required_status_checks.context")?, app)))
            .collect::<Result<_, StorageError>>()?;
        row.required_deployment_environments =
            sqlx::query_scalar("SELECT environment FROM required_deployments WHERE protected_branch_id = ? ORDER BY id")
                .bind(id)
                .fetch_all(&self.pool)
                .await
                .map_err(Self::se("required_deployments"))?;
        let dismissal: Vec<(String, i64)> = sqlx::query_as(
            "SELECT actor_type, CAST(actor_id AS SIGNED) FROM review_dismissal_allowances WHERE protected_branch_id = ? ORDER BY id",
        )
        .bind(id)
        .fetch_all(&self.pool)
        .await
        .map_err(Self::se("review_dismissal_allowances"))?;
        for (ty, actor) in dismissal {
            row.dismissal_actors.push(&ty, actor as u64);
        }
        let allowances: Vec<(i32, String, u64)> = sqlx::query_as(
            "SELECT policy, actor_type, actor_id FROM branch_actor_allowances \
             WHERE protected_branch_id = ? AND repository_id = ? ORDER BY id",
        )
        .bind(id)
        .bind(row.repository_id)
        .fetch_all(&self.pool)
        .await
        .map_err(Self::se("branch_actor_allowances"))?;
        for (pol, ty, actor) in allowances {
            match pol {
                policy::PULL_REQUEST => row.pull_request_allowances.push(&ty, actor),
                policy::FORCE_PUSH => row.force_push_allowances.push(&ty, actor),
                other => return Err(StorageError::Other(format!("branch_actor_allowances.policy: unknown policy {other}"))),
            }
        }
        let authorized: Vec<(String, u64)> = sqlx::query_as(
            "SELECT actor_type, actor_id FROM abilities WHERE subject_type = 'ProtectedBranch' AND subject_id = ? \
             AND priority = ? ORDER BY id",
        )
        .bind(id)
        .bind(ABILITY_PRIORITY_DIRECT)
        .fetch_all(&self.pool)
        .await
        .map_err(Self::se("abilities"))?;
        for (ty, actor) in authorized {
            row.authorized.push(&ty, actor);
        }
        Ok(())
    }

    /// Inserts or updates a protection and replaces its children, in one
    /// transaction.
    ///
    /// # Parameters:
    /// - `row`: the protection; `id` 0 inserts.
    ///
    /// # Returns
    /// Ok() and the stored row (its id and timestamps set) on success,
    /// Err() otherwise.
    ///
    /// # Errors
    /// `Conflict` when another protection of the repository has the name;
    /// `Other` when updating an id that is not this repository's, or when a
    /// value is out of its column's range (strict mode).
    pub async fn save(&self, mut row: ProtectionRow) -> Result<ProtectionRow, StorageError> {
        let mut tx = self.pool.begin().await.map_err(Self::se("protected_branches"))?;
        let clash: Option<u64> =
            sqlx::query_scalar("SELECT id FROM protected_branches WHERE repository_id = ? AND name = ? FOR UPDATE")
                .bind(row.repository_id)
                .bind(row.name.as_bytes())
                .fetch_optional(&mut *tx)
                .await
                .map_err(Self::se("protected_branches"))?;
        if clash.is_some_and(|id| id != row.id) {
            return Err(StorageError::Conflict { table: "protected_branches" });
        }
        let cols = SCALARS.join(", ");
        let marks = vec!["?"; SCALARS.len()].join(", ");
        if row.id == 0 {
            let sql = format!(
                "INSERT INTO protected_branches (repository_id, name, creator_id, created_at, updated_at, {cols}) \
                 VALUES (?, ?, ?, UTC_TIMESTAMP(), UTC_TIMESTAMP(), {marks})"
            );
            let q = sqlx::query(sqlx::AssertSqlSafe(sql)).bind(row.repository_id).bind(row.name.as_bytes()).bind(row.creator_id);
            let res = bind_scalars!(q, row).execute(&mut *tx).await.map_err(Self::se("protected_branches"))?;
            row.id = res.last_insert_id();
        } else {
            let sets = SCALARS.iter().map(|c| format!("{c} = ?")).collect::<Vec<_>>().join(", ");
            let sql = format!(
                "UPDATE protected_branches SET name = ?, updated_at = UTC_TIMESTAMP(), {sets} WHERE id = ? AND repository_id = ?"
            );
            let q = sqlx::query(sqlx::AssertSqlSafe(sql)).bind(row.name.as_bytes());
            let res = bind_scalars!(q, row)
                .bind(row.id)
                .bind(row.repository_id)
                .execute(&mut *tx)
                .await
                .map_err(Self::se("protected_branches"))?;
            if res.rows_affected() == 0 {
                let exists: Option<u64> =
                    sqlx::query_scalar("SELECT id FROM protected_branches WHERE id = ? AND repository_id = ?")
                        .bind(row.id)
                        .bind(row.repository_id)
                        .fetch_optional(&mut *tx)
                        .await
                        .map_err(Self::se("protected_branches"))?;
                if exists.is_none() {
                    return Err(StorageError::Other("protection not found".into()));
                }
            }
        }
        Self::delete_children(&mut tx, row.id).await?;
        Self::insert_children(&mut tx, &row).await?;
        let (c, u): (i64, i64) = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT TIMESTAMPDIFF(SECOND, {EPOCH}, created_at), TIMESTAMPDIFF(SECOND, {EPOCH}, updated_at) \
             FROM protected_branches WHERE id = ?"
        )))
        .bind(row.id)
        .fetch_one(&mut *tx)
        .await
        .map_err(Self::se("protected_branches"))?;
        row.created_at = c;
        row.updated_at = u;
        tx.commit().await.map_err(Self::se("protected_branches"))?;
        Ok(row)
    }

    /// Deletes a protection and its children, in one transaction.
    ///
    /// # Parameters:
    /// - `repository_id`: the repository.
    /// - `id`: the protection.
    ///
    /// # Returns
    /// Ok(true) when it was deleted, Ok(false) when the repository has no
    /// protection with this id, Err() otherwise.
    ///
    /// # Errors
    /// On a database error.
    pub async fn delete(&self, repository_id: u64, id: u64) -> Result<bool, StorageError> {
        let mut tx = self.pool.begin().await.map_err(Self::se("protected_branches"))?;
        let gone = sqlx::query("DELETE FROM protected_branches WHERE id = ? AND repository_id = ?")
            .bind(id)
            .bind(repository_id)
            .execute(&mut *tx)
            .await
            .map_err(Self::se("protected_branches"))?
            .rows_affected();
        if gone == 0 {
            return Ok(false);
        }
        Self::delete_children(&mut tx, id).await?;
        tx.commit().await.map_err(Self::se("protected_branches"))?;
        Ok(true)
    }

    // ------------------------------------------------------------ helpers

    fn se(table: &'static str) -> impl Fn(sqlx::Error) -> StorageError {
        move |e| map_error(&e, table)
    }

    fn utf8(b: Vec<u8>, column: &str) -> Result<String, StorageError> {
        String::from_utf8(b).map_err(|_| StorageError::Other(format!("{column}: not UTF-8")))
    }

    fn decode(r: &sqlx::mysql::MySqlRow) -> Result<ProtectionRow, sqlx::Error> {
        let name: Vec<u8> = r.try_get("name")?;
        let name = String::from_utf8(name).map_err(|e| sqlx::Error::Decode(Box::new(e)))?;
        let rarc: i64 = r.try_get("rarc")?;
        Ok(ProtectionRow {
            id: r.try_get("id")?,
            repository_id: r.try_get("repository_id")?,
            name,
            creator_id: r.try_get("creator_id")?,
            created_at: r.try_get("c")?,
            updated_at: r.try_get("u")?,
            required_status_checks_enforcement_level: r.try_get("required_status_checks_enforcement_level")?,
            strict_required_status_checks_policy: r.try_get("strict_required_status_checks_policy")?,
            pull_request_reviews_enforcement_level: r.try_get("pull_request_reviews_enforcement_level")?,
            dismiss_stale_reviews_on_push: r.try_get("dismiss_stale_reviews_on_push")?,
            require_code_owner_review: r.try_get("require_code_owner_review")?,
            // A signed tinyint (strict mode refuses a value over 127 on write).
            required_approving_review_count: u32::try_from(rarc).map_err(|e| sqlx::Error::Decode(Box::new(e)))?,
            require_last_push_approval: r.try_get("require_last_push_approval")?,
            ignore_approvals_from_contributors: r.try_get("ignore_approvals_from_contributors")?,
            authorized_dismissal_actors_only: r.try_get("authorized_dismissal_actors_only")?,
            signature_requirement_enforcement_level: r.try_get("signature_requirement_enforcement_level")?,
            linear_history_requirement_enforcement_level: r.try_get("linear_history_requirement_enforcement_level")?,
            block_force_pushes_enforcement_level: r.try_get("block_force_pushes_enforcement_level")?,
            block_deletions_enforcement_level: r.try_get("block_deletions_enforcement_level")?,
            merge_queue_enforcement_level: r.try_get("merge_queue_enforcement_level")?,
            required_deployments_enforcement_level: r.try_get("required_deployments_enforcement_level")?,
            required_review_thread_resolution_enforcement_level: r.try_get("required_review_thread_resolution_enforcement_level")?,
            lock_branch_enforcement_level: r.try_get("lock_branch_enforcement_level")?,
            lock_allows_fetch_and_merge: r.try_get("lock_allows_fetch_and_merge")?,
            create_protected: r.try_get("create_protected")?,
            admin_enforced: r.try_get("admin_enforced")?,
            authorized_actors_only: r.try_get("authorized_actors_only")?,
            ..ProtectionRow::default()
        })
    }

    async fn delete_children(tx: &mut Transaction<'_, MySql>, id: u64) -> Result<(), StorageError> {
        for (table, sql) in [
            ("required_status_checks", "DELETE FROM required_status_checks WHERE protected_branch_id = ?"),
            ("required_deployments", "DELETE FROM required_deployments WHERE protected_branch_id = ?"),
            ("review_dismissal_allowances", "DELETE FROM review_dismissal_allowances WHERE protected_branch_id = ?"),
            ("branch_actor_allowances", "DELETE FROM branch_actor_allowances WHERE protected_branch_id = ?"),
            (
                "abilities",
                "DELETE FROM abilities WHERE subject_type = 'ProtectedBranch' AND subject_id = ? AND priority = 1",
            ),
        ] {
            sqlx::query(sql).bind(id).execute(&mut **tx).await.map_err(Self::se(table))?;
        }
        Ok(())
    }

    async fn insert_children(tx: &mut Transaction<'_, MySql>, row: &ProtectionRow) -> Result<(), StorageError> {
        for (context, app) in &row.status_checks {
            sqlx::query(
                "INSERT INTO required_status_checks (protected_branch_id, context, integration_id, created_at, updated_at) \
                 VALUES (?, ?, ?, UTC_TIMESTAMP(), UTC_TIMESTAMP())",
            )
            .bind(row.id)
            .bind(context.as_bytes())
            .bind(*app)
            .execute(&mut **tx)
            .await
            .map_err(Self::se("required_status_checks"))?;
        }
        for env in &row.required_deployment_environments {
            sqlx::query(
                "INSERT INTO required_deployments (protected_branch_id, environment, created_at, updated_at) \
                 VALUES (?, ?, UTC_TIMESTAMP(), UTC_TIMESTAMP())",
            )
            .bind(row.id)
            .bind(env)
            .execute(&mut **tx)
            .await
            .map_err(Self::se("required_deployments"))?;
        }
        for (ty, actor) in row.dismissal_actors.rows() {
            sqlx::query(
                "INSERT INTO review_dismissal_allowances (protected_branch_id, actor_id, actor_type, created_at, updated_at) \
                 VALUES (?, ?, ?, UTC_TIMESTAMP(), UTC_TIMESTAMP())",
            )
            .bind(row.id)
            .bind(actor)
            .bind(ty)
            .execute(&mut **tx)
            .await
            .map_err(Self::se("review_dismissal_allowances"))?;
        }
        for (pol, set) in [(policy::PULL_REQUEST, &row.pull_request_allowances), (policy::FORCE_PUSH, &row.force_push_allowances)] {
            for (ty, actor) in set.rows() {
                sqlx::query(
                    "INSERT INTO branch_actor_allowances (repository_id, protected_branch_id, actor_id, actor_type, policy, \
                     created_at, updated_at) VALUES (?, ?, ?, ?, ?, UTC_TIMESTAMP(6), UTC_TIMESTAMP(6))",
                )
                .bind(row.repository_id)
                .bind(row.id)
                .bind(actor)
                .bind(ty)
                .bind(pol)
                .execute(&mut **tx)
                .await
                .map_err(Self::se("branch_actor_allowances"))?;
            }
        }
        for (ty, actor) in row.authorized.rows() {
            sqlx::query(
                "INSERT INTO abilities (actor_id, actor_type, action, subject_id, subject_type, priority, created_at, \
                 updated_at, parent_id) VALUES (?, ?, ?, ?, 'ProtectedBranch', ?, UTC_TIMESTAMP(), UTC_TIMESTAMP(), 0)",
            )
            .bind(actor)
            .bind(ty)
            .bind(ABILITY_ACTION_WRITE)
            .bind(row.id)
            .bind(ABILITY_PRIORITY_DIRECT)
            .execute(&mut **tx)
            .await
            .map_err(Self::se("abilities"))?;
        }
        Ok(())
    }}
