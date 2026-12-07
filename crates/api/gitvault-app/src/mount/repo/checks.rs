//! `gitvault-api-checks`: commit statuses, check runs and suites,
//! deployments.
//!
//! `routes()` is merged; `commits/{ref}/check-runs` and
//! `commits/{ref}/check-suites` are dispatched from `crate::routes`'s commit
//! splat through [`super::commit_checks`] (`commit_routes()` is not
//! mounted: get-commit owns that path).
//!
//! The stores are in memory, or in MySQL when persistence has a pool
//! ([`Stores::mysql`]): `statuses`, `check_suites` and `check_runs`
//! (`schemas/repositories_actions_checks`), `deployments` and
//! `deployment_statuses` (`schemas/issues_pull_requests`).

use std::future::Future;

use serde_json::Value;

use gitvault_api_checks::memory::{IndexedChecks, IndexedDeployments};
use gitvault_api_checks::ChecksBackend;
use gitvault_checks::check::{CheckRun, CheckSuite};
use gitvault_checks::deployment::{Deployment, DeploymentStatus};
use gitvault_checks::memory::MemStatuses;
use gitvault_checks::ports::{CheckStore, DeploymentStore, StatusStore};
use gitvault_checks::status::{CommitStatus, ValidStatus};
use gitvault_core::{Oid, RepoId, StorageError};
use gitvault_store_mysql::checks::{MysqlCheckStore, MysqlDeploymentStore, MysqlStatusStore};
use sqlx::MySqlPool;

use crate::state::{Full, Git};

/// Commit statuses.
pub enum AppStatuses {
    Memory(MemStatuses),
    Mysql(MysqlStatusStore),
}

/// Check suites and runs.
pub enum AppChecks {
    Memory(IndexedChecks),
    Mysql(MysqlCheckStore),
}

/// Deployments and their statuses.
pub enum AppDeployments {
    Memory(IndexedDeployments),
    Mysql(MysqlDeploymentStore),
}

pub struct Stores {
    pub statuses: AppStatuses,
    pub checks: AppChecks,
    pub deployments: AppDeployments,
}

impl Default for Stores {
    fn default() -> Self {
        Self {
            statuses: AppStatuses::Memory(MemStatuses::default()),
            checks: AppChecks::Memory(IndexedChecks::default()),
            deployments: AppDeployments::Memory(IndexedDeployments::default()),
        }
    }
}

impl Stores {
    /// The stores on MySQL.
    ///
    /// # Parameters:
    /// - `pool`: the pool holding the checks and deployments tables.
    ///
    /// # Returns
    /// The stores.
    pub fn mysql(pool: &MySqlPool) -> Self {
        Self {
            statuses: AppStatuses::Mysql(MysqlStatusStore::new(pool.clone())),
            checks: AppChecks::Mysql(MysqlCheckStore::new(pool.clone())),
            deployments: AppDeployments::Mysql(MysqlDeploymentStore::new(pool.clone())),
        }
    }
}

impl AppStatuses {
    /// Every status of a sha, newest first.
    ///
    /// # Parameters:
    /// - `repo`: the repository.
    /// - `sha`: the commit.
    ///
    /// # Returns
    /// The statuses, highest id first.
    ///
    /// # Errors
    /// The store's storage error.
    pub async fn for_sha(&self, repo: RepoId, sha: &Oid) -> Result<Vec<CommitStatus>, StorageError> {
        match self {
            Self::Memory(m) => {
                let mut v: Vec<_> = m.all().into_iter().filter(|s| s.repo == repo && &s.sha == sha).collect();
                v.sort_by_key(|x| std::cmp::Reverse(x.id));
                Ok(v)
            }
            Self::Mysql(s) => s.for_sha(repo, sha).await,
        }
    }
}

impl StatusStore for AppStatuses {
    async fn count_per_sha_and_context<'a>(&'a self, repo: RepoId, sha: &'a Oid, context: &'a str) -> Result<u64, StorageError> {
        match self {
            Self::Memory(m) => m.count_per_sha_and_context(repo, sha, context).await,
            Self::Mysql(s) => s.count_per_sha_and_context(repo, sha, context).await,
        }
    }

    async fn count_per_sha<'a>(&'a self, repo: RepoId, sha: &'a Oid) -> Result<u64, StorageError> {
        match self {
            Self::Memory(m) => m.count_per_sha(repo, sha).await,
            Self::Mysql(s) => s.count_per_sha(repo, sha).await,
        }
    }

    async fn insert<'a>(&'a self, status: &'a ValidStatus, now: u64) -> Result<CommitStatus, StorageError> {
        match self {
            Self::Memory(m) => m.insert(status, now).await,
            Self::Mysql(s) => s.insert(status, now).await,
        }
    }

    async fn current_for_shas<'a>(
        &'a self,
        repo: RepoId,
        shas: &'a [Oid],
        contexts: Option<&'a [String]>,
    ) -> Result<Vec<CommitStatus>, StorageError> {
        match self {
            Self::Memory(m) => m.current_for_shas(repo, shas, contexts).await,
            Self::Mysql(s) => s.current_for_shas(repo, shas, contexts).await,
        }
    }
}

impl AppChecks {
    /// One check run by id.
    ///
    /// # Parameters:
    /// - `repo`: the repository.
    /// - `id`: the run.
    ///
    /// # Returns
    /// The run, or `None`.
    ///
    /// # Errors
    /// The store's storage error.
    pub async fn run(&self, repo: RepoId, id: u64) -> Result<Option<CheckRun>, StorageError> {
        match self {
            Self::Memory(m) => m.run(repo, id).await,
            Self::Mysql(s) => s.run(repo, id).await,
        }
    }
}

impl CheckStore for AppChecks {
    async fn suites_for_shas<'a>(&'a self, repo: RepoId, shas: &'a [Oid]) -> Result<Vec<CheckSuite>, StorageError> {
        match self {
            Self::Memory(m) => m.suites_for_shas(repo, shas).await,
            Self::Mysql(s) => s.suites_for_shas(repo, shas).await,
        }
    }

    async fn suite(&self, repo: RepoId, id: u64) -> Result<Option<CheckSuite>, StorageError> {
        match self {
            Self::Memory(m) => m.suite(repo, id).await,
            Self::Mysql(s) => s.suite(repo, id).await,
        }
    }

    async fn runs_for_suites<'a>(&'a self, repo: RepoId, suite_ids: &'a [u64]) -> Result<Vec<CheckRun>, StorageError> {
        match self {
            Self::Memory(m) => m.runs_for_suites(repo, suite_ids).await,
            Self::Mysql(s) => s.runs_for_suites(repo, suite_ids).await,
        }
    }

    async fn save_suite<'a>(&'a self, suite: &'a CheckSuite) -> Result<CheckSuite, StorageError> {
        match self {
            Self::Memory(m) => m.save_suite(suite).await,
            Self::Mysql(s) => s.save_suite(suite).await,
        }
    }

    async fn save_run<'a>(&'a self, run: &'a CheckRun) -> Result<CheckRun, StorageError> {
        match self {
            Self::Memory(m) => m.save_run(run).await,
            Self::Mysql(s) => s.save_run(run).await,
        }
    }
}

impl AppDeployments {
    /// `repo.deployments`, newest first.
    ///
    /// # Parameters:
    /// - `repo`: the repository.
    ///
    /// # Returns
    /// The deployments.
    ///
    /// # Errors
    /// The store's storage error.
    pub async fn list(&self, repo: RepoId) -> Result<Vec<Deployment>, StorageError> {
        match self {
            Self::Memory(m) => m.list(repo).await,
            Self::Mysql(s) => s.list(repo).await,
        }
    }

    /// `deployment.destroy!`.
    ///
    /// # Parameters:
    /// - `repo`: the repository.
    /// - `id`: the deployment.
    ///
    /// # Errors
    /// The store's storage error.
    pub async fn delete(&self, repo: RepoId, id: u64) -> Result<(), StorageError> {
        match self {
            Self::Memory(m) => {
                m.delete(repo, id);
                Ok(())
            }
            Self::Mysql(s) => s.delete(repo, id).await.map(|_| ()),
        }
    }
}

impl DeploymentStore for AppDeployments {
    async fn deployment(&self, repo: RepoId, id: u64) -> Result<Option<Deployment>, StorageError> {
        match self {
            Self::Memory(m) => m.deployment(repo, id).await,
            Self::Mysql(s) => s.deployment(repo, id).await,
        }
    }

    async fn statuses(&self, repo: RepoId, deployment_id: u64) -> Result<Vec<DeploymentStatus>, StorageError> {
        match self {
            Self::Memory(m) => m.statuses(repo, deployment_id).await,
            Self::Mysql(s) => s.statuses(repo, deployment_id).await,
        }
    }

    async fn save_deployment<'a>(&'a self, d: &'a Deployment) -> Result<Deployment, StorageError> {
        match self {
            Self::Memory(m) => m.save_deployment(d).await,
            Self::Mysql(s) => s.save_deployment(d).await,
        }
    }

    async fn insert_status<'a>(&'a self, st: &'a DeploymentStatus) -> Result<DeploymentStatus, StorageError> {
        match self {
            Self::Memory(m) => m.insert_status(st).await,
            Self::Mysql(s) => s.insert_status(st).await,
        }
    }

    async fn with_latest_in_environment<'a>(
        &'a self,
        repo: RepoId,
        environment: Option<&'a str>,
    ) -> Result<Vec<(Deployment, DeploymentStatus)>, StorageError> {
        match self {
            Self::Memory(m) => m.with_latest_in_environment(repo, environment).await,
            Self::Mysql(s) => s.with_latest_in_environment(repo, environment).await,
        }
    }
}

impl ChecksBackend for Full {
    type Statuses = AppStatuses;
    type Checks = AppChecks;
    type Deployments = AppDeployments;
    type Commits = Git;

    fn statuses(&self) -> &AppStatuses {
        &self.repo.checks.statuses
    }
    fn checks(&self) -> &AppChecks {
        &self.repo.checks.checks
    }
    fn deployments(&self) -> &AppDeployments {
        &self.repo.checks.deployments
    }
    fn commits(&self) -> &Git {
        &self.core.git
    }
    fn now(&self) -> u64 {
        Full::now(self).max(0) as u64
    }

    fn statuses_for_sha<'a>(
        &'a self,
        repo: RepoId,
        sha: &'a Oid,
    ) -> impl Future<Output = Result<Vec<CommitStatus>, StorageError>> + Send + 'a {
        self.repo.checks.statuses.for_sha(repo, sha)
    }

    async fn check_run(&self, repo: RepoId, id: u64) -> Result<Option<CheckRun>, StorageError> {
        self.repo.checks.checks.run(repo, id).await
    }

    async fn list_deployments(&self, repo: RepoId) -> Result<Vec<Deployment>, StorageError> {
        self.repo.checks.deployments.list(repo).await
    }

    fn delete_deployment(&self, repo: RepoId, id: u64) -> impl Future<Output = Result<(), StorageError>> + Send + '_ {
        self.repo.checks.deployments.delete(repo, id)
    }

    /// No installation store is mounted yet: installation callers have no
    /// app, so app-only writes (check runs) deny.
    fn installation_app_id(&self, _installation_id: u64) -> Option<u64> {
        None
    }

    fn is_public(&self, repo: RepoId) -> bool {
        super::repo_is_public(self, repo)
    }

    fn user_json(&self, user_id: u64) -> Value {
        crate::mount::people::simple_user_json(self, user_id)
    }

    fn web_base(&self) -> String {
        self.core.config.web_base.clone()
    }
}
