//! In-memory adapters and a ready-made backend for tests.

use std::collections::{HashMap, HashSet};
use std::future::{ready, Future};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Mutex;

use serde_json::Value;

use gitvault_actions::memory::{
    MemActionsConfig, MemCaches, MemCredentials, MemRunService, MemRunners, MemRuns, MemSecretKeys, MemTokenSigner,
};
use gitvault_actions::ports::Upstream;
use gitvault_actions::storage::Artifact;
use gitvault_api::ApiConfig;
use gitvault_audit::MemAuditLog;
use gitvault_core::ids::RepoId;
use gitvault_core::memory::{MemDirectory, MemGrants, MemTokens};
use gitvault_core::StorageError;
use gitvault_orgs::MemOrgStore;

use crate::ports::{ActionsStore, JobDetails, OrgRepo, RunDetails, WorkflowDispatcher, WorkflowRow};
use crate::ActionsBackend;

#[derive(Default)]
struct State {
    workflows: Vec<WorkflowRow>,
    runs: Vec<(u64, RunDetails)>,
    jobs: Vec<(u64, JobDetails)>,
    artifacts: Vec<Artifact>,
    environments: HashMap<(u64, String), u64>,
    logs: HashMap<(u64, u64), String>,
}

/// In-memory [`ActionsStore`].
#[derive(Default)]
pub struct MemActionsStore {
    state: Mutex<State>,
}

impl MemActionsStore {
    pub fn add_workflow(&self, row: WorkflowRow) {
        self.state.lock().unwrap().workflows.push(row);
    }
    pub fn add_run(&self, repo: u64, run: RunDetails) {
        self.state.lock().unwrap().runs.push((repo, run));
    }
    pub fn add_job(&self, repo: u64, job: JobDetails) {
        self.state.lock().unwrap().jobs.push((repo, job));
    }
    pub fn add_artifact(&self, a: Artifact) {
        self.state.lock().unwrap().artifacts.push(a);
    }
    pub fn add_environment(&self, repo: u64, name: &str, id: u64) {
        self.state.lock().unwrap().environments.insert((repo, name.to_owned()), id);
    }
    pub fn set_logs_url(&self, repo: u64, run_id: u64, url: &str) {
        self.state.lock().unwrap().logs.insert((repo, run_id), url.to_owned());
    }
    pub fn workflow(&self, repo: u64, id: u64) -> Option<WorkflowRow> {
        self.state.lock().unwrap().workflows.iter().find(|w| w.workflow.repository_id == repo && w.workflow.id == id).cloned()
    }
}

impl ActionsStore for MemActionsStore {
    fn workflows(&self, repo: u64) -> impl Future<Output = Result<Vec<WorkflowRow>, StorageError>> + Send + '_ {
        let mut v: Vec<_> = self.state.lock().unwrap().workflows.iter().filter(|w| w.workflow.repository_id == repo).cloned().collect();
        v.sort_by_key(|w| w.workflow.id);
        ready(Ok(v))
    }

    fn save_workflow(&self, row: WorkflowRow) -> impl Future<Output = Result<(), StorageError>> + Send + '_ {
        let mut s = self.state.lock().unwrap();
        s.workflows.retain(|w| !(w.workflow.repository_id == row.workflow.repository_id && w.workflow.id == row.workflow.id));
        s.workflows.push(row);
        ready(Ok(()))
    }

    fn runs(&self, repo: u64) -> impl Future<Output = Result<Vec<RunDetails>, StorageError>> + Send + '_ {
        let mut v: Vec<_> = self.state.lock().unwrap().runs.iter().filter(|(r, _)| *r == repo).map(|(_, d)| d.clone()).collect();
        v.sort_by_key(|a| std::cmp::Reverse(a.id));
        ready(Ok(v))
    }

    fn delete_run(&self, repo: u64, run_id: u64) -> impl Future<Output = Result<bool, StorageError>> + Send + '_ {
        let mut s = self.state.lock().unwrap();
        let before = s.runs.len();
        s.runs.retain(|(r, d)| !(*r == repo && d.id == run_id));
        ready(Ok(s.runs.len() != before))
    }

    fn jobs(&self, repo: u64, run_id: u64) -> impl Future<Output = Result<Vec<JobDetails>, StorageError>> + Send + '_ {
        let mut v: Vec<_> =
            self.state.lock().unwrap().jobs.iter().filter(|(r, j)| *r == repo && j.run_id == run_id).map(|(_, j)| j.clone()).collect();
        v.sort_by_key(|j| j.id);
        ready(Ok(v))
    }

    fn job(&self, repo: u64, job_id: u64) -> impl Future<Output = Result<Option<JobDetails>, StorageError>> + Send + '_ {
        ready(Ok(self.state.lock().unwrap().jobs.iter().find(|(r, j)| *r == repo && j.id == job_id).map(|(_, j)| j.clone())))
    }

    fn artifacts(&self, repo: u64) -> impl Future<Output = Result<Vec<Artifact>, StorageError>> + Send + '_ {
        let mut v: Vec<_> = self.state.lock().unwrap().artifacts.iter().filter(|a| a.repository_id == repo).cloned().collect();
        v.sort_by_key(|a| std::cmp::Reverse(a.id));
        ready(Ok(v))
    }

    fn delete_artifact(&self, repo: u64, id: u64) -> impl Future<Output = Result<bool, StorageError>> + Send + '_ {
        let mut s = self.state.lock().unwrap();
        let before = s.artifacts.len();
        s.artifacts.retain(|a| !(a.repository_id == repo && a.id == id));
        ready(Ok(s.artifacts.len() != before))
    }

    fn environment_id(&self, repo: u64, name: String) -> impl Future<Output = Result<Option<u64>, StorageError>> + Send + '_ {
        ready(Ok(self.state.lock().unwrap().environments.get(&(repo, name)).copied()))
    }


    fn logs_url(&self, repo: u64, run_id: u64, _attempt: Option<u32>) -> impl Future<Output = Result<Option<String>, StorageError>> + Send + '_ {
        ready(Ok(self.state.lock().unwrap().logs.get(&(repo, run_id)).cloned()))
    }

    fn delete_logs(&self, repo: u64, run_id: u64) -> impl Future<Output = Result<bool, StorageError>> + Send + '_ {
        ready(Ok(self.state.lock().unwrap().logs.remove(&(repo, run_id)).is_some()))
    }
}

/// Dispatcher fake: refs in `refs` resolve to `refs/heads/<name>`; paths in
/// `dispatchable` have a `workflow_dispatch` trigger. Records dispatches.
#[derive(Default)]
pub struct MemDispatcher {
    pub refs: Mutex<HashSet<String>>,
    pub dispatchable: Mutex<HashSet<String>>,
    pub dispatched: Mutex<Vec<(u64, String, String, Value)>>,
    pub fail_with: Mutex<Option<Upstream>>,
}

impl WorkflowDispatcher for MemDispatcher {
    fn resolve_ref(&self, _repo: u64, r#ref: String) -> impl Future<Output = Option<String>> + Send + '_ {
        let short = r#ref.strip_prefix("refs/heads/").unwrap_or(&r#ref).to_owned();
        ready(self.refs.lock().unwrap().contains(&short).then(|| format!("refs/heads/{short}")))
    }

    fn has_dispatch_trigger(&self, _repo: u64, path: String, _qualified_ref: String) -> impl Future<Output = bool> + Send + '_ {
        ready(self.dispatchable.lock().unwrap().contains(&path))
    }

    fn dispatch(&self, _repo: u64, actor_id: u64, path: String, qualified_ref: String, inputs: Value) -> impl Future<Output = Result<u64, Upstream>> + Send + '_ {
        if let Some(e) = self.fail_with.lock().unwrap().clone() {
            return ready(Err(e));
        }
        let mut d = self.dispatched.lock().unwrap();
        d.push((actor_id, path, qualified_ref, inputs));
        ready(Ok(10_000 + d.len() as u64))
    }
}

/// A backend built from in-memory adapters only.
pub struct MemActionsBackend {
    pub tokens: MemTokens,
    pub grants: MemGrants,
    pub directory: MemDirectory,
    pub store: MemActionsStore,
    pub runs: MemRuns,
    pub run_service: MemRunService,
    pub runners: MemRunners,
    pub signer: MemTokenSigner,
    pub keys: MemSecretKeys,
    pub credentials: MemCredentials,
    pub dispatcher: MemDispatcher,
    pub settings: MemActionsConfig,
    pub caches: MemCaches,
    pub orgs: MemOrgStore,
    pub audit: MemAuditLog,
    pub config: ApiConfig,
    pub now: AtomicI64,
    pub public: Mutex<HashSet<RepoId>>,
    /// Repository id to owning organization id.
    pub repo_orgs: Mutex<HashMap<u64, u64>>,
    /// Organization repositories, by organization id.
    pub org_repos: Mutex<HashMap<u64, Vec<OrgRepo>>>,
}

impl MemActionsBackend {
    pub fn new(config: ApiConfig, now: i64) -> Self {
        Self {
            tokens: MemTokens::default(),
            grants: MemGrants::default(),
            directory: MemDirectory::default(),
            store: MemActionsStore::default(),
            runs: MemRuns::default(),
            run_service: MemRunService::default(),
            runners: MemRunners::default(),
            signer: MemTokenSigner,
            keys: MemSecretKeys { key_id: 1 },
            credentials: MemCredentials::per_owner(),
            dispatcher: MemDispatcher::default(),
            settings: MemActionsConfig::default(),
            caches: MemCaches::default(),
            orgs: MemOrgStore::default(),
            audit: MemAuditLog::default(),
            config,
            now: AtomicI64::new(now),
            public: Mutex::default(),
            repo_orgs: Mutex::default(),
            org_repos: Mutex::default(),
        }
    }

    /// Records that an organization owns a repository.
    ///
    /// # Parameters:
    /// - `org`: the organization id.
    /// - `repo`: the repository as the organization lists it.
    pub fn add_org_repo(&self, org: u64, repo: OrgRepo) {
        self.repo_orgs.lock().unwrap().insert(repo.id, org);
        self.org_repos.lock().unwrap().entry(org).or_default().push(repo);
    }

    /// Marks a repository public, for `forbid: repo.public?` and anonymous reads.
    pub fn make_public(&self, repo: RepoId) {
        self.public.lock().unwrap().insert(repo);
        self.grants.make_public(repo);
    }
}

impl ActionsBackend for MemActionsBackend {
    type Authn = MemTokens;
    type Authz = MemGrants;
    type Dir = MemDirectory;
    type Store = MemActionsStore;
    type Runs = MemRuns;
    type RunSvc = MemRunService;
    type Runners = MemRunners;
    type Signer = MemTokenSigner;
    type Keys = MemSecretKeys;
    type Creds = MemCredentials;
    type Dispatch = MemDispatcher;
    type Settings = MemActionsConfig;
    type Caches = MemCaches;
    type Orgs = MemOrgStore;
    type Audit = MemAuditLog;

    fn settings(&self) -> &MemActionsConfig {
        &self.settings
    }
    fn caches(&self) -> &MemCaches {
        &self.caches
    }
    fn orgs(&self) -> &MemOrgStore {
        &self.orgs
    }
    fn audit(&self) -> &MemAuditLog {
        &self.audit
    }
    fn repo_org(&self, repo: RepoId) -> Option<u64> {
        self.repo_orgs.lock().unwrap().get(&repo.get()).copied()
    }
    fn org_repositories(&self, org: u64) -> Vec<OrgRepo> {
        self.org_repos.lock().unwrap().get(&org).cloned().unwrap_or_default()
    }
    fn authn(&self) -> &MemTokens {
        &self.tokens
    }
    fn authz(&self) -> &MemGrants {
        &self.grants
    }
    fn directory(&self) -> &MemDirectory {
        &self.directory
    }
    fn store(&self) -> &MemActionsStore {
        &self.store
    }
    fn runs(&self) -> &MemRuns {
        &self.runs
    }
    fn run_service(&self) -> &MemRunService {
        &self.run_service
    }
    fn runners(&self) -> &MemRunners {
        &self.runners
    }
    fn signer(&self) -> &MemTokenSigner {
        &self.signer
    }
    fn keys(&self) -> &MemSecretKeys {
        &self.keys
    }
    fn credentials(&self) -> &MemCredentials {
        &self.credentials
    }
    fn dispatcher(&self) -> &MemDispatcher {
        &self.dispatcher
    }
    fn config(&self) -> &ApiConfig {
        &self.config
    }
    fn now(&self) -> i64 {
        self.now.load(Ordering::SeqCst)
    }
    fn repo_public(&self, repo: RepoId) -> bool {
        self.public.lock().unwrap().contains(&repo)
    }
}
