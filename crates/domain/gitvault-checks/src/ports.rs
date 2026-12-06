//! Storage ports. Adapters (MySQL) implement these; tests use `memory`.
//! Every method returns `impl Future + Send` (fundamental 05).

use std::future::Future;

use gitvault_core::{Oid, RepoId, StorageError};

use crate::check::{CheckRun, CheckSuite};
use crate::deployment::{Deployment, DeploymentStatus};
use crate::status::{CommitStatus, ValidStatus};

pub trait StatusStore {
    /// `Statuses::Service.count_per_sha_and_context` (service.rb:32).
    fn count_per_sha_and_context<'a>(
        &'a self,
        repo: RepoId,
        sha: &'a Oid,
        context: &'a str,
    ) -> impl Future<Output = Result<u64, StorageError>> + Send + 'a;

    /// `Statuses::Service.count_per_sha` (service.rb:56).
    fn count_per_sha<'a>(&'a self, repo: RepoId, sha: &'a Oid) -> impl Future<Output = Result<u64, StorageError>> + Send + 'a;

    /// Inserts a status, assigning the next id.
    fn insert<'a>(&'a self, status: &'a ValidStatus, now: u64) -> impl Future<Output = Result<CommitStatus, StorageError>> + Send + 'a;

    /// Current status per (sha, context) for these shas, optionally only these
    /// contexts, in id order (domain.rb:63, 186).
    fn current_for_shas<'a>(
        &'a self,
        repo: RepoId,
        shas: &'a [Oid],
        contexts: Option<&'a [String]>,
    ) -> impl Future<Output = Result<Vec<CommitStatus>, StorageError>> + Send + 'a;
}

pub trait CheckStore {
    fn suites_for_shas<'a>(
        &'a self,
        repo: RepoId,
        shas: &'a [Oid],
    ) -> impl Future<Output = Result<Vec<CheckSuite>, StorageError>> + Send + 'a;

    fn suite<'a>(&'a self, repo: RepoId, id: u64) -> impl Future<Output = Result<Option<CheckSuite>, StorageError>> + Send + 'a;

    fn runs_for_suites<'a>(
        &'a self,
        repo: RepoId,
        suite_ids: &'a [u64],
    ) -> impl Future<Output = Result<Vec<CheckRun>, StorageError>> + Send + 'a;

    /// Inserts (id 0) or updates a suite; returns it with its id.
    fn save_suite<'a>(&'a self, suite: &'a CheckSuite) -> impl Future<Output = Result<CheckSuite, StorageError>> + Send + 'a;

    /// Inserts (id 0) or updates a run; returns it with its id.
    fn save_run<'a>(&'a self, run: &'a CheckRun) -> impl Future<Output = Result<CheckRun, StorageError>> + Send + 'a;
}

pub trait DeploymentStore {
    fn deployment<'a>(&'a self, repo: RepoId, id: u64) -> impl Future<Output = Result<Option<Deployment>, StorageError>> + Send + 'a;

    /// Statuses newest first (`has_many :statuses, -> { order("id DESC") }`).
    fn statuses<'a>(
        &'a self,
        repo: RepoId,
        deployment_id: u64,
    ) -> impl Future<Output = Result<Vec<DeploymentStatus>, StorageError>> + Send + 'a;

    /// Inserts (id 0) or updates a deployment.
    fn save_deployment<'a>(&'a self, d: &'a Deployment) -> impl Future<Output = Result<Deployment, StorageError>> + Send + 'a;

    /// Inserts a status, assigning the next id.
    fn insert_status<'a>(
        &'a self,
        s: &'a DeploymentStatus,
    ) -> impl Future<Output = Result<DeploymentStatus, StorageError>> + Send + 'a;

    /// Deployments in `repo` whose `latest_environment` is `environment`, newest
    /// first, each with its latest status. Auto-inactive filters the rest.
    fn with_latest_in_environment<'a>(
        &'a self,
        repo: RepoId,
        environment: Option<&'a str>,
    ) -> impl Future<Output = Result<Vec<(Deployment, DeploymentStatus)>, StorageError>> + Send + 'a;
}
