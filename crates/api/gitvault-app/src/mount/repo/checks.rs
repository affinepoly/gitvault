//! `gitvault-api-checks`: commit statuses, check runs and suites,
//! deployments.
//!
//! `routes()` is merged; `commits/{ref}/check-runs` and
//! `commits/{ref}/check-suites` are dispatched from `crate::routes`'s commit
//! splat through [`super::commit_checks`] (`commit_routes()` is not
//! mounted: get-commit owns that path).

use std::future::{ready, Future};

use serde_json::Value;

use gitvault_api_checks::memory::{IndexedChecks, IndexedDeployments};
use gitvault_api_checks::ChecksBackend;
use gitvault_api_checks::gitvault_checks::check::CheckRun;
use gitvault_api_checks::gitvault_checks::deployment::Deployment;
use gitvault_api_checks::gitvault_checks::memory::MemStatuses;
use gitvault_api_checks::gitvault_checks::status::CommitStatus;
use gitvault_core::{Oid, RepoId, StorageError};

use crate::state::{Full, Git};

#[derive(Default)]
pub struct Stores {
    pub statuses: MemStatuses,
    pub checks: IndexedChecks,
    pub deployments: IndexedDeployments,
}

impl ChecksBackend for Full {
    type Statuses = MemStatuses;
    type Checks = IndexedChecks;
    type Deployments = IndexedDeployments;
    type Commits = Git;

    fn statuses(&self) -> &MemStatuses {
        &self.repo.checks.statuses
    }
    fn checks(&self) -> &IndexedChecks {
        &self.repo.checks.checks
    }
    fn deployments(&self) -> &IndexedDeployments {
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
        let mut v: Vec<_> =
            self.repo.checks.statuses.all().into_iter().filter(|s| s.repo == repo && &s.sha == sha).collect();
        v.sort_by_key(|x| std::cmp::Reverse(x.id));
        ready(Ok(v))
    }

    async fn check_run(&self, repo: RepoId, id: u64) -> Result<Option<CheckRun>, StorageError> {
        self.repo.checks.checks.run(repo, id).await
    }

    async fn list_deployments(&self, repo: RepoId) -> Result<Vec<Deployment>, StorageError> {
        self.repo.checks.deployments.list(repo).await
    }

    fn delete_deployment(&self, repo: RepoId, id: u64) -> impl Future<Output = Result<(), StorageError>> + Send + '_ {
        self.repo.checks.deployments.delete(repo, id);
        ready(Ok(()))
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
