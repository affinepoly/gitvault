//! In-memory adapters for tests: `Mutex`-guarded vectors, ids from a counter.

use std::future::{ready, Future};
use std::sync::Mutex;

use gitvault_core::{Oid, RepoId, StorageError};

use crate::check::{CheckRun, CheckSuite};
use crate::deployment::{Deployment, DeploymentStatus};
use crate::ports::{CheckStore, DeploymentStore, StatusStore};
use crate::status::{current_by_context, CommitStatus, ValidStatus};

#[derive(Default)]
pub struct MemStatuses {
    rows: Mutex<Vec<CommitStatus>>,
}

impl MemStatuses {
    pub fn all(&self) -> Vec<CommitStatus> {
        self.rows.lock().unwrap().clone()
    }
}

impl StatusStore for MemStatuses {
    fn count_per_sha_and_context<'a>(
        &'a self,
        repo: RepoId,
        sha: &'a Oid,
        context: &'a str,
    ) -> impl Future<Output = Result<u64, StorageError>> + Send + 'a {
        let rows = self.rows.lock().unwrap();
        let n = rows.iter().filter(|s| s.repo == repo && &s.sha == sha && s.context == context).count();
        ready(Ok(n as u64))
    }

    fn count_per_sha<'a>(&'a self, repo: RepoId, sha: &'a Oid) -> impl Future<Output = Result<u64, StorageError>> + Send + 'a {
        let n = self.rows.lock().unwrap().iter().filter(|s| s.repo == repo && &s.sha == sha).count();
        ready(Ok(n as u64))
    }

    fn insert<'a>(&'a self, v: &'a ValidStatus, now: u64) -> impl Future<Output = Result<CommitStatus, StorageError>> + Send + 'a {
        let mut rows = self.rows.lock().unwrap();
        let s = CommitStatus {
            id: rows.len() as u64 + 1,
            repo: v.repo,
            sha: v.sha.clone(),
            context: v.context.clone(),
            state: v.state,
            description: v.description.clone(),
            target_url: v.target_url.clone(),
            creator_id: v.creator_id,
            integration_id: v.integration_id,
            created_at: now,
        };
        rows.push(s.clone());
        ready(Ok(s))
    }

    fn current_for_shas<'a>(
        &'a self,
        repo: RepoId,
        shas: &'a [Oid],
        contexts: Option<&'a [String]>,
    ) -> impl Future<Output = Result<Vec<CommitStatus>, StorageError>> + Send + 'a {
        let rows = self.rows.lock().unwrap();
        let matching = rows
            .iter()
            .filter(|s| s.repo == repo && shas.contains(&s.sha))
            .filter(|s| contexts.is_none_or(|c| c.contains(&s.context)));
        ready(Ok(current_by_context(matching)))
    }
}

#[derive(Default)]
pub struct MemChecks {
    suites: Mutex<Vec<CheckSuite>>,
    runs: Mutex<Vec<CheckRun>>,
}

impl CheckStore for MemChecks {
    fn suites_for_shas<'a>(
        &'a self,
        repo: RepoId,
        shas: &'a [Oid],
    ) -> impl Future<Output = Result<Vec<CheckSuite>, StorageError>> + Send + 'a {
        let v = self.suites.lock().unwrap().iter().filter(|s| s.repo == repo && shas.contains(&s.head_sha)).cloned().collect();
        ready(Ok(v))
    }

    fn suite<'a>(&'a self, repo: RepoId, id: u64) -> impl Future<Output = Result<Option<CheckSuite>, StorageError>> + Send + 'a {
        ready(Ok(self.suites.lock().unwrap().iter().find(|s| s.repo == repo && s.id == id).cloned()))
    }

    fn runs_for_suites<'a>(
        &'a self,
        repo: RepoId,
        suite_ids: &'a [u64],
    ) -> impl Future<Output = Result<Vec<CheckRun>, StorageError>> + Send + 'a {
        let v = self
            .runs
            .lock()
            .unwrap()
            .iter()
            .filter(|r| r.repo == repo && suite_ids.contains(&r.check_suite_id))
            .cloned()
            .collect();
        ready(Ok(v))
    }

    fn save_suite<'a>(&'a self, suite: &'a CheckSuite) -> impl Future<Output = Result<CheckSuite, StorageError>> + Send + 'a {
        ready(Ok(upsert(&mut self.suites.lock().unwrap(), suite.clone(), |s| &mut s.id)))
    }

    fn save_run<'a>(&'a self, run: &'a CheckRun) -> impl Future<Output = Result<CheckRun, StorageError>> + Send + 'a {
        ready(Ok(upsert(&mut self.runs.lock().unwrap(), run.clone(), |r| &mut r.id)))
    }
}

fn upsert<T: Clone>(rows: &mut Vec<T>, mut item: T, id: fn(&mut T) -> &mut u64) -> T {
    if *id(&mut item) == 0 {
        *id(&mut item) = rows.len() as u64 + 1;
        rows.push(item.clone());
    } else {
        let want = *id(&mut item);
        match rows.iter_mut().position(|r| *id(r) == want) {
            Some(i) => rows[i] = item.clone(),
            None => rows.push(item.clone()),
        }
    }
    item
}

#[derive(Default)]
pub struct MemDeployments {
    deployments: Mutex<Vec<Deployment>>,
    statuses: Mutex<Vec<DeploymentStatus>>,
}

impl MemDeployments {
    pub fn all_statuses(&self) -> Vec<DeploymentStatus> {
        self.statuses.lock().unwrap().clone()
    }
}

impl DeploymentStore for MemDeployments {
    fn deployment<'a>(&'a self, repo: RepoId, id: u64) -> impl Future<Output = Result<Option<Deployment>, StorageError>> + Send + 'a {
        ready(Ok(self.deployments.lock().unwrap().iter().find(|d| d.repo == repo && d.id == id).cloned()))
    }

    fn statuses<'a>(
        &'a self,
        repo: RepoId,
        deployment_id: u64,
    ) -> impl Future<Output = Result<Vec<DeploymentStatus>, StorageError>> + Send + 'a {
        let mut v: Vec<_> = self
            .statuses
            .lock()
            .unwrap()
            .iter()
            .filter(|s| s.repo == repo && s.deployment_id == deployment_id)
            .cloned()
            .collect();
        v.sort_by_key(|s| std::cmp::Reverse(s.id));
        ready(Ok(v))
    }

    fn save_deployment<'a>(&'a self, d: &'a Deployment) -> impl Future<Output = Result<Deployment, StorageError>> + Send + 'a {
        ready(Ok(upsert(&mut self.deployments.lock().unwrap(), d.clone(), |d| &mut d.id)))
    }

    fn insert_status<'a>(
        &'a self,
        s: &'a DeploymentStatus,
    ) -> impl Future<Output = Result<DeploymentStatus, StorageError>> + Send + 'a {
        let mut s = s.clone();
        s.id = 0;
        ready(Ok(upsert(&mut self.statuses.lock().unwrap(), s, |s| &mut s.id)))
    }

    fn with_latest_in_environment<'a>(
        &'a self,
        repo: RepoId,
        environment: Option<&'a str>,
    ) -> impl Future<Output = Result<Vec<(Deployment, DeploymentStatus)>, StorageError>> + Send + 'a {
        let deployments = self.deployments.lock().unwrap();
        let statuses = self.statuses.lock().unwrap();
        let mut v: Vec<_> = deployments
            .iter()
            .filter(|d| d.repo == repo && d.latest_environment.as_deref() == environment)
            .filter_map(|d| {
                let latest = statuses.iter().find(|s| Some(s.id) == d.latest_deployment_status_id)?;
                Some((d.clone(), latest.clone()))
            })
            .collect();
        v.sort_by(|a, b| b.0.created_at.cmp(&a.0.created_at).then(b.0.id.cmp(&a.0.id)));
        ready(Ok(v))
    }
}
