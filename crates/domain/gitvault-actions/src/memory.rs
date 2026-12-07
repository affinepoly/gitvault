//! In-memory adapters for tests: `Mutex`-guarded state, no I/O.

use std::collections::BTreeMap;
use std::future::{ready, Future};
use std::sync::Mutex;

use gitvault_core::StorageError;

use crate::config::{OrgActionsConfig, RepoActionsConfig};
use crate::ports::{
    ActionsConfigStore, CacheStore, ComputeService, Credential, CredentialKind, CredentialStore, RunService, RunStore,
    RunnerService, SecretKeys, StoreOutcome, TokenSigner, Upstream,
};
use crate::storage::CacheEntry;
use crate::run::{Conclusion, RerunPlan, Status, WorkflowRun};
use crate::runners::{Label, LabelType, Runner, RunnerGroup, RunnerOwner};
use crate::secrets::{base64_strict_encode, PublicKey, SecretOwner, Visibility};
use crate::Timestamp;

#[derive(Default)]
pub struct MemRuns {
    runs: Mutex<BTreeMap<(u64, u64), WorkflowRun>>,
}

impl MemRuns {
    pub fn insert(&self, run: WorkflowRun) {
        self.runs.lock().unwrap().insert((run.repository_id, run.id), run);
    }

    pub fn get(&self, repository_id: u64, run_id: u64) -> Option<WorkflowRun> {
        self.runs.lock().unwrap().get(&(repository_id, run_id)).cloned()
    }
}

impl RunStore for MemRuns {
    fn load_run(&self, repository_id: u64, run_id: u64) -> impl Future<Output = Result<Option<WorkflowRun>, StorageError>> + Send + '_ {
        ready(Ok(self.get(repository_id, run_id)))
    }

    fn mark_cancel_requested(&self, repository_id: u64, run_id: u64, at: Timestamp) -> impl Future<Output = Result<(), StorageError>> + Send + '_ {
        let mut runs = self.runs.lock().unwrap();
        let r = match runs.get_mut(&(repository_id, run_id)) {
            Some(run) => {
                run.cancelled_at = Some(at);
                Ok(())
            }
            None => Err(StorageError::Other("no such run".into())),
        };
        ready(r)
    }

    fn complete_stuck_rerun(&self, repository_id: u64, run_id: u64, now: Timestamp) -> impl Future<Output = Result<bool, StorageError>> + Send + '_ {
        let mut runs = self.runs.lock().unwrap();
        let done = match runs.get_mut(&(repository_id, run_id)) {
            Some(run) if run.processing_retry() => {
                run.status = Status::Completed;
                run.conclusion = Some(Conclusion::Cancelled);
                run.cancelled_at = Some(now);
                true
            }
            _ => false,
        };
        ready(Ok(done))
    }

    fn reset_for_rerun(&self, repository_id: u64, run_id: u64, _plan: &RerunPlan) -> impl Future<Output = Result<(), StorageError>> + Send + '_ {
        let mut runs = self.runs.lock().unwrap();
        if let Some(run) = runs.get_mut(&(repository_id, run_id)) {
            run.status = Status::Queued;
            run.conclusion = None;
            run.cancelled_at = None;
        }
        ready(Ok(()))
    }
}

/// Records calls; answers with `fail_with` when set.
#[derive(Default)]
pub struct MemRunService {
    pub cancels: Mutex<Vec<(u64, bool)>>,
    pub reruns: Mutex<Vec<(u64, RerunPlan)>>,
    pub fail_with: Mutex<Option<Upstream>>,
}

impl RunService for MemRunService {
    fn cancel(&self, run: &WorkflowRun, force: bool) -> impl Future<Output = Result<(), Upstream>> + Send + '_ {
        let r = match self.fail_with.lock().unwrap().clone() {
            Some(e) => Err(e),
            None => {
                self.cancels.lock().unwrap().push((run.id, force));
                Ok(())
            }
        };
        ready(r)
    }

    fn request_rerun(&self, run: &WorkflowRun, plan: &RerunPlan) -> impl Future<Output = Result<(), Upstream>> + Send + '_ {
        let r = match self.fail_with.lock().unwrap().clone() {
            Some(e) => Err(e),
            None => {
                self.reruns.lock().unwrap().push((run.id, plan.clone()));
                Ok(())
            }
        };
        ready(r)
    }
}

#[derive(Default)]
pub struct MemRunners {
    runners: Mutex<Vec<Runner>>,
    groups: Mutex<Vec<RunnerGroup>>,
    next_label: Mutex<u64>,
}

impl MemRunners {
    pub fn add_runner(&self, r: Runner) {
        self.runners.lock().unwrap().push(r);
    }
    pub fn add_group(&self, g: RunnerGroup) {
        self.groups.lock().unwrap().push(g);
    }
}

fn not_found() -> Upstream {
    Upstream { status: 404, message: Some("Not Found".into()) }
}

impl RunnerService for MemRunners {
    fn list_runners(&self, owner: RunnerOwner) -> impl Future<Output = Result<Vec<Runner>, Upstream>> + Send + '_ {
        ready(Ok(self.runners.lock().unwrap().iter().filter(|r| r.owner == owner).cloned().collect()))
    }

    fn get_runner(&self, owner: RunnerOwner, id: u64) -> impl Future<Output = Result<Option<Runner>, Upstream>> + Send + '_ {
        ready(Ok(self.runners.lock().unwrap().iter().find(|r| r.owner == owner && r.id == id).cloned()))
    }

    fn update_labels(&self, owner: RunnerOwner, runner_id: u64, add: Vec<String>, remove_ids: Vec<u64>) -> impl Future<Output = Result<Runner, Upstream>> + Send + '_ {
        let mut runners = self.runners.lock().unwrap();
        let mut next = self.next_label.lock().unwrap();
        let r = match runners.iter_mut().find(|r| r.owner == owner && r.id == runner_id) {
            None => Err(not_found()),
            Some(r) => {
                r.labels.retain(|l| !remove_ids.contains(&l.id));
                for name in add {
                    if !r.labels.iter().any(|l| l.name.eq_ignore_ascii_case(&name)) {
                        *next += 1;
                        r.labels.push(Label { id: 1_000 + *next, name, label_type: LabelType::Custom });
                    }
                }
                Ok(r.clone())
            }
        };
        ready(r)
    }

    fn delete_runner(&self, owner: RunnerOwner, id: u64) -> impl Future<Output = Result<(), Upstream>> + Send + '_ {
        let mut runners = self.runners.lock().unwrap();
        let before = runners.len();
        runners.retain(|r| !(r.owner == owner && r.id == id));
        ready(if runners.len() < before { Ok(()) } else { Err(not_found()) })
    }

    fn list_groups(&self, owner: RunnerOwner) -> impl Future<Output = Result<Vec<RunnerGroup>, Upstream>> + Send + '_ {
        ready(Ok(self.groups.lock().unwrap().iter().filter(|g| g.owner == owner).cloned().collect()))
    }

    fn get_group(&self, owner: RunnerOwner, id: u64) -> impl Future<Output = Result<Option<RunnerGroup>, Upstream>> + Send + '_ {
        ready(Ok(self.groups.lock().unwrap().iter().find(|g| g.owner == owner && g.id == id).cloned()))
    }

    fn create_group(&self, owner: RunnerOwner, mut group: RunnerGroup) -> impl Future<Output = Result<RunnerGroup, Upstream>> + Send + '_ {
        let mut groups = self.groups.lock().unwrap();
        let r = if groups.iter().any(|g| g.owner == owner && g.name.eq_ignore_ascii_case(&group.name)) {
            Err(Upstream { status: 409, message: Some("Runner group name already exists".into()) })
        } else {
            group.id = groups.iter().map(|g| g.id).max().unwrap_or(crate::runners::DEFAULT_GROUP_ID).max(1) + 1;
            group.owner = owner;
            groups.push(group.clone());
            Ok(group)
        };
        ready(r)
    }

    fn update_group(&self, owner: RunnerOwner, group: RunnerGroup) -> impl Future<Output = Result<Option<RunnerGroup>, Upstream>> + Send + '_ {
        let mut groups = self.groups.lock().unwrap();
        let clash = groups.iter().any(|g| g.owner == owner && g.id != group.id && g.name.eq_ignore_ascii_case(&group.name));
        let r = if clash {
            Err(Upstream { status: 409, message: Some("Runner group name already exists".into()) })
        } else {
            Ok(groups.iter_mut().find(|g| g.owner == owner && g.id == group.id).map(|g| {
                *g = RunnerGroup { owner, ..group };
                g.clone()
            }))
        };
        ready(r)
    }

    fn delete_group(&self, owner: RunnerOwner, id: u64) -> impl Future<Output = Result<bool, Upstream>> + Send + '_ {
        let mut groups = self.groups.lock().unwrap();
        let before = groups.len();
        groups.retain(|g| !(g.owner == owner && g.id == id));
        ready(Ok(groups.len() < before))
    }

    fn move_runner(&self, owner: RunnerOwner, runner_id: u64, group_id: u64) -> impl Future<Output = Result<bool, Upstream>> + Send + '_ {
        let mut runners = self.runners.lock().unwrap();
        let found = runners.iter_mut().find(|r| r.owner == owner && r.id == runner_id).map(|r| r.runner_group_id = Some(group_id));
        ready(Ok(found.is_some()))
    }
}

/// In-memory [`ActionsConfigStore`]: one row per organization and per
/// repository.
#[derive(Default)]
pub struct MemActionsConfig {
    orgs: Mutex<BTreeMap<u64, OrgActionsConfig>>,
    repos: Mutex<BTreeMap<u64, RepoActionsConfig>>,
}

impl ActionsConfigStore for MemActionsConfig {
    fn org_config(&self, org: u64) -> impl Future<Output = Result<OrgActionsConfig, StorageError>> + Send + '_ {
        ready(Ok(self.orgs.lock().unwrap().get(&org).cloned().unwrap_or_default()))
    }

    fn save_org_config(&self, org: u64, config: OrgActionsConfig) -> impl Future<Output = Result<(), StorageError>> + Send + '_ {
        self.orgs.lock().unwrap().insert(org, config);
        ready(Ok(()))
    }

    fn repo_config(&self, repo: u64) -> impl Future<Output = Result<RepoActionsConfig, StorageError>> + Send + '_ {
        ready(Ok(self.repos.lock().unwrap().get(&repo).cloned().unwrap_or_default()))
    }

    fn save_repo_config(&self, repo: u64, config: RepoActionsConfig) -> impl Future<Output = Result<(), StorageError>> + Send + '_ {
        self.repos.lock().unwrap().insert(repo, config);
        ready(Ok(()))
    }
}

/// In-memory [`CacheStore`].
#[derive(Default)]
pub struct MemCaches {
    entries: Mutex<BTreeMap<u64, Vec<CacheEntry>>>,
}

impl MemCaches {
    /// Adds a cache entry.
    ///
    /// # Parameters:
    /// - `repo`: the repository id.
    /// - `entry`: the entry.
    pub fn add(&self, repo: u64, entry: CacheEntry) {
        self.entries.lock().unwrap().entry(repo).or_default().push(entry);
    }
}

impl CacheStore for MemCaches {
    fn caches(&self, repo: u64) -> impl Future<Output = Result<Vec<CacheEntry>, Upstream>> + Send + '_ {
        ready(Ok(self.entries.lock().unwrap().get(&repo).cloned().unwrap_or_default()))
    }

    fn delete_cache(&self, repo: u64, id: u64) -> impl Future<Output = Result<bool, Upstream>> + Send + '_ {
        let mut entries = self.entries.lock().unwrap();
        let removed = entries.get_mut(&repo).is_some_and(|v| {
            let before = v.len();
            v.retain(|e| e.id != id);
            v.len() < before
        });
        ready(Ok(removed))
    }

    fn delete_caches(&self, repo: u64, key: String, scope: Option<String>) -> impl Future<Output = Result<Vec<CacheEntry>, Upstream>> + Send + '_ {
        let mut entries = self.entries.lock().unwrap();
        let mut gone = Vec::new();
        if let Some(v) = entries.get_mut(&repo) {
            let (out, keep): (Vec<_>, Vec<_>) =
                v.drain(..).partition(|e| e.key == key && scope.as_ref().is_none_or(|s| *s == e.scope));
            *v = keep;
            gone = out;
        }
        ready(Ok(gone))
    }
}

#[derive(Default)]
pub struct MemCompute {
    pub specs: Mutex<Vec<String>>,
}

impl ComputeService for MemCompute {
    fn machine_specs(&self, _owner: RunnerOwner) -> impl Future<Output = Result<Vec<String>, Upstream>> + Send + '_ {
        ready(Ok(self.specs.lock().unwrap().clone()))
    }
}

/// Deterministic, unsigned stand-in: `user:scope:expires`. Not a real token.
#[derive(Default)]
pub struct MemTokenSigner;

impl TokenSigner for MemTokenSigner {
    fn sign(&self, user_id: u64, scope: &str, expires_at: Timestamp) -> impl Future<Output = Result<String, Upstream>> + Send + '_ {
        ready(Ok(format!("{user_id}:{scope}:{expires_at}")))
    }
}

/// One fixed key version for every scope.
pub struct MemSecretKeys {
    pub key_id: u64,
}

impl SecretKeys for MemSecretKeys {
    fn current_key(&self, _owner: SecretOwner) -> impl Future<Output = Result<(u64, PublicKey), Upstream>> + Send + '_ {
        let pk = PublicKey { key_id: self.key_id.to_string(), key: base64_strict_encode(&[7u8; 32]) };
        ready(Ok((self.key_id, pk)))
    }
}

type CredentialRows = BTreeMap<(CredentialKind, String), BTreeMap<String, (Credential, String)>>;

/// Kredz fake. Enforces a count limit per (kind, owner) like Kredz's
/// `out_of_range`: the owner type's limit (`SecretOwner::max_secrets`),
/// capped by `limit`.
pub struct MemCredentials {
    rows: Mutex<CredentialRows>,
    pub limit: usize,
}

impl MemCredentials {
    pub fn with_limit(limit: usize) -> Self {
        Self { rows: Mutex::default(), limit }
    }

    /// A store with the owner types' limits only.
    ///
    /// # Returns
    /// The store.
    pub fn per_owner() -> Self {
        Self::with_limit(usize::MAX)
    }

    /// The raw stored value (for secrets, the packed base64 Rails sent).
    pub fn raw_value(&self, kind: CredentialKind, owner: SecretOwner, name: &str) -> Option<String> {
        self.rows.lock().unwrap().get(&(kind, format!("{owner:?}"))).and_then(|m| m.get(name)).map(|(_, v)| v.clone())
    }
}

impl CredentialStore for MemCredentials {
    fn list(&self, kind: CredentialKind, owner: SecretOwner) -> impl Future<Output = Result<Vec<Credential>, Upstream>> + Send + '_ {
        let rows = self.rows.lock().unwrap();
        let v = rows.get(&(kind, format!("{owner:?}"))).map(|m| m.values().map(|(c, _)| c.clone()).collect()).unwrap_or_default();
        ready(Ok(v))
    }

    fn fetch(&self, kind: CredentialKind, owner: SecretOwner, name: &str) -> impl Future<Output = Result<Option<Credential>, Upstream>> + Send + '_ {
        let rows = self.rows.lock().unwrap();
        ready(Ok(rows.get(&(kind, format!("{owner:?}"))).and_then(|m| m.get(name)).map(|(c, _)| c.clone())))
    }

    fn store(&self, kind: CredentialKind, owner: SecretOwner, name: &str, value: String, visibility: Visibility, now: Timestamp) -> impl Future<Output = Result<StoreOutcome, Upstream>> + Send + '_ {
        let mut rows = self.rows.lock().unwrap();
        let m = rows.entry((kind, format!("{owner:?}"))).or_default();
        let r = if let Some((c, v)) = m.get_mut(name) {
            c.visibility = visibility;
            c.updated_at = now;
            if kind == CredentialKind::Variable {
                c.value = Some(value.clone());
            }
            *v = value;
            Ok(StoreOutcome::Updated)
        } else if m.len() >= self.limit.min(owner.max_secrets(false).unwrap_or(usize::MAX)) {
            Err(Upstream { status: 422, message: Some("out_of_range".into()) })
        } else {
            let shown = (kind == CredentialKind::Variable).then(|| value.clone());
            let c = Credential { name: name.to_string(), visibility, value: shown, created_at: now, updated_at: now };
            m.insert(name.to_string(), (c, value));
            Ok(StoreOutcome::Created)
        };
        ready(r)
    }

    fn delete(&self, kind: CredentialKind, owner: SecretOwner, name: &str) -> impl Future<Output = Result<bool, Upstream>> + Send + '_ {
        let mut rows = self.rows.lock().unwrap();
        ready(Ok(rows.get_mut(&(kind, format!("{owner:?}"))).is_some_and(|m| m.remove(name).is_some())))
    }

    fn set_visibility(&self, kind: CredentialKind, owner: SecretOwner, name: &str, visibility: Visibility, now: Timestamp)
        -> impl Future<Output = Result<bool, Upstream>> + Send + '_ {
        let mut rows = self.rows.lock().unwrap();
        let found = rows.get_mut(&(kind, format!("{owner:?}"))).and_then(|m| m.get_mut(name)).map(|(c, _)| {
            c.visibility = visibility;
            c.updated_at = now;
        });
        ready(Ok(found.is_some()))
    }
}
