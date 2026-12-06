//! In-memory `ChecksBackend` for tests: the `gitvault-checks` memory stores,
//! with indexes for the reads those stores do not offer (a run by id,
//! listing and deleting deployments), and a table-driven commit resolver.

use std::collections::{HashMap, HashSet};
use std::future::{ready, Future};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use serde_json::Value;

use gitvault_api::{ApiConfig, Backend};
use gitvault_checks::check::{CheckRun, CheckSuite};
use gitvault_checks::deployment::{Deployment, DeploymentStatus};
use gitvault_checks::memory::{MemChecks, MemDeployments, MemStatuses};
use gitvault_checks::ports::{CheckStore, DeploymentStore};
use gitvault_checks::status::CommitStatus;
use gitvault_core::ports::RepoInfo;
use gitvault_core::{GitError, Oid, RepoId, StorageError};
use gitvault_git::compare::{CommitSummary, CompareReader, FileChange};

use crate::ChecksBackend;

/// `MemChecks` plus a run id -> suite id index.
#[derive(Default)]
pub struct IndexedChecks {
    pub inner: MemChecks,
    run_suite: Mutex<HashMap<(RepoId, u64), u64>>,
}

impl IndexedChecks {
    /// `Checks.domain.check_runs.for_id(id, repository_id:)`.
    pub async fn run(&self, repo: RepoId, id: u64) -> Result<Option<CheckRun>, StorageError> {
        let suite = self.run_suite.lock().unwrap().get(&(repo, id)).copied();
        let Some(suite) = suite else { return Ok(None) };
        Ok(self.inner.runs_for_suites(repo, &[suite]).await?.into_iter().find(|r| r.id == id))
    }
}

impl CheckStore for IndexedChecks {
    fn suites_for_shas<'a>(
        &'a self,
        repo: RepoId,
        shas: &'a [Oid],
    ) -> impl Future<Output = Result<Vec<CheckSuite>, StorageError>> + Send + 'a {
        self.inner.suites_for_shas(repo, shas)
    }

    fn suite<'a>(&'a self, repo: RepoId, id: u64) -> impl Future<Output = Result<Option<CheckSuite>, StorageError>> + Send + 'a {
        self.inner.suite(repo, id)
    }

    fn runs_for_suites<'a>(
        &'a self,
        repo: RepoId,
        suite_ids: &'a [u64],
    ) -> impl Future<Output = Result<Vec<CheckRun>, StorageError>> + Send + 'a {
        self.inner.runs_for_suites(repo, suite_ids)
    }

    fn save_suite<'a>(&'a self, suite: &'a CheckSuite) -> impl Future<Output = Result<CheckSuite, StorageError>> + Send + 'a {
        self.inner.save_suite(suite)
    }

    async fn save_run(&self, run: &CheckRun) -> Result<CheckRun, StorageError> {
        let saved = self.inner.save_run(run).await?;
        self.run_suite.lock().unwrap().insert((saved.repo, saved.id), saved.check_suite_id);
        Ok(saved)
    }
}

/// `MemDeployments` plus a per-repository id list and deletions.
#[derive(Default)]
pub struct IndexedDeployments {
    pub inner: MemDeployments,
    ids: Mutex<Vec<(RepoId, u64)>>,
    deleted: Mutex<HashSet<(RepoId, u64)>>,
}

impl IndexedDeployments {
    /// `repo.deployments`, newest first.
    pub async fn list(&self, repo: RepoId) -> Result<Vec<Deployment>, StorageError> {
        let ids: Vec<u64> = self.ids.lock().unwrap().iter().filter(|(r, _)| *r == repo).map(|(_, i)| *i).collect();
        let mut out = Vec::new();
        for id in ids {
            if let Some(d) = self.deployment(repo, id).await? {
                out.push(d);
            }
        }
        out.sort_by_key(|x| std::cmp::Reverse(x.id));
        Ok(out)
    }

    /// `deployment.destroy!`.
    pub fn delete(&self, repo: RepoId, id: u64) {
        self.deleted.lock().unwrap().insert((repo, id));
    }
}

impl DeploymentStore for IndexedDeployments {
    async fn deployment(&self, repo: RepoId, id: u64) -> Result<Option<Deployment>, StorageError> {
        if self.deleted.lock().unwrap().contains(&(repo, id)) {
            return Ok(None);
        }
        self.inner.deployment(repo, id).await
    }

    fn statuses<'a>(
        &'a self,
        repo: RepoId,
        deployment_id: u64,
    ) -> impl Future<Output = Result<Vec<DeploymentStatus>, StorageError>> + Send + 'a {
        self.inner.statuses(repo, deployment_id)
    }

    async fn save_deployment(&self, d: &Deployment) -> Result<Deployment, StorageError> {
        let saved = self.inner.save_deployment(d).await?;
        let mut ids = self.ids.lock().unwrap();
        if !ids.contains(&(saved.repo, saved.id)) {
            ids.push((saved.repo, saved.id));
        }
        Ok(saved)
    }

    fn insert_status<'a>(
        &'a self,
        s: &'a DeploymentStatus,
    ) -> impl Future<Output = Result<DeploymentStatus, StorageError>> + Send + 'a {
        self.inner.insert_status(s)
    }

    async fn with_latest_in_environment(
        &self,
        repo: RepoId,
        environment: Option<&str>,
    ) -> Result<Vec<(Deployment, DeploymentStatus)>, StorageError> {
        let mut v = self.inner.with_latest_in_environment(repo, environment).await?;
        let deleted = self.deleted.lock().unwrap().clone();
        v.retain(|(d, _)| !deleted.contains(&(repo, d.id)));
        Ok(v)
    }
}

/// Revisions per repository, and commit summaries.
#[derive(Default)]
pub struct MemCommits {
    revs: Mutex<HashMap<(RepoId, String), Oid>>,
    summaries: Mutex<HashMap<(RepoId, Oid), CommitSummary>>,
}

impl MemCommits {
    /// Makes `rev` (a branch, tag or sha) resolve to `oid`. The full oid
    /// always resolves once registered.
    pub fn insert(&self, repo: RepoId, rev: &str, oid: &Oid) {
        let mut revs = self.revs.lock().unwrap();
        revs.insert((repo, rev.to_owned()), oid.clone());
        revs.insert((repo, oid.as_str().to_owned()), oid.clone());
    }

    pub fn insert_summary(&self, repo: RepoId, summary: CommitSummary) {
        self.insert(repo, summary.oid.as_str(), &summary.oid.clone());
        self.summaries.lock().unwrap().insert((repo, summary.oid.clone()), summary);
    }
}

impl CompareReader for MemCommits {
    fn resolve_commit<'a>(&'a self, repo: RepoId, rev: &'a str) -> impl Future<Output = Result<Option<Oid>, GitError>> + Send + 'a {
        ready(Ok(self.revs.lock().unwrap().get(&(repo, rev.to_owned())).cloned()))
    }

    fn merge_base<'a>(&'a self, _: RepoId, _: &'a Oid, _: &'a Oid) -> impl Future<Output = Result<Option<Oid>, GitError>> + Send + 'a {
        ready(Ok(None))
    }

    fn ahead_behind<'a>(&'a self, _: RepoId, _: &'a Oid, _: &'a Oid) -> impl Future<Output = Result<(u64, u64), GitError>> + Send + 'a {
        ready(Ok((0, 0)))
    }

    fn rev_list<'a>(&'a self, _: RepoId, _: &'a Oid, _: &'a Oid) -> impl Future<Output = Result<Vec<Oid>, GitError>> + Send + 'a {
        ready(Ok(Vec::new()))
    }

    fn commit_summaries<'a>(
        &'a self,
        repo: RepoId,
        oids: &'a [Oid],
    ) -> impl Future<Output = Result<Vec<CommitSummary>, GitError>> + Send + 'a {
        let s = self.summaries.lock().unwrap();
        ready(Ok(oids.iter().filter_map(|o| s.get(&(repo, o.clone())).cloned()).collect()))
    }

    fn diff_files<'a>(
        &'a self,
        _: RepoId,
        _: &'a Oid,
        _: &'a Oid,
        _: usize,
    ) -> impl Future<Output = Result<Vec<FileChange>, GitError>> + Send + 'a {
        ready(Ok(Vec::new()))
    }
}

/// A `Backend` plus in-memory checks stores, commits, a settable clock,
/// installation -> app ids and public repositories.
pub struct MemChecksBackend<B> {
    pub base: B,
    pub statuses: MemStatuses,
    pub checks: IndexedChecks,
    pub deployments: IndexedDeployments,
    pub commits: MemCommits,
    pub clock: AtomicU64,
    pub apps: Mutex<HashMap<u64, u64>>,
    pub public: Mutex<HashSet<RepoId>>,
}

impl<B> MemChecksBackend<B> {
    pub fn new(base: B) -> Self {
        Self {
            base,
            statuses: MemStatuses::default(),
            checks: IndexedChecks::default(),
            deployments: IndexedDeployments::default(),
            commits: MemCommits::default(),
            clock: AtomicU64::new(1_700_000_000),
            apps: Mutex::default(),
            public: Mutex::default(),
        }
    }

    pub fn set_now(&self, t: u64) {
        self.clock.store(t, Ordering::SeqCst);
    }
}

impl<B: Backend> Backend for MemChecksBackend<B> {
    type Refs = B::Refs;
    type Tx = B::Tx;
    type Reconcile = B::Reconcile;
    type Authz = B::Authz;
    type Authn = B::Authn;
    type Dir = B::Dir;
    type Protections = B::Protections;
    type Hooks = B::Hooks;
    type Rulesets = B::Rulesets;

    fn refs(&self) -> &Self::Refs {
        self.base.refs()
    }
    fn tx(&self) -> &Self::Tx {
        self.base.tx()
    }
    fn reconcile(&self) -> &Self::Reconcile {
        self.base.reconcile()
    }
    fn authz(&self) -> &Self::Authz {
        self.base.authz()
    }
    fn authn(&self) -> &Self::Authn {
        self.base.authn()
    }
    fn directory(&self) -> &Self::Dir {
        self.base.directory()
    }
    fn protections(&self) -> &Self::Protections {
        self.base.protections()
    }
    fn hooks(&self) -> &Self::Hooks {
        self.base.hooks()
    }
    fn rulesets(&self) -> &Self::Rulesets {
        self.base.rulesets()
    }
    fn config(&self) -> &ApiConfig {
        self.base.config()
    }
}

impl<B: Backend> ChecksBackend for MemChecksBackend<B> {
    type Statuses = MemStatuses;
    type Checks = IndexedChecks;
    type Deployments = IndexedDeployments;
    type Commits = MemCommits;

    fn statuses(&self) -> &MemStatuses {
        &self.statuses
    }
    fn checks(&self) -> &IndexedChecks {
        &self.checks
    }
    fn deployments(&self) -> &IndexedDeployments {
        &self.deployments
    }
    fn commits(&self) -> &MemCommits {
        &self.commits
    }
    fn now(&self) -> u64 {
        self.clock.load(Ordering::SeqCst)
    }

    fn statuses_for_sha<'a>(
        &'a self,
        repo: RepoId,
        sha: &'a Oid,
    ) -> impl Future<Output = Result<Vec<CommitStatus>, StorageError>> + Send + 'a {
        let mut v: Vec<_> = self.statuses.all().into_iter().filter(|s| s.repo == repo && &s.sha == sha).collect();
        v.sort_by_key(|x| std::cmp::Reverse(x.id));
        ready(Ok(v))
    }

    async fn check_run(&self, repo: RepoId, id: u64) -> Result<Option<CheckRun>, StorageError> {
        self.checks.run(repo, id).await
    }

    async fn list_deployments(&self, repo: RepoId) -> Result<Vec<Deployment>, StorageError> {
        self.deployments.list(repo).await
    }

    fn delete_deployment(&self, repo: RepoId, id: u64) -> impl Future<Output = Result<(), StorageError>> + Send + '_ {
        self.deployments.delete(repo, id);
        ready(Ok(()))
    }

    fn installation_app_id(&self, installation_id: u64) -> Option<u64> {
        self.apps.lock().unwrap().get(&installation_id).copied()
    }

    fn is_public(&self, repo: RepoId) -> bool {
        self.public.lock().unwrap().contains(&repo)
    }

    fn repository_json(&self, repo: &RepoInfo) -> Value {
        Value::String(format!("{}/{}", repo.owner_login, repo.name))
    }
}
