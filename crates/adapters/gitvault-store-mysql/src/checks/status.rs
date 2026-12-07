//! `StatusStore` over legacy `statuses` (`repositories_actions_checks`).
//!
//! Column mapping (`CommitStatus` field <- column):
//! `id` <- `id`, `repo` <- `repository_id`, `sha` <- `sha`, `context` <-
//! `context`, `state` <- `state` ([`legacy::commit_state`]), `description` <-
//! `description`, `target_url` <- `target_url` (blob), `creator_id` <-
//! `creator_id`, `integration_id` <- `performed_by_integration_id`,
//! `created_at` <- `created_at` (NULL reads as 0). `updated_at` is written as
//! `created_at`; `pull_request_id`, `oauth_application_id`, `tree_oid`,
//! `commit_oid` and `archived_at` are left NULL (no domain field).
//!
//! The per-(sha, context) cap (`Status::MAX_PER_SHA_AND_CONTEXT`, status.rb:35)
//! is enforced inside [`MysqlStatusStore::insert`]: in one `REPEATABLE READ`
//! transaction the matching rows are counted with `FOR UPDATE`, which takes
//! next-key locks on the `(repository_id, sha, context)` index range, so a
//! concurrent insert for the same sha and context waits (or deadlocks and is
//! retried) instead of slipping past the count. At the cap the insert is
//! refused with `StorageError::Conflict { table: "statuses" }`.

use std::future::Future;

use gitvault_checks::ports::StatusStore;
use gitvault_checks::status::{CommitStatus, ValidStatus, MAX_PER_SHA_AND_CONTEXT};
use gitvault_core::{Oid, RepoId, StorageError};
use sqlx::mysql::MySqlRow;
use sqlx::MySqlPool;

use crate::checks::{bad_data, begin, col, legacy, placeholders, se, secs, ts, utf8, TS_PARAM};

const T: &str = "statuses";

/// One `statuses` row, decoded column by column.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatusRow {
    pub id: i64,
    pub repository_id: u64,
    pub sha: String,
    pub context: String,
    pub state: String,
    pub description: Option<String>,
    pub target_url: Option<Vec<u8>>,
    pub creator_id: u64,
    pub performed_by_integration_id: Option<u64>,
    pub created_at: Option<i64>,
}

/// Pure row -> model.
pub fn status_from_row(r: StatusRow) -> Result<CommitStatus, StorageError> {
    Ok(CommitStatus {
        id: u64::try_from(r.id).map_err(|_| bad_data(format!("statuses.id: negative {}", r.id)))?,
        repo: RepoId::new(r.repository_id).ok_or_else(|| bad_data("statuses.repository_id: 0"))?,
        sha: Oid::new(&r.sha).ok_or_else(|| bad_data(format!("statuses.sha: not an oid {:?}", r.sha)))?,
        context: r.context,
        state: legacy::commit_state(&r.state)?,
        description: r.description,
        target_url: utf8(r.target_url, "statuses.target_url")?,
        creator_id: r.creator_id,
        integration_id: r.performed_by_integration_id,
        created_at: secs(r.created_at, "statuses.created_at")?.unwrap_or(0),
    })
}

fn select_columns() -> String {
    format!(
        "id, repository_id, sha, context, state, description, target_url, creator_id, performed_by_integration_id, {} AS created_at",
        ts("created_at")
    )
}

fn decode(row: &MySqlRow) -> Result<StatusRow, StorageError> {
    Ok(StatusRow {
        id: col(row, "id", T)?,
        repository_id: col(row, "repository_id", T)?,
        sha: col(row, "sha", T)?,
        context: col(row, "context", T)?,
        state: col(row, "state", T)?,
        description: col(row, "description", T)?,
        target_url: col(row, "target_url", T)?,
        creator_id: col(row, "creator_id", T)?,
        performed_by_integration_id: col(row, "performed_by_integration_id", T)?,
        created_at: col(row, "created_at", T)?,
    })
}

/// `context` is utf8mb3; legacy returns 0 for contexts it cannot store
/// (`count_per_sha_and_context`, packages/statuses/app/public/statuses/service.rb:32-36).
fn unicode3(s: &str) -> bool {
    s.chars().all(|c| (c as u32) <= 0xFFFF)
}

#[derive(Clone)]
pub struct MysqlStatusStore {
    pool: MySqlPool,
}

impl MysqlStatusStore {
    /// `pool` points at the `repositories_actions_checks` keyspace.
    pub fn new(pool: MySqlPool) -> Self {
        Self { pool }
    }

    /// `count_per_sha_and_context` / `count_per_sha`
    /// (packages/statuses/app/public/statuses/service.rb:32-66).
    async fn count_impl(&self, repo: RepoId, sha: &Oid, context: Option<&str>) -> Result<u64, StorageError> {
        let n: i64 = match context {
            Some(c) if !unicode3(c) => return Ok(0),
            Some(c) => sqlx::query_scalar("SELECT COUNT(*) FROM statuses WHERE repository_id = ? AND sha = ? AND context = ?")
                .bind(repo.get())
                .bind(sha.as_str())
                .bind(c)
                .fetch_one(&self.pool)
                .await
                .map_err(se(T))?,
            None => sqlx::query_scalar(
                "SELECT COUNT(*) FROM statuses FORCE INDEX (index_statuses_on_repository_id_and_sha_and_context) \
                 WHERE repository_id = ? AND sha = ?",
            )
            .bind(repo.get())
            .bind(sha.as_str())
            .fetch_one(&self.pool)
            .await
            .map_err(se(T))?,
        };
        Ok(n as u64)
    }

    async fn insert_impl(&self, v: &ValidStatus, now: u64) -> Result<CommitStatus, StorageError> {
        let mut tx = begin(&self.pool, T).await?;
        let count: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM statuses WHERE repository_id = ? AND sha = ? AND context = ? FOR UPDATE",
        )
        .bind(v.repo.get())
        .bind(v.sha.as_str())
        .bind(&v.context)
        .fetch_one(&mut *tx)
        .await
        .map_err(se(T))?;
        if count as u64 >= MAX_PER_SHA_AND_CONTEXT {
            return Err(StorageError::Conflict { table: T });
        }
        let sql = format!(
            "INSERT INTO statuses (state, description, target_url, sha, repository_id, creator_id, created_at, updated_at, \
             context, performed_by_integration_id) VALUES (?, ?, ?, ?, ?, ?, {TS_PARAM}, {TS_PARAM}, ?, ?)"
        );
        let res = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(v.state.as_str())
            .bind(&v.description)
            .bind(v.target_url.as_deref().map(str::as_bytes))
            .bind(v.sha.as_str())
            .bind(v.repo.get())
            .bind(v.creator_id)
            .bind(now)
            .bind(now)
            .bind(&v.context)
            .bind(v.integration_id)
            .execute(&mut *tx)
            .await
            .map_err(se(T))?;
        tx.commit().await.map_err(se(T))?;
        Ok(CommitStatus {
            id: res.last_insert_id(),
            repo: v.repo,
            sha: v.sha.clone(),
            context: v.context.clone(),
            state: v.state,
            description: v.description.clone(),
            target_url: v.target_url.clone(),
            creator_id: v.creator_id,
            integration_id: v.integration_id,
            created_at: now,
        })
    }

    /// Every status of a sha, newest first (`Statuses.domain.list_for_sha`).
    ///
    /// # Parameters:
    /// - `repo`: the repository.
    /// - `sha`: the commit.
    ///
    /// # Returns
    /// The statuses, highest id first.
    ///
    /// # Errors
    /// The query's storage error, or bad legacy data.
    pub async fn for_sha(&self, repo: RepoId, sha: &Oid) -> Result<Vec<CommitStatus>, StorageError> {
        let sql = format!(
            "SELECT {} FROM statuses WHERE repository_id = ? AND sha = ? ORDER BY id DESC",
            select_columns()
        );
        let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(repo.get())
            .bind(sha.as_str())
            .fetch_all(&self.pool)
            .await
            .map_err(se(T))?;
        rows.iter().map(|r| status_from_row(decode(r)?)).collect()
    }

    /// Legacy `MAX(id) ... GROUP BY sha, context`, then the rows in id order
    /// (packages/statuses domain.rb:555-567).
    async fn current_impl(
        &self,
        repo: RepoId,
        shas: &[Oid],
        contexts: Option<&[String]>,
    ) -> Result<Vec<CommitStatus>, StorageError> {
        let contexts: Option<Vec<&String>> = contexts.map(|c| c.iter().filter(|c| unicode3(c)).collect());
        if shas.is_empty() || contexts.as_ref().is_some_and(Vec::is_empty) {
            return Ok(Vec::new());
        }
        let mut sql = format!(
            "SELECT {} FROM statuses WHERE id IN (SELECT * FROM (SELECT MAX(id) FROM statuses \
             WHERE repository_id = ? AND sha IN ({})",
            select_columns(),
            placeholders(shas.len())
        );
        if let Some(c) = &contexts {
            sql.push_str(&format!(" AND context IN ({})", placeholders(c.len())));
        }
        sql.push_str(" GROUP BY sha, context) AS latest) ORDER BY id");
        let mut q = sqlx::query(sqlx::AssertSqlSafe(sql)).bind(repo.get());
        for s in shas {
            q = q.bind(s.as_str());
        }
        for c in contexts.iter().flatten() {
            q = q.bind(c.as_str());
        }
        let rows = q.fetch_all(&self.pool).await.map_err(se(T))?;
        rows.iter().map(|r| status_from_row(decode(r)?)).collect()
    }
}

impl StatusStore for MysqlStatusStore {
    fn count_per_sha_and_context<'a>(
        &'a self,
        repo: RepoId,
        sha: &'a Oid,
        context: &'a str,
    ) -> impl Future<Output = Result<u64, StorageError>> + Send + 'a {
        self.count_impl(repo, sha, Some(context))
    }

    fn count_per_sha<'a>(&'a self, repo: RepoId, sha: &'a Oid) -> impl Future<Output = Result<u64, StorageError>> + Send + 'a {
        self.count_impl(repo, sha, None)
    }

    fn insert<'a>(&'a self, status: &'a ValidStatus, now: u64) -> impl Future<Output = Result<CommitStatus, StorageError>> + Send + 'a {
        self.insert_impl(status, now)
    }

    fn current_for_shas<'a>(
        &'a self,
        repo: RepoId,
        shas: &'a [Oid],
        contexts: Option<&'a [String]>,
    ) -> impl Future<Output = Result<Vec<CommitStatus>, StorageError>> + Send + 'a {
        self.current_impl(repo, shas, contexts)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gitvault_checks::status::CommitState;

    fn row() -> StatusRow {
        StatusRow {
            id: 7,
            repository_id: 3,
            sha: "a".repeat(40),
            context: "ci/build".into(),
            state: "success".into(),
            description: Some("ok".into()),
            target_url: Some(b"https://ci.example/1".to_vec()),
            creator_id: 9,
            performed_by_integration_id: Some(42),
            created_at: Some(1_700_000_000),
        }
    }

    #[test]
    fn maps_every_column() {
        let s = status_from_row(row()).unwrap();
        assert_eq!(s.id, 7);
        assert_eq!(s.repo.get(), 3);
        assert_eq!(s.sha.as_str(), "a".repeat(40));
        assert_eq!(s.context, "ci/build");
        assert_eq!(s.state, CommitState::Success);
        assert_eq!(s.target_url.as_deref(), Some("https://ci.example/1"));
        assert_eq!(s.integration_id, Some(42));
        assert_eq!(s.created_at, 1_700_000_000);
    }

    #[test]
    fn null_created_at_reads_as_zero() {
        let s = status_from_row(StatusRow { created_at: None, ..row() }).unwrap();
        assert_eq!(s.created_at, 0);
    }

    #[test]
    fn bad_rows_are_storage_errors() {
        assert!(status_from_row(StatusRow { state: "unknown".into(), ..row() }).is_err());
        assert!(status_from_row(StatusRow { sha: "zz".into(), ..row() }).is_err());
        assert!(status_from_row(StatusRow { repository_id: 0, ..row() }).is_err());
        assert!(status_from_row(StatusRow { id: -1, ..row() }).is_err());
        assert!(status_from_row(StatusRow { target_url: Some(vec![0xff]), ..row() }).is_err());
    }

    #[test]
    fn unicode3_guard() {
        assert!(unicode3("ci/büld"));
        assert!(!unicode3("ci/\u{1F600}"));
    }
}
