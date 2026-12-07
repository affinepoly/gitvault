//! `DeploymentStore` over legacy `deployments` and `deployment_statuses`.
//! Legacy `db/schema-domains.yml` places both in `issues_pull_requests`
//! (db/issues-pull-requests-structure.sql), so this store gets that pool.
//!
//! Deployment mapping (`Deployment` field <- column): `id`, `repo` <-
//! `repository_id`, `sha`, `git_ref` <- `ref` (varbinary), `task`
//! (NULL reads as `deploy`, the column default), `environment`,
//! `latest_environment`, `transient_environment`, `production_environment`,
//! `description` (blob), `payload` (mediumblob), `creator_id`,
//! `integration_id` <- `performed_by_integration_id`, `created_at`,
//! `latest_status_state` ([`legacy::deployment_state`]),
//! `latest_deployment_status_id`. `check_run_id`, `environment_id`,
//! `latest_environment_id` and `tree_oid` are not written.
//!
//! Status mapping (`DeploymentStatus` field <- column): `id`,
//! `deployment_id`, `repo` <- `repository_id` (NULL falls back to the
//! deployment's), `state`, `description`, `environment`, `environment_url`,
//! `log_url` <- `target_url` (legacy rename, deployment_status.rb:59),
//! `creator_id`, `integration_id` <- `performed_by_integration_id`,
//! `created_at`. `environment_id` is not written.
//!
//! Concurrency:
//!
//! - [`MysqlDeploymentStore::insert_status`] runs in one `REPEATABLE READ`
//!   transaction: it locks the deployment row and every deployment that is
//!   currently `success` in the status's environment (`FOR UPDATE`, next-key
//!   locks on `index_deployments_on_repository_latest_status_state`), inserts
//!   the status and moves the deployment's `latest_*` columns
//!   (`update_deployments_latest_status_and_environment`). Two statuses for
//!   one environment therefore serialize.
//! - Auto-inactive guard: an `inactive` status shaped like the ones
//!   `auto_inactive` builds (no description, no environment_url, no
//!   integration, same creator and log_url as the target's current latest
//!   status) is only written while the target is still `success` in that
//!   environment and a newer `success` exists there. Otherwise the write is
//!   skipped and the target's current latest status is returned. This stops
//!   the race where two deployments succeed concurrently and each marks the
//!   other inactive, and a stale candidate list overriding a newer success.
//! - [`MysqlDeploymentStore::save_deployment`] only moves `latest_*` forward:
//!   they are replaced only if the given `latest_deployment_status_id` is not
//!   older than the stored one, so a stale in-memory deployment cannot roll
//!   back a newer status.

use std::future::Future;

use gitvault_checks::deployment::{Deployment, DeploymentState, DeploymentStatus};
use gitvault_checks::ports::DeploymentStore;
use gitvault_core::{Oid, RepoId, StorageError};
use sqlx::mysql::MySqlRow;
use sqlx::MySqlPool;

use crate::checks::legacy::deployment_state;
use crate::checks::{bad_data, begin, col, now_secs, se, secs, ts, utf8, TS_PARAM};

const DEPLOYMENTS: &str = "deployments";
const STATUSES: &str = "deployment_statuses";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeploymentRow {
    pub id: u64,
    pub repository_id: u64,
    pub sha: String,
    pub git_ref: Option<Vec<u8>>,
    pub task: Option<String>,
    pub environment: Option<String>,
    pub latest_environment: Option<String>,
    pub transient_environment: bool,
    pub production_environment: bool,
    pub description: Option<Vec<u8>>,
    pub payload: Option<Vec<u8>>,
    pub creator_id: u64,
    pub performed_by_integration_id: Option<u64>,
    pub created_at: Option<i64>,
    pub latest_status_state: Option<String>,
    pub latest_deployment_status_id: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeploymentStatusRow {
    pub id: u64,
    pub deployment_id: u64,
    pub repository_id: Option<u64>,
    pub state: String,
    pub description: Option<String>,
    pub environment: Option<String>,
    pub environment_url: Option<String>,
    pub target_url: Option<Vec<u8>>,
    pub creator_id: u64,
    pub performed_by_integration_id: Option<u64>,
    pub created_at: Option<i64>,
}

/// Pure row -> model.
pub fn deployment_from_row(r: DeploymentRow) -> Result<Deployment, StorageError> {
    Ok(Deployment {
        id: r.id,
        repo: RepoId::new(r.repository_id).ok_or_else(|| bad_data("deployments.repository_id: 0"))?,
        sha: Oid::new(&r.sha).ok_or_else(|| bad_data(format!("deployments.sha: not an oid {:?}", r.sha)))?,
        git_ref: utf8(r.git_ref, "deployments.ref")?,
        task: r.task.unwrap_or_else(|| "deploy".to_owned()),
        environment: r.environment,
        latest_environment: r.latest_environment,
        transient_environment: r.transient_environment,
        production_environment: r.production_environment,
        description: utf8(r.description, "deployments.description")?,
        payload: utf8(r.payload, "deployments.payload")?,
        creator_id: r.creator_id,
        integration_id: r.performed_by_integration_id,
        created_at: secs(r.created_at, "deployments.created_at")?.unwrap_or(0),
        latest_status_state: r
            .latest_status_state
            .as_deref()
            .map(|s| deployment_state("deployments.latest_status_state", s))
            .transpose()?,
        latest_deployment_status_id: r.latest_deployment_status_id,
    })
}

/// Pure row -> model. `fallback_repo` is used when the legacy
/// `repository_id` column is NULL (older rows).
pub fn deployment_status_from_row(r: DeploymentStatusRow, fallback_repo: RepoId) -> Result<DeploymentStatus, StorageError> {
    let repo = match r.repository_id {
        Some(id) => RepoId::new(id).ok_or_else(|| bad_data("deployment_statuses.repository_id: 0"))?,
        None => fallback_repo,
    };
    Ok(DeploymentStatus {
        id: r.id,
        deployment_id: r.deployment_id,
        repo,
        state: deployment_state("deployment_statuses.state", &r.state)?,
        description: r.description,
        environment: r.environment,
        environment_url: r.environment_url,
        log_url: utf8(r.target_url, "deployment_statuses.target_url")?,
        creator_id: r.creator_id,
        integration_id: r.performed_by_integration_id,
        created_at: secs(r.created_at, "deployment_statuses.created_at")?.unwrap_or(0),
    })
}

/// Whether an `inactive` status has the shape `auto_inactive` gives it
/// (gitvault_checks::deployment::auto_inactive; legacy
/// set_previous_environment_deployments_inactive!, deployment.rb:384-395),
/// relative to the target's current latest status.
pub fn looks_auto_inactive(s: &DeploymentStatus, current_latest: Option<&DeploymentStatus>) -> bool {
    s.state == DeploymentState::Inactive
        && s.description.is_none()
        && s.environment_url.is_none()
        && s.integration_id.is_none()
        && current_latest.is_some_and(|l| l.creator_id == s.creator_id && l.log_url == s.log_url)
}

/// The auto-inactive guard, pure: given the target and the
/// `(deployment_id, latest_deployment_status_id)` of every deployment that is
/// `success` in the environment, decide whether marking the target inactive
/// is still correct.
pub fn auto_inactive_still_valid(target: &Deployment, environment: Option<&str>, successes: &[(u64, Option<u64>)]) -> bool {
    if target.latest_status_state != Some(DeploymentState::Success) || target.latest_environment.as_deref() != environment {
        return false;
    }
    let mine = target.latest_deployment_status_id.unwrap_or(0);
    successes.iter().any(|(id, latest)| *id != target.id && latest.unwrap_or(0) > mine)
}

fn deployment_columns(prefix: &str) -> String {
    let p = |c: &str| format!("{prefix}{c}");
    format!(
        "{}, {}, {}, {} AS git_ref, {}, {}, {}, {}, {}, {}, {}, {}, {}, {} AS created_at, {}, {}",
        p("id"),
        p("repository_id"),
        p("sha"),
        p("ref"),
        p("task"),
        p("environment"),
        p("latest_environment"),
        p("transient_environment"),
        p("production_environment"),
        p("description"),
        p("payload"),
        p("creator_id"),
        p("performed_by_integration_id"),
        ts(&p("created_at")),
        p("latest_status_state"),
        p("latest_deployment_status_id"),
    )
}

fn status_columns(prefix: &str, alias: &str) -> String {
    let p = |c: &str| format!("{prefix}{c} AS {alias}{c}");
    format!(
        "{}, {}, {}, {}, {}, {}, {}, {}, {}, {}, {} AS {alias}created_at",
        p("id"),
        p("deployment_id"),
        p("repository_id"),
        p("state"),
        p("description"),
        p("environment"),
        p("environment_url"),
        p("target_url"),
        p("creator_id"),
        p("performed_by_integration_id"),
        ts(&format!("{prefix}created_at")),
    )
}

fn decode_deployment(row: &MySqlRow) -> Result<DeploymentRow, StorageError> {
    let t = DEPLOYMENTS;
    Ok(DeploymentRow {
        id: col(row, "id", t)?,
        repository_id: col(row, "repository_id", t)?,
        sha: col(row, "sha", t)?,
        git_ref: col(row, "git_ref", t)?,
        task: col(row, "task", t)?,
        environment: col(row, "environment", t)?,
        latest_environment: col(row, "latest_environment", t)?,
        transient_environment: col(row, "transient_environment", t)?,
        production_environment: col(row, "production_environment", t)?,
        description: col(row, "description", t)?,
        payload: col(row, "payload", t)?,
        creator_id: col(row, "creator_id", t)?,
        performed_by_integration_id: col(row, "performed_by_integration_id", t)?,
        created_at: col(row, "created_at", t)?,
        latest_status_state: col(row, "latest_status_state", t)?,
        latest_deployment_status_id: col(row, "latest_deployment_status_id", t)?,
    })
}

fn decode_status(row: &MySqlRow, alias: &str) -> Result<DeploymentStatusRow, StorageError> {
    let t = STATUSES;
    let c = |n: &str| format!("{alias}{n}");
    Ok(DeploymentStatusRow {
        id: col(row, &c("id"), t)?,
        deployment_id: col(row, &c("deployment_id"), t)?,
        repository_id: col(row, &c("repository_id"), t)?,
        state: col(row, &c("state"), t)?,
        description: col(row, &c("description"), t)?,
        environment: col(row, &c("environment"), t)?,
        environment_url: col(row, &c("environment_url"), t)?,
        target_url: col(row, &c("target_url"), t)?,
        creator_id: col(row, &c("creator_id"), t)?,
        performed_by_integration_id: col(row, &c("performed_by_integration_id"), t)?,
        created_at: col(row, &c("created_at"), t)?,
    })
}

async fn load_deployment(
    conn: &mut sqlx::MySqlConnection,
    repo: RepoId,
    id: u64,
    lock: bool,
) -> Result<Option<Deployment>, StorageError> {
    let sql = format!(
        "SELECT {} FROM deployments WHERE id = ? AND repository_id = ?{}",
        deployment_columns(""),
        if lock { " FOR UPDATE" } else { "" }
    );
    let row = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(id)
        .bind(repo.get())
        .fetch_optional(&mut *conn)
        .await
        .map_err(se(DEPLOYMENTS))?;
    row.as_ref().map(|r| deployment_from_row(decode_deployment(r)?)).transpose()
}

async fn load_status(conn: &mut sqlx::MySqlConnection, repo: RepoId, id: u64) -> Result<Option<DeploymentStatus>, StorageError> {
    let sql = format!("SELECT {} FROM deployment_statuses s WHERE s.id = ?", status_columns("s.", "s_"));
    let row = sqlx::query(sqlx::AssertSqlSafe(sql)).bind(id).fetch_optional(&mut *conn).await.map_err(se(STATUSES))?;
    row.as_ref().map(|r| deployment_status_from_row(decode_status(r, "s_")?, repo)).transpose()
}

#[derive(Clone)]
pub struct MysqlDeploymentStore {
    pool: MySqlPool,
}

impl MysqlDeploymentStore {
    /// `pool` points at the keyspace holding `deployments` and
    /// `deployment_statuses` (legacy `issues_pull_requests`).
    pub fn new(pool: MySqlPool) -> Self {
        Self { pool }
    }

    async fn deployment_impl(&self, repo: RepoId, id: u64) -> Result<Option<Deployment>, StorageError> {
        let mut conn = self.pool.acquire().await.map_err(se(DEPLOYMENTS))?;
        load_deployment(&mut conn, repo, id, false).await
    }

    /// `repo.deployments`, newest first.
    ///
    /// # Parameters:
    /// - `repo`: the repository.
    ///
    /// # Returns
    /// The deployments, highest id first.
    ///
    /// # Errors
    /// The query's storage error, or bad legacy data.
    pub async fn list(&self, repo: RepoId) -> Result<Vec<Deployment>, StorageError> {
        let ids: Vec<u64> = sqlx::query_scalar("SELECT id FROM deployments WHERE repository_id = ? ORDER BY id DESC")
            .bind(repo.get())
            .fetch_all(&self.pool)
            .await
            .map_err(se(DEPLOYMENTS))?;
        let mut conn = self.pool.acquire().await.map_err(se(DEPLOYMENTS))?;
        let mut out = Vec::with_capacity(ids.len());
        for id in ids {
            if let Some(d) = load_deployment(&mut conn, repo, id, false).await? {
                out.push(d);
            }
        }
        Ok(out)
    }

    /// `deployment.destroy!`: the deployment and its statuses, in one
    /// transaction.
    ///
    /// # Parameters:
    /// - `repo`: the repository.
    /// - `id`: the deployment.
    ///
    /// # Returns
    /// Whether a deployment was removed.
    ///
    /// # Errors
    /// The query's storage error.
    pub async fn delete(&self, repo: RepoId, id: u64) -> Result<bool, StorageError> {
        let mut tx = begin(&self.pool, DEPLOYMENTS).await?;
        let removed = sqlx::query("DELETE FROM deployments WHERE id = ? AND repository_id = ?")
            .bind(id)
            .bind(repo.get())
            .execute(&mut *tx)
            .await
            .map_err(se(DEPLOYMENTS))?
            .rows_affected()
            == 1;
        if removed {
            sqlx::query("DELETE FROM deployment_statuses WHERE deployment_id = ?")
                .bind(id)
                .execute(&mut *tx)
                .await
                .map_err(se(STATUSES))?;
        }
        tx.commit().await.map_err(se(DEPLOYMENTS))?;
        Ok(removed)
    }

    async fn statuses_impl(&self, repo: RepoId, deployment_id: u64) -> Result<Vec<DeploymentStatus>, StorageError> {
        // Joined so a status is only returned for a deployment in `repo`.
        let sql = format!(
            "SELECT {} FROM deployment_statuses s JOIN deployments d ON d.id = s.deployment_id \
             WHERE s.deployment_id = ? AND d.repository_id = ? ORDER BY s.id DESC",
            status_columns("s.", "s_")
        );
        let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(deployment_id)
            .bind(repo.get())
            .fetch_all(&self.pool)
            .await
            .map_err(se(STATUSES))?;
        rows.iter().map(|r| deployment_status_from_row(decode_status(r, "s_")?, repo)).collect()
    }

    async fn save_deployment_impl(&self, d: &Deployment) -> Result<Deployment, StorageError> {
        let now = now_secs();
        let state = d.latest_status_state.map(DeploymentState::as_str);
        if d.id == 0 {
            let sql = format!(
                "INSERT INTO deployments (description, payload, sha, repository_id, creator_id, created_at, updated_at, ref, \
                 environment, task, transient_environment, production_environment, performed_by_integration_id, \
                 latest_deployment_status_id, latest_environment, latest_status_state) \
                 VALUES (?, ?, ?, ?, ?, {TS_PARAM}, {TS_PARAM}, ?, ?, ?, ?, ?, ?, ?, ?, ?)"
            );
            let res = sqlx::query(sqlx::AssertSqlSafe(sql))
                .bind(d.description.as_deref().map(str::as_bytes))
                .bind(d.payload.as_deref().map(str::as_bytes))
                .bind(d.sha.as_str())
                .bind(d.repo.get())
                .bind(d.creator_id)
                .bind(d.created_at)
                .bind(now)
                .bind(d.git_ref.as_deref().map(str::as_bytes))
                .bind(d.environment.as_deref())
                .bind(&d.task)
                .bind(d.transient_environment)
                .bind(d.production_environment)
                .bind(d.integration_id)
                .bind(d.latest_deployment_status_id)
                .bind(d.latest_environment.as_deref())
                .bind(state)
                .execute(&self.pool)
                .await
                .map_err(se(DEPLOYMENTS))?;
            return Ok(Deployment { id: res.last_insert_id(), ..d.clone() });
        }
        // MySQL applies single-table SET assignments left to right, so the
        // monotonic guard compares against the stored id until it is
        // assigned last.
        let guard = "COALESCE(?, 0) >= COALESCE(latest_deployment_status_id, 0)";
        let sql = format!(
            "UPDATE deployments SET description = ?, payload = ?, sha = ?, updated_at = {TS_PARAM}, ref = ?, environment = ?, \
             task = ?, transient_environment = ?, production_environment = ?, performed_by_integration_id = ?, \
             latest_environment = IF({guard}, ?, latest_environment), \
             latest_status_state = IF({guard}, ?, latest_status_state), \
             latest_deployment_status_id = IF({guard}, ?, latest_deployment_status_id) \
             WHERE id = ? AND repository_id = ?"
        );
        sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(d.description.as_deref().map(str::as_bytes))
            .bind(d.payload.as_deref().map(str::as_bytes))
            .bind(d.sha.as_str())
            .bind(now)
            .bind(d.git_ref.as_deref().map(str::as_bytes))
            .bind(d.environment.as_deref())
            .bind(&d.task)
            .bind(d.transient_environment)
            .bind(d.production_environment)
            .bind(d.integration_id)
            .bind(d.latest_deployment_status_id)
            .bind(d.latest_environment.as_deref())
            .bind(d.latest_deployment_status_id)
            .bind(state)
            .bind(d.latest_deployment_status_id)
            .bind(d.latest_deployment_status_id)
            .bind(d.id)
            .bind(d.repo.get())
            .execute(&self.pool)
            .await
            .map_err(se(DEPLOYMENTS))?;
        Ok(d.clone())
    }

    async fn insert_status_impl(&self, s: &DeploymentStatus) -> Result<DeploymentStatus, StorageError> {
        let mut tx = begin(&self.pool, STATUSES).await?;
        let target = load_deployment(&mut tx, s.repo, s.deployment_id, true)
            .await?
            .ok_or_else(|| StorageError::Other(format!("deployments: no deployment {}", s.deployment_id)))?;
        // Lock every deployment currently `success` in this environment so
        // concurrent statuses (and auto-inactive sweeps) here serialize.
        let successes: Vec<(u64, Option<u64>)> = sqlx::query_as(
            "SELECT id, latest_deployment_status_id FROM deployments \
             WHERE repository_id = ? AND latest_environment <=> ? AND latest_status_state = 'success' FOR UPDATE",
        )
        .bind(s.repo.get())
        .bind(s.environment.as_deref())
        .fetch_all(&mut *tx)
        .await
        .map_err(se(DEPLOYMENTS))?;
        let current = match target.latest_deployment_status_id {
            Some(id) => load_status(&mut tx, s.repo, id).await?,
            None => None,
        };
        if looks_auto_inactive(s, current.as_ref())
            && !auto_inactive_still_valid(&target, s.environment.as_deref(), &successes)
        {
            // Nothing to write; the caller's follow-up `save_deployment` with
            // this status is a no-op under the monotonic guard.
            tx.commit().await.map_err(se(STATUSES))?;
            return current.ok_or(StorageError::Conflict { table: STATUSES });
        }
        let sql = format!(
            "INSERT INTO deployment_statuses (state, description, target_url, deployment_id, creator_id, created_at, \
             updated_at, environment_url, performed_by_integration_id, environment, repository_id) \
             VALUES (?, ?, ?, ?, ?, {TS_PARAM}, {TS_PARAM}, ?, ?, ?, ?)"
        );
        let res = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(s.state.as_str())
            .bind(s.description.as_deref())
            .bind(s.log_url.as_deref().map(str::as_bytes))
            .bind(s.deployment_id)
            .bind(s.creator_id)
            .bind(s.created_at)
            .bind(s.created_at)
            .bind(s.environment_url.as_deref())
            .bind(s.integration_id)
            .bind(s.environment.as_deref())
            .bind(s.repo.get())
            .execute(&mut *tx)
            .await
            .map_err(se(STATUSES))?;
        let id = res.last_insert_id();
        sqlx::query(
            "UPDATE deployments SET latest_deployment_status_id = ?, latest_status_state = ?, latest_environment = ? \
             WHERE id = ?",
        )
        .bind(id)
        .bind(s.state.as_str())
        .bind(s.environment.as_deref())
        .bind(s.deployment_id)
        .execute(&mut *tx)
        .await
        .map_err(se(DEPLOYMENTS))?;
        tx.commit().await.map_err(se(STATUSES))?;
        Ok(DeploymentStatus { id, ..s.clone() })
    }

    async fn with_latest_impl(&self, repo: RepoId, environment: Option<&str>) -> Result<Vec<(Deployment, DeploymentStatus)>, StorageError> {
        let sql = format!(
            "SELECT {}, {} FROM deployments d JOIN deployment_statuses s ON s.id = d.latest_deployment_status_id \
             WHERE d.repository_id = ? AND d.latest_environment <=> ? ORDER BY d.created_at DESC, d.id DESC",
            deployment_columns("d."),
            status_columns("s.", "s_")
        );
        let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(repo.get())
            .bind(environment)
            .fetch_all(&self.pool)
            .await
            .map_err(se(DEPLOYMENTS))?;
        rows.iter()
            .map(|r| {
                let d = deployment_from_row(decode_deployment(r)?)?;
                let s = deployment_status_from_row(decode_status(r, "s_")?, repo)?;
                Ok((d, s))
            })
            .collect()
    }
}

impl DeploymentStore for MysqlDeploymentStore {
    fn deployment<'a>(&'a self, repo: RepoId, id: u64) -> impl Future<Output = Result<Option<Deployment>, StorageError>> + Send + 'a {
        self.deployment_impl(repo, id)
    }

    fn statuses<'a>(
        &'a self,
        repo: RepoId,
        deployment_id: u64,
    ) -> impl Future<Output = Result<Vec<DeploymentStatus>, StorageError>> + Send + 'a {
        self.statuses_impl(repo, deployment_id)
    }

    fn save_deployment<'a>(&'a self, d: &'a Deployment) -> impl Future<Output = Result<Deployment, StorageError>> + Send + 'a {
        self.save_deployment_impl(d)
    }

    fn insert_status<'a>(
        &'a self,
        s: &'a DeploymentStatus,
    ) -> impl Future<Output = Result<DeploymentStatus, StorageError>> + Send + 'a {
        self.insert_status_impl(s)
    }

    fn with_latest_in_environment<'a>(
        &'a self,
        repo: RepoId,
        environment: Option<&'a str>,
    ) -> impl Future<Output = Result<Vec<(Deployment, DeploymentStatus)>, StorageError>> + Send + 'a {
        self.with_latest_impl(repo, environment)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo() -> RepoId {
        RepoId::new(4).unwrap()
    }

    fn dep_row() -> DeploymentRow {
        DeploymentRow {
            id: 11,
            repository_id: 4,
            sha: "c".repeat(40),
            git_ref: Some(b"main".to_vec()),
            task: None,
            environment: Some("production".into()),
            latest_environment: Some("production".into()),
            transient_environment: false,
            production_environment: true,
            description: Some(b"d".to_vec()),
            payload: Some(b"{}".to_vec()),
            creator_id: 3,
            performed_by_integration_id: None,
            created_at: Some(50),
            latest_status_state: Some("success".into()),
            latest_deployment_status_id: Some(100),
        }
    }

    fn status_row() -> DeploymentStatusRow {
        DeploymentStatusRow {
            id: 100,
            deployment_id: 11,
            repository_id: None,
            state: "success".into(),
            description: None,
            environment: Some("production".into()),
            environment_url: Some("https://app".into()),
            target_url: Some(b"https://log".to_vec()),
            creator_id: 3,
            performed_by_integration_id: Some(8),
            created_at: Some(60),
        }
    }

    #[test]
    fn deployment_maps_every_column() {
        let d = deployment_from_row(dep_row()).unwrap();
        assert_eq!((d.id, d.repo.get()), (11, 4));
        assert_eq!(d.git_ref.as_deref(), Some("main"));
        assert_eq!(d.task, "deploy", "NULL task reads as the column default");
        assert!(d.production_environment && !d.transient_environment);
        assert_eq!(d.payload.as_deref(), Some("{}"));
        assert_eq!(d.latest_status_state, Some(DeploymentState::Success));
        assert_eq!(d.latest_deployment_status_id, Some(100));
        assert_eq!(d.created_at, 50);
    }

    #[test]
    fn deployment_bad_values() {
        assert!(deployment_from_row(DeploymentRow { latest_status_state: Some("bogus".into()), ..dep_row() }).is_err());
        assert!(deployment_from_row(DeploymentRow { sha: "x".into(), ..dep_row() }).is_err());
        assert!(deployment_from_row(DeploymentRow { payload: Some(vec![0xff, 0xfe]), ..dep_row() }).is_err());
    }

    #[test]
    fn status_maps_every_column() {
        let s = deployment_status_from_row(status_row(), repo()).unwrap();
        assert_eq!(s.repo, repo(), "NULL repository_id falls back");
        assert_eq!(s.state, DeploymentState::Success);
        assert_eq!(s.log_url.as_deref(), Some("https://log"));
        assert_eq!(s.integration_id, Some(8));
        let s = deployment_status_from_row(DeploymentStatusRow { repository_id: Some(9), ..status_row() }, repo()).unwrap();
        assert_eq!(s.repo.get(), 9);
        assert!(deployment_status_from_row(DeploymentStatusRow { state: "unknown".into(), ..status_row() }, repo()).is_err());
    }

    fn inactive_for(latest: &DeploymentStatus) -> DeploymentStatus {
        DeploymentStatus {
            id: 0,
            state: DeploymentState::Inactive,
            description: None,
            environment_url: None,
            integration_id: None,
            ..latest.clone()
        }
    }

    #[test]
    fn auto_inactive_shape() {
        let latest = deployment_status_from_row(status_row(), repo()).unwrap();
        assert!(looks_auto_inactive(&inactive_for(&latest), Some(&latest)));
        let explicit = DeploymentStatus { description: Some("manual".into()), ..inactive_for(&latest) };
        assert!(!looks_auto_inactive(&explicit, Some(&latest)));
        let other_creator = DeploymentStatus { creator_id: 99, ..inactive_for(&latest) };
        assert!(!looks_auto_inactive(&other_creator, Some(&latest)));
        assert!(!looks_auto_inactive(&inactive_for(&latest), None));
    }

    #[test]
    fn auto_inactive_guard() {
        let d = deployment_from_row(dep_row()).unwrap();
        let env = Some("production");
        // A newer success exists: deactivating the older one is right.
        assert!(auto_inactive_still_valid(&d, env, &[(11, Some(100)), (12, Some(101))]));
        // The target is the newest success: concurrent sweep must not deactivate it.
        assert!(!auto_inactive_still_valid(&d, env, &[(11, Some(100)), (12, Some(90))]));
        assert!(!auto_inactive_still_valid(&d, env, &[(11, Some(100))]));
        // The target moved on (no longer success, or another environment).
        let failed = Deployment { latest_status_state: Some(DeploymentState::Failure), ..d.clone() };
        assert!(!auto_inactive_still_valid(&failed, env, &[(12, Some(101))]));
        assert!(!auto_inactive_still_valid(&d, Some("staging"), &[(12, Some(101))]));
    }
}
