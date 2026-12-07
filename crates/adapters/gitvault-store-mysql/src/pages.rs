//! MySQL implementations of the Pages ports of `gitvault-pages`, over
//! `schemas/pages` (repository root).
//!
//! | Port | Tables |
//! |---|---|
//! | `PagesStore` | legacy `pages`, `page_builds` (plus the rewrite's `warning` column) and `page_deployments` |
//! | `engine::queue::BuildQueue` | `pages_build_jobs`, `pages_build_dedupe_keys` (new) |
//! | `engine::statuses::DeploymentStatuses` | `pages_deployment_statuses` (new; legacy keeps them in the deployer service) |
//!
//! Times are `datetime` columns in UTC read and written as Unix seconds;
//! the queue's times are Unix milliseconds in `bigint` columns.
//!
//! The queue's per-site rules hold under concurrent workers: `enqueue`
//! and `claim` lock the rows they read (`FOR UPDATE`) inside one
//! transaction, and a site with a job under a live lease is skipped.

use std::collections::HashSet;
use std::time::Duration;

use gitvault_core::error::StorageError;
use gitvault_core::ids::RepoId;
use gitvault_core::outbox::UnixMillis;
use gitvault_pages::build::PageBuild;
use gitvault_pages::deployment::PageDeployment;
use gitvault_pages::engine::queue::{BuildJob, BuildQueue, BuildRequest, Enqueued};
use gitvault_pages::engine::statuses::{DeploymentStatus, DeploymentStatuses};
use gitvault_pages::ports::PagesStore;
use gitvault_pages::site::{BuildStatus, BuildType, Page};
use sqlx::mysql::MySqlRow;
use sqlx::{MySqlPool, Row};

use crate::map_error;

/// `datetime` from Unix seconds.
const AT: &str = "DATE_ADD('1970-01-01 00:00:00', INTERVAL ? SECOND)";

/// Pages sites, builds and deployments in MySQL.
#[derive(Clone)]
pub struct MysqlPagesStore {
    pool: MySqlPool,
}

impl MysqlPagesStore {
    const PAGE_SELECT: &'static str = "SELECT id, repository_id, status, cname, parent_domain, www_parent_domain, four_oh_four, \
         build_type, source, source_ref_name, source_subdir, public, https_redirect, hsts_max_age, subdomain, \
         TIMESTAMPDIFF(SECOND, '1970-01-01 00:00:00', deleted_at) AS deleted, deleted_cname, built_revision FROM pages";

    const BUILD_SELECT: &'static str = "SELECT id, page_id, status, error, pusher_id, `commit`, duration, page_deployment_id, warning, \
         TIMESTAMPDIFF(SECOND, '1970-01-01 00:00:00', created_at) AS created, \
         TIMESTAMPDIFF(SECOND, '1970-01-01 00:00:00', updated_at) AS updated FROM page_builds";

    const DEPLOYMENT_SELECT: &'static str = "SELECT id, page_id, ref_name, token, revision, check_run_id, \
         TIMESTAMPDIFF(SECOND, '1970-01-01 00:00:00', updated_at) AS updated FROM page_deployments";

    /// The store.
    ///
    /// # Parameters:
    /// - `pool`: a pool on the database holding the Pages tables and `repositories`.
    ///
    /// # Returns
    /// The store.
    pub fn new(pool: MySqlPool) -> Self {
        Self { pool }
    }

    /// A storage error for a row that does not decode.
    fn bad(table: &str, what: impl std::fmt::Display) -> StorageError {
        StorageError::Other(format!("{table}: {what}"))
    }

    /// A `varbinary` column as text.
    fn text(row: &MySqlRow, col: &str, table: &str) -> Result<Option<String>, StorageError> {
        let v: Option<Vec<u8>> = row.try_get(col).map_err(|e| Self::bad(table, e))?;
        Ok(v.map(|b| String::from_utf8_lossy(&b).into_owned()))
    }

    /// `Page::Build::STATUSES` from the column.
    fn status(s: &str) -> Option<BuildStatus> {
        match s {
            "building" => Some(BuildStatus::Building),
            "errored" => Some(BuildStatus::Errored),
            "built" => Some(BuildStatus::Built),
            _ => None,
        }
    }

    /// `enum :build_type` (`page.rb:46`): `legacy` 0, `workflow` 1.
    fn build_type_code(t: BuildType) -> u8 {
        match t {
            BuildType::Legacy => 0,
            BuildType::Workflow => 1,
        }
    }

    /// Decodes a row of [`Self::PAGE_SELECT`].
    fn page(row: &MySqlRow) -> Result<Page, StorageError> {
        let t = "pages";
        let e = |x: sqlx::Error| Self::bad(t, x);
        let repo: Option<i64> = row.try_get("repository_id").map_err(e)?;
        let status: Option<String> = row.try_get("status").map_err(e)?;
        Ok(Page {
            id: row.try_get::<i64, _>("id").map_err(e)? as u64,
            repo_id: RepoId::new(repo.unwrap_or(0) as u64).ok_or_else(|| Self::bad(t, "repository_id is not set"))?,
            status: status.as_deref().and_then(Self::status),
            cname: row.try_get("cname").map_err(e)?,
            parent_domain: row.try_get("parent_domain").map_err(e)?,
            www_parent_domain: row.try_get("www_parent_domain").map_err(e)?,
            four_oh_four: row.try_get::<Option<bool>, _>("four_oh_four").map_err(e)?.unwrap_or(false),
            build_type: if row.try_get::<u8, _>("build_type").map_err(e)? == 1 { BuildType::Workflow } else { BuildType::Legacy },
            source: row.try_get("source").map_err(e)?,
            source_ref_name: Self::text(row, "source_ref_name", t)?,
            source_subdir: Self::text(row, "source_subdir", t)?,
            public: row.try_get("public").map_err(e)?,
            https_redirect: row.try_get("https_redirect").map_err(e)?,
            hsts_max_age: row.try_get::<Option<i32>, _>("hsts_max_age").map_err(e)?.map(i64::from),
            subdomain: row.try_get("subdomain").map_err(e)?,
            deleted_at: row.try_get("deleted").map_err(e)?,
            deleted_cname: row.try_get("deleted_cname").map_err(e)?,
            built_revision: row.try_get("built_revision").map_err(e)?,
        })
    }

    /// Decodes a row of [`Self::BUILD_SELECT`].
    fn build(row: &MySqlRow) -> Result<PageBuild, StorageError> {
        let t = "page_builds";
        let e = |x: sqlx::Error| Self::bad(t, x);
        let status: Option<String> = row.try_get("status").map_err(e)?;
        Ok(PageBuild {
            id: row.try_get("id").map_err(e)?,
            page_id: row.try_get::<Option<u64>, _>("page_id").map_err(e)?.unwrap_or_default(),
            status: status.as_deref().and_then(Self::status).ok_or_else(|| Self::bad(t, format!("status {status:?}")))?,
            error: row.try_get("error").map_err(e)?,
            pusher_id: row.try_get("pusher_id").map_err(e)?,
            commit: row.try_get("commit").map_err(e)?,
            duration: row.try_get::<Option<u64>, _>("duration").map_err(e)?.unwrap_or_default() as i64,
            page_deployment_id: row.try_get("page_deployment_id").map_err(e)?,
            warning: row.try_get("warning").map_err(e)?,
            created_at: row.try_get::<Option<i64>, _>("created").map_err(e)?.unwrap_or_default(),
            updated_at: row.try_get::<Option<i64>, _>("updated").map_err(e)?.unwrap_or_default(),
        })
    }

    /// Decodes a row of [`Self::DEPLOYMENT_SELECT`].
    fn deployment(row: &MySqlRow) -> Result<PageDeployment, StorageError> {
        let t = "page_deployments";
        let e = |x: sqlx::Error| Self::bad(t, x);
        Ok(PageDeployment {
            id: row.try_get("id").map_err(e)?,
            page_id: row.try_get("page_id").map_err(e)?,
            ref_name: Self::text(row, "ref_name", t)?.unwrap_or_default(),
            token: row.try_get::<Option<String>, _>("token").map_err(e)?.unwrap_or_default(),
            revision: row.try_get("revision").map_err(e)?,
            check_run_id: row.try_get("check_run_id").map_err(e)?,
            updated_at: row.try_get("updated").map_err(e)?,
        })
    }

    /// Pages matching a condition.
    ///
    /// # Parameters:
    /// - `cond`: SQL condition with one `?`.
    /// - `bind`: its value, as text.
    ///
    /// # Errors
    /// A storage error from the read.
    async fn pages_where(&self, cond: &str, bind: String) -> Result<Vec<Page>, StorageError> {
        let rows = sqlx::query(sqlx::AssertSqlSafe(format!("{} WHERE {cond} ORDER BY id", Self::PAGE_SELECT)))
            .bind(bind)
            .fetch_all(&self.pool)
            .await
            .map_err(|e| map_error(&e, "pages"))?;
        rows.iter().map(Self::page).collect()
    }

    /// Deployments of a page matching a condition, newest first.
    ///
    /// # Parameters:
    /// - `page_id`: the page.
    /// - `cond`: SQL condition with one `?`.
    /// - `bind`: its value.
    ///
    /// # Errors
    /// A storage error from the read.
    async fn deployments_where(&self, page_id: u64, cond: &str, bind: Vec<u8>) -> Result<Vec<PageDeployment>, StorageError> {
        let sql = format!("{} WHERE page_id = ? AND {cond} ORDER BY updated_at DESC, id DESC", Self::DEPLOYMENT_SELECT);
        let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(page_id)
            .bind(bind)
            .fetch_all(&self.pool)
            .await
            .map_err(|e| map_error(&e, "page_deployments"))?;
        rows.iter().map(Self::deployment).collect()
    }

    /// Writes a page's columns.
    ///
    /// # Parameters:
    /// - `page`: the page; `id == 0` inserts.
    ///
    /// # Returns
    /// The id.
    ///
    /// # Errors
    /// `Conflict` on a unique key (repository, cname, subdomain); another
    /// storage error.
    async fn write_page(&self, page: &Page) -> Result<u64, StorageError> {
        let cols = format!(
            "repository_id = ?, status = ?, cname = ?, parent_domain = ?, www_parent_domain = ?, four_oh_four = ?, \
             build_type = ?, source = ?, source_ref_name = ?, source_subdir = ?, public = ?, https_redirect = ?, \
             hsts_max_age = ?, subdomain = ?, deleted_at = {AT}, deleted_cname = ?, built_revision = ?"
        );
        let sql = if page.id == 0 { format!("INSERT INTO pages SET {cols}") } else { format!("UPDATE pages SET {cols} WHERE id = ?") };
        let mut q = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(page.repo_id.get())
            .bind(page.status.map(BuildStatus::as_str))
            .bind(page.cname.as_deref())
            .bind(page.parent_domain.as_deref())
            .bind(page.www_parent_domain.as_deref())
            .bind(page.four_oh_four)
            .bind(Self::build_type_code(page.build_type))
            .bind(page.source.as_deref())
            .bind(page.source_ref_name.as_deref().map(str::as_bytes))
            .bind(page.source_subdir.as_deref().map(str::as_bytes))
            .bind(page.public)
            .bind(page.https_redirect)
            .bind(page.hsts_max_age.map(|v| v as i32))
            .bind(page.subdomain.as_deref())
            .bind(page.deleted_at)
            .bind(page.deleted_cname.as_deref())
            .bind(page.built_revision.as_deref());
        if page.id != 0 {
            q = q.bind(page.id);
        }
        let r = q.execute(&self.pool).await.map_err(|e| map_error(&e, "pages"))?;
        Ok(if page.id == 0 { r.last_insert_id() } else { page.id })
    }

    /// Writes a build's columns.
    ///
    /// # Parameters:
    /// - `b`: the build; `id == 0` inserts.
    ///
    /// # Returns
    /// The id.
    ///
    /// # Errors
    /// A storage error from the write.
    async fn write_build(&self, b: &PageBuild) -> Result<u64, StorageError> {
        let cols = format!(
            "page_id = ?, status = ?, error = ?, pusher_id = ?, `commit` = ?, duration = ?, page_deployment_id = ?, \
             warning = ?, created_at = {AT}, updated_at = {AT}"
        );
        let sql = if b.id == 0 { format!("INSERT INTO page_builds SET {cols}") } else { format!("UPDATE page_builds SET {cols} WHERE id = ?") };
        let mut q = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(b.page_id)
            .bind(b.status.as_str())
            .bind(b.error.as_deref())
            .bind(b.pusher_id)
            .bind(b.commit.as_deref())
            .bind(b.duration.max(0) as u64)
            .bind(b.page_deployment_id)
            .bind(b.warning.as_deref())
            .bind(b.created_at)
            .bind(b.updated_at);
        if b.id != 0 {
            q = q.bind(b.id);
        }
        let r = q.execute(&self.pool).await.map_err(|e| map_error(&e, "page_builds"))?;
        Ok(if b.id == 0 { r.last_insert_id() } else { b.id })
    }

    /// `generate_token`: 5 random bytes, hex (10 characters).
    async fn token(&self) -> Result<String, StorageError> {
        sqlx::query_scalar("SELECT LOWER(HEX(RANDOM_BYTES(5)))")
            .fetch_one(&self.pool)
            .await
            .map_err(|e| map_error(&e, "page_deployments"))
    }
}

impl PagesStore for MysqlPagesStore {
    async fn page_for_repo(&self, repo: RepoId) -> Result<Option<Page>, StorageError> {
        Ok(self.pages_where("repository_id = ?", repo.get().to_string()).await?.into_iter().next())
    }

    async fn page_by_cname(&self, cname: &str) -> Result<Option<Page>, StorageError> {
        // The column's collation compares case-insensitively.
        Ok(self.pages_where("cname = ?", cname.to_owned()).await?.into_iter().next())
    }

    async fn insert_page(&self, page: Page) -> Result<Page, StorageError> {
        let id = self.write_page(&Page { id: 0, ..page.clone() }).await?;
        Ok(Page { id, ..page })
    }

    async fn update_page(&self, page: &Page) -> Result<(), StorageError> {
        self.write_page(page).await.map(|_| ())
    }

    async fn delete_page(&self, page_id: u64) -> Result<bool, StorageError> {
        let err = |e: sqlx::Error| map_error(&e, "pages");
        let mut tx = self.pool.begin().await.map_err(err)?;
        for sql in ["DELETE FROM page_builds WHERE page_id = ?", "DELETE FROM page_deployments WHERE page_id = ?"] {
            sqlx::query(sql).bind(page_id).execute(&mut *tx).await.map_err(err)?;
        }
        let r = sqlx::query("DELETE FROM pages WHERE id = ?").bind(page_id).execute(&mut *tx).await.map_err(err)?;
        tx.commit().await.map_err(err)?;
        Ok(r.rows_affected() == 1)
    }

    async fn cname_owner(&self, cnames: &[String], exclude_page: u64) -> Result<Option<u64>, StorageError> {
        if cnames.is_empty() {
            return Ok(None);
        }
        let sql = format!(
            "SELECT CAST(COALESCE(r.owner_id, 0) AS UNSIGNED) FROM pages p LEFT JOIN repositories r ON r.id = p.repository_id \
             WHERE p.id <> ? AND p.cname IN ({}) ORDER BY p.id LIMIT 1",
            vec!["?"; cnames.len()].join(", ")
        );
        let mut q = sqlx::query_scalar::<_, u64>(sqlx::AssertSqlSafe(sql)).bind(exclude_page);
        for c in cnames {
            q = q.bind(c);
        }
        q.fetch_optional(&self.pool).await.map_err(|e| map_error(&e, "pages"))
    }

    async fn list_builds(&self, page_id: u64, offset: u64, limit: u64) -> Result<(Vec<PageBuild>, u64), StorageError> {
        let total: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM page_builds WHERE page_id = ?")
            .bind(page_id)
            .fetch_one(&self.pool)
            .await
            .map_err(|e| map_error(&e, "page_builds"))?;
        let sql = format!("{} WHERE page_id = ? ORDER BY updated_at DESC, id DESC LIMIT ? OFFSET ?", Self::BUILD_SELECT);
        let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(page_id)
            .bind(limit)
            .bind(offset)
            .fetch_all(&self.pool)
            .await
            .map_err(|e| map_error(&e, "page_builds"))?;
        Ok((rows.iter().map(Self::build).collect::<Result<_, _>>()?, total as u64))
    }

    async fn get_build(&self, page_id: u64, id: u64) -> Result<Option<PageBuild>, StorageError> {
        let row = sqlx::query(sqlx::AssertSqlSafe(format!("{} WHERE id = ? AND page_id = ?", Self::BUILD_SELECT)))
            .bind(id)
            .bind(page_id)
            .fetch_optional(&self.pool)
            .await
            .map_err(|e| map_error(&e, "page_builds"))?;
        row.as_ref().map(Self::build).transpose()
    }

    async fn insert_build(&self, build: PageBuild) -> Result<PageBuild, StorageError> {
        let id = self.write_build(&PageBuild { id: 0, ..build.clone() }).await?;
        Ok(PageBuild { id, ..build })
    }

    async fn update_build(&self, build: &PageBuild) -> Result<(), StorageError> {
        self.write_build(build).await.map(|_| ())
    }

    async fn deployment_for_ref(&self, page_id: u64, ref_name: &str) -> Result<Option<PageDeployment>, StorageError> {
        Ok(self.deployments_where(page_id, "ref_name = ?", ref_name.as_bytes().to_vec()).await?.into_iter().next())
    }

    async fn deployment_by_id(&self, page_id: u64, id: u64) -> Result<Option<PageDeployment>, StorageError> {
        Ok(self.deployments_where(page_id, "id = ?", id.to_string().into_bytes()).await?.into_iter().next())
    }

    async fn deployment_by_revision(&self, page_id: u64, revision: &str) -> Result<Option<PageDeployment>, StorageError> {
        Ok(self.deployments_where(page_id, "revision = ?", revision.as_bytes().to_vec()).await?.into_iter().next())
    }

    async fn insert_deployment(&self, d: PageDeployment) -> Result<PageDeployment, StorageError> {
        let token = if d.token.is_empty() { self.token().await? } else { d.token.clone() };
        let sql = format!(
            "INSERT INTO page_deployments (page_id, ref_name, revision, token, check_run_id, created_at, updated_at) \
             VALUES (?, ?, ?, ?, ?, {AT}, {AT})"
        );
        let r = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(d.page_id)
            .bind(d.ref_name.as_bytes())
            .bind(d.revision.as_deref())
            .bind(&token)
            .bind(d.check_run_id)
            .bind(d.updated_at)
            .bind(d.updated_at)
            .execute(&self.pool)
            .await
            .map_err(|e| map_error(&e, "page_deployments"))?;
        Ok(PageDeployment { id: r.last_insert_id(), token, ..d })
    }

    async fn update_deployment(&self, d: &PageDeployment) -> Result<(), StorageError> {
        let sql = format!(
            "UPDATE page_deployments SET ref_name = ?, revision = ?, token = ?, check_run_id = ?, updated_at = {AT} \
             WHERE id = ? AND page_id = ?"
        );
        sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(d.ref_name.as_bytes())
            .bind(d.revision.as_deref())
            .bind(&d.token)
            .bind(d.check_run_id)
            .bind(d.updated_at)
            .bind(d.id)
            .bind(d.page_id)
            .execute(&self.pool)
            .await
            .map_err(|e| map_error(&e, "page_deployments"))?;
        Ok(())
    }
}

/// The Pages build queue in MySQL.
#[derive(Clone)]
pub struct MysqlBuildQueue {
    pool: MySqlPool,
}

impl MysqlBuildQueue {
    /// The queue.
    ///
    /// # Parameters:
    /// - `pool`: a pool on the database holding `pages_build_jobs`.
    ///
    /// # Returns
    /// The queue.
    pub fn new(pool: MySqlPool) -> Self {
        Self { pool }
    }

    /// Decodes a job row.
    fn job(row: &MySqlRow) -> Result<BuildJob, StorageError> {
        let t = "pages_build_jobs";
        let e = |x: sqlx::Error| StorageError::Other(format!("{t}: {x}"));
        let ref_name: Option<Vec<u8>> = row.try_get("ref_name").map_err(e)?;
        Ok(BuildJob {
            id: row.try_get("id").map_err(e)?,
            request: BuildRequest {
                page_id: row.try_get("page_id").map_err(e)?,
                repo: RepoId::new(row.try_get("repository_id").map_err(e)?)
                    .ok_or_else(|| StorageError::Other(format!("{t}: repository_id is 0")))?,
                ref_name: ref_name.map(|v| String::from_utf8_lossy(&v).into_owned()),
                commit: row.try_get("commit_oid").map_err(e)?,
                pusher_id: row.try_get("pusher_id").map_err(e)?,
                dedupe_key: None,
            },
            attempts: row.try_get("attempts").map_err(e)?,
        })
    }

    /// Runs `UPDATE`s that must touch a row this owner holds.
    ///
    /// # Errors
    /// A storage error from the write.
    async fn owned_update(&self, sql: &str, binds: (Option<u32>, Option<u64>), id: u64, owner: &str) -> Result<bool, StorageError> {
        let mut q = sqlx::query(sqlx::AssertSqlSafe(sql.to_owned()));
        if let Some(a) = binds.0 {
            q = q.bind(a);
        }
        if let Some(d) = binds.1 {
            q = q.bind(d);
        }
        let r = q
            .bind(id)
            .bind(owner)
            .execute(&self.pool)
            .await
            .map_err(|e| map_error(&e, "pages_build_jobs"))?;
        Ok(r.rows_affected() == 1)
    }
}

impl BuildQueue for MysqlBuildQueue {
    async fn enqueue(&self, request: BuildRequest, now: UnixMillis) -> Result<Enqueued, StorageError> {
        let err = |e: sqlx::Error| map_error(&e, "pages_build_jobs");
        let mut tx = self.pool.begin().await.map_err(err)?;
        if let Some(key) = &request.dedupe_key {
            let r = sqlx::query("INSERT IGNORE INTO pages_build_dedupe_keys (dedupe_key, created_at_ms) VALUES (?, ?)")
                .bind(key.as_bytes())
                .bind(now.0)
                .execute(&mut *tx)
                .await
                .map_err(|e| map_error(&e, "pages_build_dedupe_keys"))?;
            if r.rows_affected() == 0 {
                return Ok(Enqueued::Duplicate);
            }
        }
        // The site's waiting job (no lease) is replaced.
        sqlx::query("DELETE FROM pages_build_jobs WHERE page_id = ? AND lease_owner IS NULL")
            .bind(request.page_id)
            .execute(&mut *tx)
            .await
            .map_err(err)?;
        let r = sqlx::query(
            "INSERT INTO pages_build_jobs (page_id, repository_id, ref_name, commit_oid, pusher_id, attempts, due_at_ms) \
             VALUES (?, ?, ?, ?, ?, 0, ?)",
        )
        .bind(request.page_id)
        .bind(request.repo.get())
        .bind(request.ref_name.as_deref().map(str::as_bytes))
        .bind(request.commit.as_deref())
        .bind(request.pusher_id)
        .bind(now.0)
        .execute(&mut *tx)
        .await
        .map_err(err)?;
        tx.commit().await.map_err(err)?;
        Ok(Enqueued::Queued(r.last_insert_id()))
    }

    async fn claim(&self, owner: &str, now: UnixMillis, lease: Duration, limit: usize) -> Result<Vec<BuildJob>, StorageError> {
        let err = |e: sqlx::Error| map_error(&e, "pages_build_jobs");
        let mut tx = self.pool.begin().await.map_err(err)?;
        let rows = sqlx::query(
            "SELECT id, page_id, repository_id, ref_name, commit_oid, pusher_id, attempts, lease_owner, lease_until_ms, due_at_ms \
             FROM pages_build_jobs ORDER BY id FOR UPDATE",
        )
        .fetch_all(&mut *tx)
        .await
        .map_err(err)?;
        let live = |r: &MySqlRow| -> Result<bool, StorageError> {
            let until: Option<u64> = r.try_get("lease_until_ms").map_err(err)?;
            Ok(until.is_some_and(|u| u > now.0))
        };
        let mut busy = HashSet::new();
        for r in &rows {
            if live(r)? {
                busy.insert(r.try_get::<u64, _>("page_id").map_err(err)?);
            }
        }
        let until = now.0.saturating_add(lease.as_millis() as u64);
        let mut taken = HashSet::new();
        let mut out = Vec::new();
        for r in &rows {
            if out.len() >= limit {
                break;
            }
            let page: u64 = r.try_get("page_id").map_err(err)?;
            let due: u64 = r.try_get("due_at_ms").map_err(err)?;
            if due > now.0 || busy.contains(&page) || !taken.insert(page) {
                continue;
            }
            let job = Self::job(r)?;
            sqlx::query("UPDATE pages_build_jobs SET lease_owner = ?, lease_until_ms = ? WHERE id = ?")
                .bind(owner)
                .bind(until)
                .bind(job.id)
                .execute(&mut *tx)
                .await
                .map_err(err)?;
            out.push(job);
        }
        tx.commit().await.map_err(err)?;
        Ok(out)
    }

    async fn complete(&self, id: u64, owner: &str) -> Result<bool, StorageError> {
        self.owned_update("DELETE FROM pages_build_jobs WHERE id = ? AND lease_owner = ?", (None, None), id, owner).await
    }

    async fn retry(&self, id: u64, owner: &str, attempts: u32, due: UnixMillis) -> Result<bool, StorageError> {
        self.owned_update(
            "UPDATE pages_build_jobs SET lease_owner = NULL, lease_until_ms = NULL, attempts = ?, due_at_ms = ? \
             WHERE id = ? AND lease_owner = ?",
            (Some(attempts), Some(due.0)),
            id,
            owner,
        )
        .await
    }
}

/// Pages deployment statuses in MySQL.
#[derive(Clone)]
pub struct MysqlDeploymentStatuses {
    pool: MySqlPool,
}

impl MysqlDeploymentStatuses {
    /// The store.
    ///
    /// # Parameters:
    /// - `pool`: a pool on the database holding `pages_deployment_statuses`.
    ///
    /// # Returns
    /// The store.
    pub fn new(pool: MySqlPool) -> Self {
        Self { pool }
    }
}

impl DeploymentStatuses for MysqlDeploymentStatuses {
    async fn set(&self, repo: RepoId, id: &str, status: &str) -> Result<(), StorageError> {
        sqlx::query(
            "INSERT INTO pages_deployment_statuses (repository_id, deployment_id, status, in_progress, updated_at) \
             VALUES (?, ?, ?, ?, UTC_TIMESTAMP()) \
             ON DUPLICATE KEY UPDATE status = VALUES(status), in_progress = VALUES(in_progress), updated_at = UTC_TIMESTAMP()",
        )
        .bind(repo.get())
        .bind(id.as_bytes())
        .bind(status)
        .bind(DeploymentStatus::in_progress(status))
        .execute(&self.pool)
        .await
        .map_err(|e| map_error(&e, "pages_deployment_statuses"))?;
        Ok(())
    }

    async fn get(&self, repo: RepoId, id: &str) -> Result<Option<String>, StorageError> {
        sqlx::query_scalar("SELECT status FROM pages_deployment_statuses WHERE repository_id = ? AND deployment_id = ?")
            .bind(repo.get())
            .bind(id.as_bytes())
            .fetch_optional(&self.pool)
            .await
            .map_err(|e| map_error(&e, "pages_deployment_statuses"))
    }

    async fn clear(&self, repo: RepoId, id: &str) -> Result<(), StorageError> {
        sqlx::query("DELETE FROM pages_deployment_statuses WHERE repository_id = ? AND deployment_id = ?")
            .bind(repo.get())
            .bind(id.as_bytes())
            .execute(&self.pool)
            .await
            .map_err(|e| map_error(&e, "pages_deployment_statuses"))?;
        Ok(())
    }

    async fn in_progress(&self, repo: RepoId) -> Result<Option<String>, StorageError> {
        let id: Option<Vec<u8>> = sqlx::query_scalar(
            "SELECT deployment_id FROM pages_deployment_statuses WHERE repository_id = ? AND in_progress = 1 \
             ORDER BY deployment_id LIMIT 1",
        )
        .bind(repo.get())
        .fetch_optional(&self.pool)
        .await
        .map_err(|e| map_error(&e, "pages_deployment_statuses"))?;
        Ok(id.map(|v| String::from_utf8_lossy(&v).into_owned()))
    }
}
