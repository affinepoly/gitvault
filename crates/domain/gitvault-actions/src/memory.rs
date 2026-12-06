//! In-memory adapters for tests: `Mutex`-guarded state, no I/O.

use std::collections::BTreeMap;
use std::future::{ready, Future};
use std::sync::Mutex;

use gitvault_core::StorageError;

use crate::ports::{
    ComputeService, Credential, CredentialKind, CredentialStore, RunService, RunStore, RunnerService, SecretKeys,
    StoreOutcome, TokenSigner, Upstream,
};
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

/// Kredz fake. Enforces `limit` per (kind, owner) like Kredz's `out_of_range`.
pub struct MemCredentials {
    rows: Mutex<CredentialRows>,
    pub limit: usize,
}

impl MemCredentials {
    pub fn with_limit(limit: usize) -> Self {
        Self { rows: Mutex::default(), limit }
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
        } else if m.len() >= self.limit {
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
}
