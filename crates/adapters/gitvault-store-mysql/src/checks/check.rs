//! `CheckStore` over legacy `check_suites` and `check_runs`
//! (`repositories_actions_checks`).
//!
//! Suite mapping (`CheckSuite` field <- column): `id`, `repo` <-
//! `repository_id`, `head_sha`, `app_id` <- `gitvault_app_id`, `status`
//! ([`legacy::check_status`]), `conclusion` ([`legacy::conclusion_of`],
//! `startup_failure` allowed), `rerequestable`, `check_runs_rerunnable`,
//! `explicit_completion`, `workflow_file_path` (varbinary), `created_at`
//! (NULL reads as 0), `started_at`, `completed_at`. Other columns (`push_id`,
//! `head_branch`, `name`, `event`, `external_id`, ...) are left at their
//! defaults on insert and untouched on update.
//!
//! Run mapping (`CheckRun` field <- column): `id`, `repo` <- `repository_id`
//! (nullable in legacy; NULL is bad data), `check_suite_id`, `name`
//! (varbinary), `display_name` (varbinary), `status`, `conclusion`
//! (`startup_failure` refused), `details_url`, `external_id`, `output.title`
//! <- `title`, `output.summary` <- `summary`, `output.text` <- `text`,
//! `created_at`, `started_at`, `completed_at`. `images` and `actions` are
//! YAML-serialized Ruby arrays (check_run.rb:7-8): they are never written
//! and read as empty (`images_json_bytes = 0`, `images_have_urls = true`,
//! `actions_count = 0`).
//!
//! [`MysqlCheckStore::save_run`] saves the run and recomputes its suite in one
//! `REPEATABLE READ` transaction: the suite row is locked `FOR UPDATE` first,
//! so concurrent run saves for one suite serialize and each recompute sees
//! every committed run (`update_suite_after_run_change`, check_suite.rb:629-680).

use std::future::Future;

use gitvault_checks::check::{
    latest_runs_in_suite, update_suite_after_run_change, CheckOutput, CheckRun, CheckSuite, SuiteContext,
};
use gitvault_checks::ports::CheckStore;
use gitvault_core::{Oid, RepoId, StorageError};
use sqlx::mysql::MySqlRow;
use sqlx::{MySql, MySqlPool};

use crate::checks::legacy::{check_status, check_status_value, conclusion_of, conclusion_value};
use crate::checks::{bad_data, begin, col, now_secs, placeholders, se, secs, ts, utf8, TS_PARAM};

const SUITES: &str = "check_suites";
const RUNS: &str = "check_runs";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SuiteRow {
    pub id: u64,
    pub repository_id: u64,
    pub head_sha: String,
    pub gitvault_app_id: u64,
    pub status: i32,
    pub conclusion: Option<i32>,
    pub rerequestable: bool,
    pub check_runs_rerunnable: bool,
    pub explicit_completion: bool,
    pub workflow_file_path: Option<Vec<u8>>,
    pub created_at: Option<i64>,
    pub started_at: Option<i64>,
    pub completed_at: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunRow {
    pub id: u64,
    pub repository_id: Option<u64>,
    pub check_suite_id: u64,
    pub name: Option<Vec<u8>>,
    pub display_name: Option<Vec<u8>>,
    pub status: i32,
    pub conclusion: Option<i32>,
    pub details_url: Option<String>,
    pub external_id: Option<String>,
    pub title: Option<Vec<u8>>,
    pub summary: Option<Vec<u8>>,
    pub text: Option<Vec<u8>>,
    pub created_at: Option<i64>,
    pub started_at: Option<i64>,
    pub completed_at: Option<i64>,
}

/// Pure row -> model.
pub fn suite_from_row(r: SuiteRow) -> Result<CheckSuite, StorageError> {
    Ok(CheckSuite {
        id: r.id,
        repo: RepoId::new(r.repository_id).ok_or_else(|| bad_data("check_suites.repository_id: 0"))?,
        head_sha: Oid::new(&r.head_sha).ok_or_else(|| bad_data(format!("check_suites.head_sha: not an oid {:?}", r.head_sha)))?,
        app_id: r.gitvault_app_id,
        status: check_status(SUITES, r.status)?,
        conclusion: conclusion_of(SUITES, r.conclusion, true)?,
        rerequestable: r.rerequestable,
        check_runs_rerunnable: r.check_runs_rerunnable,
        explicit_completion: r.explicit_completion,
        workflow_file_path: utf8(r.workflow_file_path, "check_suites.workflow_file_path")?,
        created_at: secs(r.created_at, "check_suites.created_at")?.unwrap_or(0),
        started_at: secs(r.started_at, "check_suites.started_at")?,
        completed_at: secs(r.completed_at, "check_suites.completed_at")?,
    })
}

/// Pure row -> model.
pub fn run_from_row(r: RunRow) -> Result<CheckRun, StorageError> {
    let repo = r.repository_id.and_then(RepoId::new).ok_or_else(|| bad_data(format!("check_runs.repository_id: missing on {}", r.id)))?;
    Ok(CheckRun {
        id: r.id,
        repo,
        check_suite_id: r.check_suite_id,
        name: utf8(r.name, "check_runs.name")?.unwrap_or_default(),
        display_name: utf8(r.display_name, "check_runs.display_name")?,
        status: check_status(RUNS, r.status)?,
        conclusion: conclusion_of(RUNS, r.conclusion, false)?,
        details_url: r.details_url,
        external_id: r.external_id,
        output: CheckOutput {
            title: utf8(r.title, "check_runs.title")?,
            summary: utf8(r.summary, "check_runs.summary")?,
            text: utf8(r.text, "check_runs.text")?,
            images_json_bytes: 0,
            images_have_urls: true,
            actions_count: 0,
        },
        created_at: secs(r.created_at, "check_runs.created_at")?.unwrap_or(0),
        started_at: secs(r.started_at, "check_runs.started_at")?,
        completed_at: secs(r.completed_at, "check_runs.completed_at")?,
    })
}

fn suite_columns() -> String {
    format!(
        "id, repository_id, head_sha, gitvault_app_id, status, conclusion, rerequestable, check_runs_rerunnable, \
         explicit_completion, workflow_file_path, {} AS created_at, {} AS started_at, {} AS completed_at",
        ts("created_at"),
        ts("started_at"),
        ts("completed_at")
    )
}

fn run_columns() -> String {
    format!(
        "id, repository_id, check_suite_id, name, display_name, status, conclusion, details_url, external_id, title, \
         summary, text, {} AS created_at, {} AS started_at, {} AS completed_at",
        ts("created_at"),
        ts("started_at"),
        ts("completed_at")
    )
}

fn decode_suite(row: &MySqlRow) -> Result<SuiteRow, StorageError> {
    Ok(SuiteRow {
        id: col(row, "id", SUITES)?,
        repository_id: col(row, "repository_id", SUITES)?,
        head_sha: col(row, "head_sha", SUITES)?,
        gitvault_app_id: col(row, "gitvault_app_id", SUITES)?,
        status: col(row, "status", SUITES)?,
        conclusion: col(row, "conclusion", SUITES)?,
        rerequestable: col(row, "rerequestable", SUITES)?,
        check_runs_rerunnable: col(row, "check_runs_rerunnable", SUITES)?,
        explicit_completion: col(row, "explicit_completion", SUITES)?,
        workflow_file_path: col(row, "workflow_file_path", SUITES)?,
        created_at: col(row, "created_at", SUITES)?,
        started_at: col(row, "started_at", SUITES)?,
        completed_at: col(row, "completed_at", SUITES)?,
    })
}

fn decode_run(row: &MySqlRow) -> Result<RunRow, StorageError> {
    Ok(RunRow {
        id: col(row, "id", RUNS)?,
        repository_id: col(row, "repository_id", RUNS)?,
        check_suite_id: col(row, "check_suite_id", RUNS)?,
        name: col(row, "name", RUNS)?,
        display_name: col(row, "display_name", RUNS)?,
        status: col(row, "status", RUNS)?,
        conclusion: col(row, "conclusion", RUNS)?,
        details_url: col(row, "details_url", RUNS)?,
        external_id: col(row, "external_id", RUNS)?,
        title: col(row, "title", RUNS)?,
        summary: col(row, "summary", RUNS)?,
        text: col(row, "text", RUNS)?,
        created_at: col(row, "created_at", RUNS)?,
        started_at: col(row, "started_at", RUNS)?,
        completed_at: col(row, "completed_at", RUNS)?,
    })
}

/// Inserts (id 0) or updates a suite on `conn`.
async fn write_suite(conn: &mut sqlx::MySqlConnection, s: &CheckSuite, now: u64) -> Result<u64, StorageError> {
    let conclusion = s.conclusion.map(conclusion_value);
    let path = s.workflow_file_path.as_deref().map(str::as_bytes);
    if s.id == 0 {
        let sql = format!(
            "INSERT INTO check_suites (repository_id, head_sha, gitvault_app_id, status, conclusion, rerequestable, \
             check_runs_rerunnable, explicit_completion, workflow_file_path, created_at, updated_at, started_at, completed_at) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, {TS_PARAM}, {TS_PARAM}, {TS_PARAM}, {TS_PARAM})"
        );
        let res = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(s.repo.get())
            .bind(s.head_sha.as_str())
            .bind(s.app_id)
            .bind(check_status_value(s.status))
            .bind(conclusion)
            .bind(s.rerequestable)
            .bind(s.check_runs_rerunnable)
            .bind(s.explicit_completion)
            .bind(path)
            .bind(s.created_at)
            .bind(now)
            .bind(s.started_at)
            .bind(s.completed_at)
            .execute(&mut *conn)
            .await
            .map_err(se(SUITES))?;
        return Ok(res.last_insert_id());
    }
    let sql = format!(
        "UPDATE check_suites SET head_sha = ?, gitvault_app_id = ?, status = ?, conclusion = ?, rerequestable = ?, \
         check_runs_rerunnable = ?, explicit_completion = ?, workflow_file_path = ?, updated_at = {TS_PARAM}, \
         started_at = {TS_PARAM}, completed_at = {TS_PARAM} WHERE id = ? AND repository_id = ?"
    );
    sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(s.head_sha.as_str())
        .bind(s.app_id)
        .bind(check_status_value(s.status))
        .bind(conclusion)
        .bind(s.rerequestable)
        .bind(s.check_runs_rerunnable)
        .bind(s.explicit_completion)
        .bind(path)
        .bind(now)
        .bind(s.started_at)
        .bind(s.completed_at)
        .bind(s.id)
        .bind(s.repo.get())
        .execute(&mut *conn)
        .await
        .map_err(se(SUITES))?;
    Ok(s.id)
}

/// Binds the run columns shared by insert and update, in `RUN_SET` order.
fn bind_run<'q>(
    q: sqlx::query::Query<'q, MySql, sqlx::mysql::MySqlArguments>,
    r: &'q CheckRun,
) -> sqlx::query::Query<'q, MySql, sqlx::mysql::MySqlArguments> {
    q.bind(r.name.as_bytes())
        .bind(r.display_name.as_deref().map(str::as_bytes))
        .bind(check_status_value(r.status))
        .bind(r.conclusion.map(conclusion_value))
        .bind(r.details_url.as_deref())
        .bind(r.external_id.as_deref())
        .bind(r.output.title.as_deref().map(str::as_bytes))
        .bind(r.output.summary.as_deref().map(str::as_bytes))
        .bind(r.output.text.as_deref().map(str::as_bytes))
        .bind(r.started_at)
        .bind(r.completed_at)
}

fn run_set() -> String {
    format!(
        "name = ?, display_name = ?, status = ?, conclusion = ?, details_url = ?, external_id = ?, title = ?, \
         summary = ?, text = ?, started_at = {TS_PARAM}, completed_at = {TS_PARAM}"
    )
}

async fn load_suite(conn: &mut sqlx::MySqlConnection, repo: RepoId, id: u64, lock: bool) -> Result<Option<CheckSuite>, StorageError> {
    let sql = format!(
        "SELECT {} FROM check_suites WHERE id = ? AND repository_id = ?{}",
        suite_columns(),
        if lock { " FOR UPDATE" } else { "" }
    );
    let row = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(id)
        .bind(repo.get())
        .fetch_optional(&mut *conn)
        .await
        .map_err(se(SUITES))?;
    row.as_ref().map(|r| suite_from_row(decode_suite(r)?)).transpose()
}

async fn load_runs(conn: &mut sqlx::MySqlConnection, repo: RepoId, suite_ids: &[u64]) -> Result<Vec<CheckRun>, StorageError> {
    if suite_ids.is_empty() {
        return Ok(Vec::new());
    }
    let sql = format!(
        "SELECT {} FROM check_runs WHERE repository_id = ? AND check_suite_id IN ({}) ORDER BY id",
        run_columns(),
        placeholders(suite_ids.len())
    );
    let mut q = sqlx::query(sqlx::AssertSqlSafe(sql)).bind(repo.get());
    for id in suite_ids {
        q = q.bind(*id);
    }
    let rows = q.fetch_all(&mut *conn).await.map_err(se(RUNS))?;
    rows.iter().map(|r| run_from_row(decode_run(r)?)).collect()
}

#[derive(Clone)]
pub struct MysqlCheckStore {
    pool: MySqlPool,
}

impl MysqlCheckStore {
    /// `pool` points at the `repositories_actions_checks` keyspace.
    pub fn new(pool: MySqlPool) -> Self {
        Self { pool }
    }

    async fn suites_impl(&self, repo: RepoId, shas: &[Oid]) -> Result<Vec<CheckSuite>, StorageError> {
        if shas.is_empty() {
            return Ok(Vec::new());
        }
        let sql = format!(
            "SELECT {} FROM check_suites WHERE repository_id = ? AND head_sha IN ({}) ORDER BY id",
            suite_columns(),
            placeholders(shas.len())
        );
        let mut q = sqlx::query(sqlx::AssertSqlSafe(sql)).bind(repo.get());
        for s in shas {
            q = q.bind(s.as_str());
        }
        let rows = q.fetch_all(&self.pool).await.map_err(se(SUITES))?;
        rows.iter().map(|r| suite_from_row(decode_suite(r)?)).collect()
    }

    async fn suite_impl(&self, repo: RepoId, id: u64) -> Result<Option<CheckSuite>, StorageError> {
        let mut conn = self.pool.acquire().await.map_err(se(SUITES))?;
        load_suite(&mut conn, repo, id, false).await
    }

    async fn runs_impl(&self, repo: RepoId, suite_ids: &[u64]) -> Result<Vec<CheckRun>, StorageError> {
        let mut conn = self.pool.acquire().await.map_err(se(RUNS))?;
        load_runs(&mut conn, repo, suite_ids).await
    }

    /// One check run by id (`Checks.domain.check_runs.for_id(id,
    /// repository_id:)`).
    ///
    /// # Parameters:
    /// - `repo`: the repository.
    /// - `id`: the run id.
    ///
    /// # Returns
    /// The run, or `None` when the repository has no such run.
    ///
    /// # Errors
    /// The query's storage error, or bad legacy data.
    pub async fn run(&self, repo: RepoId, id: u64) -> Result<Option<CheckRun>, StorageError> {
        let suite: Option<u64> = sqlx::query_scalar("SELECT check_suite_id FROM check_runs WHERE id = ? AND repository_id = ?")
            .bind(id)
            .bind(repo.get())
            .fetch_optional(&self.pool)
            .await
            .map_err(se(RUNS))?;
        let Some(suite) = suite else { return Ok(None) };
        Ok(self.runs_impl(repo, &[suite]).await?.into_iter().find(|r| r.id == id))
    }

    async fn save_suite_impl(&self, s: &CheckSuite) -> Result<CheckSuite, StorageError> {
        let mut conn = self.pool.acquire().await.map_err(se(SUITES))?;
        let id = write_suite(&mut conn, s, now_secs()).await?;
        Ok(CheckSuite { id, ..s.clone() })
    }

    /// One transaction: lock the suite, write the run, reload the suite's
    /// runs, recompute and write the suite if it changed.
    ///
    /// The recompute uses `SuiteContext::default()`: whether the workflow run
    /// has a concurrency group lives outside these tables.
    async fn save_run_impl(&self, r: &CheckRun) -> Result<CheckRun, StorageError> {
        let now = now_secs();
        let mut tx = begin(&self.pool, RUNS).await?;
        let suite = load_suite(&mut tx, r.repo, r.check_suite_id, true)
            .await?
            .ok_or_else(|| StorageError::Other(format!("check_suites: no suite {} for run", r.check_suite_id)))?;
        let id = if r.id == 0 {
            let sql = format!(
                "INSERT INTO check_runs SET {}, check_suite_id = ?, repository_id = ?, created_at = {TS_PARAM}, updated_at = {TS_PARAM}",
                run_set()
            );
            let res = bind_run(sqlx::query(sqlx::AssertSqlSafe(sql)), r)
                .bind(r.check_suite_id)
                .bind(r.repo.get())
                .bind(r.created_at)
                .bind(now)
                .execute(&mut *tx)
                .await
                .map_err(se(RUNS))?;
            res.last_insert_id()
        } else {
            let exists: Option<u64> =
                sqlx::query_scalar("SELECT id FROM check_runs WHERE id = ? AND repository_id = ? AND check_suite_id = ? FOR UPDATE")
                    .bind(r.id)
                    .bind(r.repo.get())
                    .bind(r.check_suite_id)
                    .fetch_optional(&mut *tx)
                    .await
                    .map_err(se(RUNS))?;
            if exists.is_none() {
                return Err(StorageError::Other(format!("check_runs: no run {} in suite {}", r.id, r.check_suite_id)));
            }
            let sql = format!("UPDATE check_runs SET {}, updated_at = {TS_PARAM} WHERE id = ?", run_set());
            bind_run(sqlx::query(sqlx::AssertSqlSafe(sql)), r)
                .bind(now)
                .bind(r.id)
                .execute(&mut *tx)
                .await
                .map_err(se(RUNS))?;
            r.id
        };
        let runs = load_runs(&mut tx, r.repo, &[suite.id]).await?;
        let latest = latest_runs_in_suite(&runs);
        if let Some(up) = update_suite_after_run_change(&suite, &latest, SuiteContext::default(), now) {
            let s = CheckSuite { status: up.status, conclusion: up.conclusion, completed_at: up.completed_at, ..suite };
            write_suite(&mut tx, &s, now).await?;
        }
        tx.commit().await.map_err(se(RUNS))?;
        Ok(CheckRun { id, ..r.clone() })
    }
}

impl CheckStore for MysqlCheckStore {
    fn suites_for_shas<'a>(
        &'a self,
        repo: RepoId,
        shas: &'a [Oid],
    ) -> impl Future<Output = Result<Vec<CheckSuite>, StorageError>> + Send + 'a {
        self.suites_impl(repo, shas)
    }

    fn suite<'a>(&'a self, repo: RepoId, id: u64) -> impl Future<Output = Result<Option<CheckSuite>, StorageError>> + Send + 'a {
        self.suite_impl(repo, id)
    }

    fn runs_for_suites<'a>(
        &'a self,
        repo: RepoId,
        suite_ids: &'a [u64],
    ) -> impl Future<Output = Result<Vec<CheckRun>, StorageError>> + Send + 'a {
        self.runs_impl(repo, suite_ids)
    }

    fn save_suite<'a>(&'a self, suite: &'a CheckSuite) -> impl Future<Output = Result<CheckSuite, StorageError>> + Send + 'a {
        self.save_suite_impl(suite)
    }

    fn save_run<'a>(&'a self, run: &'a CheckRun) -> impl Future<Output = Result<CheckRun, StorageError>> + Send + 'a {
        self.save_run_impl(run)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gitvault_checks::check::{CheckStatus, Conclusion};

    fn suite_row() -> SuiteRow {
        SuiteRow {
            id: 5,
            repository_id: 2,
            head_sha: "b".repeat(40),
            gitvault_app_id: 15,
            status: 2,
            conclusion: Some(8),
            rerequestable: true,
            check_runs_rerunnable: false,
            explicit_completion: true,
            workflow_file_path: Some(b".github/workflows/ci.yml".to_vec()),
            created_at: Some(100),
            started_at: Some(110),
            completed_at: None,
        }
    }

    fn run_row() -> RunRow {
        RunRow {
            id: 9,
            repository_id: Some(2),
            check_suite_id: 5,
            name: Some(b"build".to_vec()),
            display_name: None,
            status: -1,
            conclusion: None,
            details_url: Some("https://x".into()),
            external_id: Some("e1".into()),
            title: Some(b"T".to_vec()),
            summary: Some(b"S".to_vec()),
            text: None,
            created_at: Some(120),
            started_at: None,
            completed_at: None,
        }
    }

    #[test]
    fn suite_maps_every_column() {
        let s = suite_from_row(suite_row()).unwrap();
        assert_eq!((s.id, s.repo.get(), s.app_id), (5, 2, 15));
        assert_eq!(s.status, CheckStatus::Completed);
        assert_eq!(s.conclusion, Some(Conclusion::StartupFailure));
        assert!(s.rerequestable && !s.check_runs_rerunnable && s.explicit_completion);
        assert_eq!(s.workflow_file_path.as_deref(), Some(".github/workflows/ci.yml"));
        assert_eq!((s.created_at, s.started_at, s.completed_at), (100, Some(110), None));
    }

    #[test]
    fn suite_bad_values() {
        assert!(suite_from_row(SuiteRow { status: 9, ..suite_row() }).is_err());
        assert!(suite_from_row(SuiteRow { conclusion: Some(99), ..suite_row() }).is_err());
        assert!(suite_from_row(SuiteRow { head_sha: "nope".into(), ..suite_row() }).is_err());
        assert!(suite_from_row(SuiteRow { started_at: Some(-5), ..suite_row() }).is_err());
    }

    #[test]
    fn run_maps_every_column() {
        let r = run_from_row(run_row()).unwrap();
        assert_eq!((r.id, r.repo.get(), r.check_suite_id), (9, 2, 5));
        assert_eq!(r.name, "build");
        assert_eq!(r.status, CheckStatus::Requested);
        assert_eq!(r.conclusion, None);
        assert_eq!(r.output.title.as_deref(), Some("T"));
        assert_eq!(r.output.summary.as_deref(), Some("S"));
        assert_eq!(r.output.images_json_bytes, 0);
        assert!(r.output.images_have_urls);
        assert_eq!(r.created_at, 120);
    }

    #[test]
    fn run_bad_values() {
        assert!(run_from_row(RunRow { conclusion: Some(8), ..run_row() }).is_err(), "startup_failure is suite-only");
        assert!(run_from_row(RunRow { repository_id: None, ..run_row() }).is_err());
        assert!(run_from_row(RunRow { status: 7, ..run_row() }).is_err());
        assert!(run_from_row(RunRow { name: Some(vec![0xc3]), ..run_row() }).is_err());
    }
}
