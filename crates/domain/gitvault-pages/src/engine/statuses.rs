//! Deployment statuses, and the [`PagesDeployer`] port answered by this
//! engine instead of the legacy `pages-deployer` service.

use std::collections::HashMap;
use std::future::Future;
use std::sync::Mutex;

use gitvault_core::error::StorageError;
use gitvault_core::ids::RepoId;

use crate::ports::{DeployPayload, DeployerError, PagesDeployer};

/// The statuses of `deployment_status_list` the engine writes.
pub struct DeploymentStatus;

impl DeploymentStatus {
    /// Queued, not started.
    pub const QUEUED: &'static str = "deployment_queued";
    /// The build is running.
    pub const IN_PROGRESS: &'static str = "deployment_in_progress";
    /// Files are being stored.
    pub const SYNCHING: &'static str = "synching_files";
    /// The site is being switched to the new deployment.
    pub const UPDATING: &'static str = "updating_pages";
    /// The deployment is active.
    pub const COMPLETE: &'static str = "deployment_complete";
    /// Cancelled through the API.
    pub const CANCELLED: &'static str = crate::deployment::DEPLOYMENT_CANCELLED;
    /// What `get_status` answers for an unknown id.
    pub const NOT_FOUND: &'static str = "not_found";

    /// The failed form of a step.
    ///
    /// # Parameters:
    /// - `step`: the step that failed.
    ///
    /// # Returns
    /// `<step>_failed`.
    pub fn failed(step: &str) -> String {
        format!("{step}_failed")
    }

    /// Whether a status means the deployment is still running.
    ///
    /// # Parameters:
    /// - `status`: a status.
    ///
    /// # Returns
    /// `true` for the queued and in-progress steps.
    pub fn in_progress(status: &str) -> bool {
        [Self::QUEUED, Self::IN_PROGRESS, Self::SYNCHING, Self::UPDATING].contains(&status)
    }
}

/// Status per `(repository, deployment id)`. Legacy keeps these in the
/// deployer service; the deployment id is the commit, or the numeric
/// `pages_deployments` id with deployment id tracking.
pub trait DeploymentStatuses: Send + Sync {
    /// Sets a status.
    ///
    /// # Parameters:
    /// - `repo`: the repository.
    /// - `id`: the deployment id.
    /// - `status`: the status.
    ///
    /// # Errors
    /// On storage failures.
    fn set<'a>(&'a self, repo: RepoId, id: &'a str, status: &'a str) -> impl Future<Output = Result<(), StorageError>> + Send + 'a;

    /// Reads a status.
    ///
    /// # Parameters:
    /// - `repo`: the repository.
    /// - `id`: the deployment id.
    ///
    /// # Returns
    /// The status, or `None` when unknown.
    ///
    /// # Errors
    /// On storage failures.
    fn get<'a>(&'a self, repo: RepoId, id: &'a str) -> impl Future<Output = Result<Option<String>, StorageError>> + Send + 'a;

    /// Forgets a status.
    ///
    /// # Parameters:
    /// - `repo`: the repository.
    /// - `id`: the deployment id.
    ///
    /// # Errors
    /// On storage failures.
    fn clear<'a>(&'a self, repo: RepoId, id: &'a str) -> impl Future<Output = Result<(), StorageError>> + Send + 'a;

    /// A deployment of the repository still in progress.
    ///
    /// # Parameters:
    /// - `repo`: the repository.
    ///
    /// # Returns
    /// Its id, or `None`.
    ///
    /// # Errors
    /// On storage failures.
    fn in_progress(&self, repo: RepoId) -> impl Future<Output = Result<Option<String>, StorageError>> + Send + '_;
}

impl<T: DeploymentStatuses> DeploymentStatuses for std::sync::Arc<T> {
    fn set<'a>(&'a self, repo: RepoId, id: &'a str, status: &'a str) -> impl Future<Output = Result<(), StorageError>> + Send + 'a {
        (**self).set(repo, id, status)
    }
    fn get<'a>(&'a self, repo: RepoId, id: &'a str) -> impl Future<Output = Result<Option<String>, StorageError>> + Send + 'a {
        (**self).get(repo, id)
    }
    fn clear<'a>(&'a self, repo: RepoId, id: &'a str) -> impl Future<Output = Result<(), StorageError>> + Send + 'a {
        (**self).clear(repo, id)
    }
    fn in_progress(&self, repo: RepoId) -> impl Future<Output = Result<Option<String>, StorageError>> + Send + '_ {
        (**self).in_progress(repo)
    }
}

/// [`DeploymentStatuses`] in memory.
#[derive(Default)]
pub struct MemDeploymentStatuses {
    map: Mutex<HashMap<(u64, String), String>>,
}

impl MemDeploymentStatuses {
    fn running(&self, repo: RepoId) -> Option<String> {
        let map = self.map.lock().unwrap();
        let mut ids: Vec<&String> =
            map.iter().filter(|((r, _), s)| *r == repo.get() && DeploymentStatus::in_progress(s)).map(|((_, id), _)| id).collect();
        ids.sort();
        ids.first().map(|s| (*s).clone())
    }
}

impl DeploymentStatuses for MemDeploymentStatuses {
    fn set<'a>(&'a self, repo: RepoId, id: &'a str, status: &'a str) -> impl Future<Output = Result<(), StorageError>> + Send + 'a {
        self.map.lock().unwrap().insert((repo.get(), id.to_owned()), status.to_owned());
        std::future::ready(Ok(()))
    }
    fn get<'a>(&'a self, repo: RepoId, id: &'a str) -> impl Future<Output = Result<Option<String>, StorageError>> + Send + 'a {
        std::future::ready(Ok(self.map.lock().unwrap().get(&(repo.get(), id.to_owned())).cloned()))
    }
    fn clear<'a>(&'a self, repo: RepoId, id: &'a str) -> impl Future<Output = Result<(), StorageError>> + Send + 'a {
        self.map.lock().unwrap().remove(&(repo.get(), id.to_owned()));
        std::future::ready(Ok(()))
    }
    fn in_progress(&self, repo: RepoId) -> impl Future<Output = Result<Option<String>, StorageError>> + Send + '_ {
        std::future::ready(Ok(self.running(repo)))
    }
}

/// [`PagesDeployer`] over [`DeploymentStatuses`]: the status routes read
/// and cancel what the build worker records. Artifact deployments (the
/// workflow build type, through Actions) are refused until an Actions
/// artifact store exists: `validate_url` answers `false` and `enqueue`
/// fails.
pub struct EngineDeployer<D> {
    pub statuses: D,
}

impl<D: DeploymentStatuses> EngineDeployer<D> {
    fn err(e: StorageError) -> DeployerError {
        DeployerError(format!("{e:?}"))
    }

    async fn request(&self, id: &str, repo: RepoId) -> Result<String, DeployerError> {
        Ok(self.statuses.in_progress(repo).await.map_err(Self::err)?.unwrap_or_else(|| id.to_owned()))
    }

    async fn status(&self, id: &str, repo: RepoId) -> Result<String, DeployerError> {
        Ok(self.statuses.get(repo, id).await.map_err(Self::err)?.unwrap_or_else(|| DeploymentStatus::NOT_FOUND.into()))
    }
}

impl<D: DeploymentStatuses> PagesDeployer for EngineDeployer<D> {
    fn validate_url<'a>(&'a self, _url: &'a str, _repo: RepoId) -> impl Future<Output = Result<bool, DeployerError>> + Send + 'a {
        std::future::ready(Ok(false))
    }
    fn request_deployment<'a>(
        &'a self,
        deployment_id: &'a str,
        repo: RepoId,
        _ref_name: &'a str,
    ) -> impl Future<Output = Result<String, DeployerError>> + Send + 'a {
        self.request(deployment_id, repo)
    }
    async fn update_status(&self, deployment_id: &str, repo: RepoId, status: &str) -> Result<(), DeployerError> {
        self.statuses.set(repo, deployment_id, status).await.map_err(Self::err)
    }
    fn get_status<'a>(
        &'a self,
        deployment_id: &'a str,
        repo: RepoId,
        _owner_id: u64,
    ) -> impl Future<Output = Result<String, DeployerError>> + Send + 'a {
        self.status(deployment_id, repo)
    }
    async fn clear_status(&self, deployment_id: &str, repo: RepoId) -> Result<(), DeployerError> {
        self.statuses.clear(repo, deployment_id).await.map_err(Self::err)
    }
    fn enqueue(&self, _payload: DeployPayload) -> impl Future<Output = Result<(), DeployerError>> + Send + '_ {
        std::future::ready(Err(DeployerError("artifact deployments need the Actions artifact store".into())))
    }
}
