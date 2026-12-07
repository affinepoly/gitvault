//! In-memory adapters: the store and queue ([`MemCodeScanning`]), git and
//! pull request facts ([`MemRepoGit`]), a recording check run publisher
//! ([`MemCheckRuns`]) and an environment bundling them ([`MemEnv`]).

use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;
use std::time::Duration;

use gitvault_blobs::MemBlobStore;
use gitvault_core::outbox::UnixMillis;
use gitvault_core::{RepoId, StorageError};

use crate::limits::SarifLimits;
use crate::model::{Alert, AlertKey, Analysis, DismissalRequest, Upload};
use crate::ports::{
    CheckOutcome, CheckRunPublisher, CodeScanningEnv, CodeScanningStore, CommitFacts, PullFacts, RepoGit, SarifJob,
    SarifJobQueue,
};

#[derive(Clone, Debug)]
struct QueuedJob {
    id: u64,
    repo: RepoId,
    sarif_id: String,
    failures: u32,
    due: u64,
    owner: String,
    lease_until: u64,
    finished: bool,
}

#[derive(Default)]
struct Inner {
    uploads: HashMap<(RepoId, String), Upload>,
    analyses: BTreeMap<u64, Analysis>,
    next_analysis: u64,
    alerts: BTreeMap<(RepoId, u64), Alert>,
    next_number: HashMap<RepoId, u64>,
    requests: Vec<DismissalRequest>,
    jobs: Vec<QueuedJob>,
    next_job: u64,
}

/// [`CodeScanningStore`] and [`SarifJobQueue`] over maps.
#[derive(Default)]
pub struct MemCodeScanning {
    inner: Mutex<Inner>,
}

impl MemCodeScanning {
    /// Dismissal requests recorded so far.
    ///
    /// # Returns
    /// The requests.
    pub fn dismissal_requests(&self) -> Vec<DismissalRequest> {
        self.inner.lock().unwrap().requests.clone()
    }

    /// Jobs not finished yet.
    ///
    /// # Returns
    /// `(repo, sarif_id, failures)` of each.
    pub fn pending_jobs(&self) -> Vec<(RepoId, String, u32)> {
        self.inner.lock().unwrap().jobs.iter().filter(|j| !j.finished).map(|j| (j.repo, j.sarif_id.clone(), j.failures)).collect()
    }
}

impl CodeScanningStore for MemCodeScanning {
    async fn insert_upload<'a>(&'a self, upload: &'a Upload) -> Result<(), StorageError> {
        self.inner.lock().unwrap().uploads.insert((upload.repo, upload.sarif_id.clone()), upload.clone());
        Ok(())
    }

    async fn upload<'a>(&'a self, repo: RepoId, sarif_id: &'a str) -> Result<Option<Upload>, StorageError> {
        Ok(self.inner.lock().unwrap().uploads.get(&(repo, sarif_id.to_owned())).cloned())
    }

    async fn update_upload<'a>(&'a self, upload: &'a Upload) -> Result<(), StorageError> {
        self.insert_upload(upload).await
    }

    async fn insert_analysis(&self, mut analysis: Analysis) -> Result<Analysis, StorageError> {
        let mut g = self.inner.lock().unwrap();
        g.next_analysis += 1;
        analysis.id = g.next_analysis;
        g.analyses.insert(analysis.id, analysis.clone());
        Ok(analysis)
    }

    async fn analyses(&self, repo: RepoId) -> Result<Vec<Analysis>, StorageError> {
        Ok(self.inner.lock().unwrap().analyses.values().filter(|a| a.repo == Some(repo)).cloned().collect())
    }

    async fn delete_analysis(&self, repo: RepoId, id: u64) -> Result<bool, StorageError> {
        let mut g = self.inner.lock().unwrap();
        if g.analyses.get(&id).is_some_and(|a| a.repo == Some(repo)) {
            g.analyses.remove(&id);
            return Ok(true);
        }
        Ok(false)
    }

    async fn alerts(&self, repo: RepoId) -> Result<Vec<Alert>, StorageError> {
        Ok(self.inner.lock().unwrap().alerts.range((repo, 0)..=(repo, u64::MAX)).map(|(_, a)| a.clone()).collect())
    }

    async fn alert(&self, repo: RepoId, number: u64) -> Result<Option<Alert>, StorageError> {
        Ok(self.inner.lock().unwrap().alerts.get(&(repo, number)).cloned())
    }

    async fn alert_by_key<'a>(&'a self, repo: RepoId, key: &'a AlertKey) -> Result<Option<Alert>, StorageError> {
        let g = self.inner.lock().unwrap();
        Ok(g.alerts.range((repo, 0)..=(repo, u64::MAX)).map(|(_, a)| a).find(|a| a.key == *key).cloned())
    }

    async fn create_alert(&self, mut alert: Alert) -> Result<Alert, StorageError> {
        let mut g = self.inner.lock().unwrap();
        let repo = alert.repo;
        if let Some(a) = g.alerts.range((repo, 0)..=(repo, u64::MAX)).map(|(_, a)| a).find(|a| a.key == alert.key) {
            return Ok(a.clone());
        }
        let n = g.next_number.entry(repo).or_insert(0);
        *n += 1;
        alert.number = *n;
        g.alerts.insert((repo, alert.number), alert.clone());
        Ok(alert)
    }

    async fn save_alert<'a>(&'a self, alert: &'a Alert) -> Result<(), StorageError> {
        self.inner.lock().unwrap().alerts.insert((alert.repo, alert.number), alert.clone());
        Ok(())
    }

    async fn delete_alert(&self, repo: RepoId, number: u64) -> Result<(), StorageError> {
        self.inner.lock().unwrap().alerts.remove(&(repo, number));
        Ok(())
    }

    async fn pending_request(&self, repo: RepoId, number: u64) -> Result<bool, StorageError> {
        Ok(self.inner.lock().unwrap().requests.iter().any(|r| r.repo == repo && r.number == number))
    }

    async fn request_dismissal(&self, request: DismissalRequest) -> Result<bool, StorageError> {
        let mut g = self.inner.lock().unwrap();
        if g.requests.iter().any(|r| r.repo == request.repo && r.number == request.number) {
            return Ok(false);
        }
        g.requests.push(request);
        Ok(true)
    }
}

impl SarifJobQueue for MemCodeScanning {
    async fn enqueue<'a>(&'a self, repo: RepoId, sarif_id: &'a str, now: UnixMillis) -> Result<u64, StorageError> {
        let mut g = self.inner.lock().unwrap();
        g.next_job += 1;
        let id = g.next_job;
        g.jobs.push(QueuedJob {
            id,
            repo,
            sarif_id: sarif_id.to_owned(),
            failures: 0,
            due: now.0,
            owner: String::new(),
            lease_until: 0,
            finished: false,
        });
        Ok(id)
    }

    async fn claim<'a>(&'a self, owner: &'a str, now: UnixMillis, lease: Duration, limit: usize) -> Result<Vec<SarifJob>, StorageError> {
        let mut g = self.inner.lock().unwrap();
        let mut busy: Vec<RepoId> = g.jobs.iter().filter(|j| !j.finished && j.lease_until > now.0).map(|j| j.repo).collect();
        let mut out = Vec::new();
        // Oldest first; one job per repository, and none for a repository
        // with a live lease or an older unfinished job.
        for i in 0..g.jobs.len() {
            if out.len() >= limit {
                break;
            }
            let j = &g.jobs[i];
            if j.finished || busy.contains(&j.repo) {
                continue;
            }
            busy.push(j.repo);
            if j.due > now.0 {
                continue;
            }
            let j = &mut g.jobs[i];
            j.owner = owner.to_owned();
            j.lease_until = now.0.saturating_add(lease.as_millis() as u64);
            out.push(SarifJob { id: j.id, repo: j.repo, sarif_id: j.sarif_id.clone(), failures: j.failures });
        }
        Ok(out)
    }

    async fn complete<'a>(&'a self, id: u64, owner: &'a str) -> Result<bool, StorageError> {
        let mut g = self.inner.lock().unwrap();
        match g.jobs.iter_mut().find(|j| j.id == id && j.owner == owner && !j.finished) {
            Some(j) => {
                j.finished = true;
                j.lease_until = 0;
                Ok(true)
            }
            None => Ok(false),
        }
    }

    async fn retry<'a>(&'a self, id: u64, owner: &'a str, failures: u32, due: UnixMillis) -> Result<bool, StorageError> {
        let mut g = self.inner.lock().unwrap();
        match g.jobs.iter_mut().find(|j| j.id == id && j.owner == owner && !j.finished) {
            Some(j) => {
                j.failures = failures;
                j.due = due.0;
                j.lease_until = 0;
                j.owner.clear();
                Ok(true)
            }
            None => Ok(false),
        }
    }
}

/// Git and pull request facts from maps (tests).
#[derive(Default)]
pub struct MemRepoGit {
    /// Commits by `(repo, oid)`.
    pub commits: Mutex<HashMap<(RepoId, String), CommitFacts>>,
    /// Qualified refs per repository.
    pub refs: Mutex<HashMap<RepoId, Vec<String>>>,
    /// Pull requests by `(repo, number)`.
    pub pulls: Mutex<HashMap<(RepoId, u64), PullFacts>>,
    /// Default branch names.
    pub default_branches: Mutex<HashMap<RepoId, String>>,
}

impl MemRepoGit {
    /// Adds a commit.
    ///
    /// # Parameters:
    /// - `repo`: the repository.
    /// - `oid`: its id.
    /// - `parents`: its parents.
    pub fn add_commit(&self, repo: RepoId, oid: &str, parents: &[&str]) {
        let c = CommitFacts { oid: oid.to_owned(), parents: parents.iter().map(|p| (*p).to_owned()).collect() };
        self.commits.lock().unwrap().insert((repo, oid.to_owned()), c);
    }

    /// Adds a qualified ref.
    ///
    /// # Parameters:
    /// - `repo`: the repository.
    /// - `name`: the qualified ref.
    pub fn add_ref(&self, repo: RepoId, name: &str) {
        self.refs.lock().unwrap().entry(repo).or_default().push(name.to_owned());
    }
}

impl RepoGit for MemRepoGit {
    async fn commit<'a>(&'a self, repo: RepoId, oid: &'a str) -> Result<Option<CommitFacts>, StorageError> {
        Ok(self.commits.lock().unwrap().get(&(repo, oid.to_owned())).cloned())
    }

    async fn qualify_ref<'a>(&'a self, repo: RepoId, name: &'a str) -> Result<Option<String>, StorageError> {
        let refs = self.refs.lock().unwrap();
        let Some(list) = refs.get(&repo) else { return Ok(None) };
        let candidates = [name.to_owned(), format!("refs/heads/{name}"), format!("refs/tags/{name}")];
        Ok(candidates.into_iter().find(|c| list.contains(c)))
    }

    async fn pull_request(&self, repo: RepoId, number: u64) -> Result<Option<PullFacts>, StorageError> {
        Ok(self.pulls.lock().unwrap().get(&(repo, number)).cloned())
    }

    async fn open_pull_for_head<'a>(&'a self, repo: RepoId, ref_name: &'a str) -> Result<Option<PullFacts>, StorageError> {
        let branch = ref_name.strip_prefix("refs/heads/").unwrap_or(ref_name);
        let pulls = self.pulls.lock().unwrap();
        Ok(pulls.iter().filter(|((r, _), p)| *r == repo && p.open && p.head_ref == branch).map(|(_, p)| p.clone()).next())
    }

    async fn default_ref(&self, repo: RepoId) -> Result<Option<String>, StorageError> {
        Ok(self.default_branches.lock().unwrap().get(&repo).map(|b| format!("refs/heads/{b}")))
    }
}

/// A recorded check run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecordedCheckRun {
    /// The id.
    pub id: u64,
    /// The repository.
    pub repo: RepoId,
    /// The annotated commit.
    pub head_sha: String,
    /// The name.
    pub name: String,
    /// The outcome, once completed.
    pub outcome: Option<CheckOutcome>,
}

/// Records check runs (tests).
#[derive(Default)]
pub struct MemCheckRuns {
    /// The runs.
    pub runs: Mutex<Vec<RecordedCheckRun>>,
}

impl CheckRunPublisher for MemCheckRuns {
    async fn start<'a>(&'a self, repo: RepoId, head_sha: &'a str, names: &'a [String]) -> Result<Vec<u64>, StorageError> {
        let mut runs = self.runs.lock().unwrap();
        let mut ids = Vec::new();
        for name in names {
            if let Some(r) = runs.iter_mut().find(|r| r.repo == repo && r.head_sha == head_sha && &r.name == name) {
                r.outcome = None;
                ids.push(r.id);
                continue;
            }
            let id = runs.len() as u64 + 1;
            runs.push(RecordedCheckRun { id, repo, head_sha: head_sha.to_owned(), name: name.clone(), outcome: None });
            ids.push(id);
        }
        Ok(ids)
    }

    async fn complete<'a>(&'a self, repo: RepoId, run_id: u64, outcome: &'a CheckOutcome) -> Result<(), StorageError> {
        if let Some(r) = self.runs.lock().unwrap().iter_mut().find(|r| r.repo == repo && r.id == run_id) {
            r.outcome = Some(outcome.clone());
        }
        Ok(())
    }
}

/// An in-memory environment.
#[derive(Default)]
pub struct MemEnv {
    /// Store and queue.
    pub store: MemCodeScanning,
    /// Raw uploads.
    pub blobs: MemBlobStore,
    /// Git facts.
    pub git: MemRepoGit,
    /// Check runs.
    pub checks: MemCheckRuns,
    /// Limits.
    pub limits: SarifLimits,
}

impl CodeScanningEnv for MemEnv {
    type Store = MemCodeScanning;
    type Queue = MemCodeScanning;
    type Blobs = MemBlobStore;
    type Git = MemRepoGit;
    type Checks = MemCheckRuns;

    fn store(&self) -> &MemCodeScanning {
        &self.store
    }
    fn queue(&self) -> &MemCodeScanning {
        &self.store
    }
    fn blobs(&self) -> &MemBlobStore {
        &self.blobs
    }
    fn git(&self) -> &MemRepoGit {
        &self.git
    }
    fn checks(&self) -> &MemCheckRuns {
        &self.checks
    }
    fn limits(&self) -> &SarifLimits {
        &self.limits
    }
}
