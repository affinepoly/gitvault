//! The engine's store port and its in-memory adapter.
//!
//! Tables the MySQL adapter adds (one per row type of [`crate::model`]):
//! `actions_engine_runs`, `actions_engine_jobs` (with the plan and step
//! rows as JSON columns), `actions_engine_workflows`,
//! `actions_engine_runners`, `actions_engine_runner_labels`,
//! `actions_engine_runner_groups`, `actions_engine_sessions`,
//! `actions_engine_credentials` (digest primary key, never the token),
//! `actions_engine_approvals` and `actions_engine_keys` (name, sealed: the OIDC
//! signing key and the secrets decryption keys, sealed with the secrets
//! keyring). Saves are compare-and-swap on
//! the `version` column: `UPDATE ... WHERE id = ? AND version = ?`.

use std::collections::BTreeMap;
use std::future::{ready, Future};
use std::sync::Mutex;

use gitvault_actions::runners::{RunnerGroup, RunnerOwner};
use gitvault_actions::Timestamp;
use gitvault_core::StorageError;

use crate::crypto::Guid;
use crate::model::{ApprovalRecord, CredentialRecord, JobRecord, RunRecord, RunnerRecord, SessionRecord, WorkflowRecord};

/// A number sequence.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Sequence {
    /// Workflow run ids (and check suite ids).
    Run,
    /// Job ids (and check run ids).
    Job,
    /// Runner ids.
    Runner,
    /// Runner label ids.
    Label,
    /// Runner group ids.
    Group,
    /// Job message request ids.
    Request,
    /// Workflow ids.
    Workflow,
}

/// Where the engine keeps its rows.
pub trait EngineStore: Send + Sync {
    /// The next value of a sequence (starts at 1, or after the default
    /// group for [`Sequence::Group`]).
    ///
    /// # Parameters:
    /// - `seq`: the sequence.
    ///
    /// # Returns
    /// A value no other call returned.
    ///
    /// # Errors
    /// The store's failure.
    fn next_id(&self, seq: Sequence) -> impl Future<Output = Result<u64, StorageError>> + Send + '_;

    /// The next run number of a workflow.
    ///
    /// # Parameters:
    /// - `workflow_id`: the workflow.
    ///
    /// # Returns
    /// 1 for the first run, then one more each time.
    ///
    /// # Errors
    /// The store's failure.
    fn next_run_number(&self, workflow_id: u64) -> impl Future<Output = Result<u64, StorageError>> + Send + '_;

    /// The workflows of a repository, by id.
    ///
    /// # Parameters:
    /// - `repo`: the repository.
    ///
    /// # Returns
    /// The rows.
    ///
    /// # Errors
    /// The store's failure.
    fn workflows(&self, repo: u64) -> impl Future<Output = Result<Vec<WorkflowRecord>, StorageError>> + Send + '_;

    /// Creates or renames a workflow, keyed by (repository, path).
    ///
    /// # Parameters:
    /// - `row`: the row; its id is ignored when the path is new.
    ///
    /// # Returns
    /// The stored row.
    ///
    /// # Errors
    /// The store's failure.
    fn upsert_workflow(&self, row: WorkflowRecord) -> impl Future<Output = Result<WorkflowRecord, StorageError>> + Send + '_;

    /// Inserts a run with its first jobs, in one write.
    ///
    /// # Parameters:
    /// - `run`: the run.
    /// - `jobs`: its jobs.
    ///
    /// # Errors
    /// The store's failure.
    fn insert_run(&self, run: RunRecord, jobs: Vec<JobRecord>) -> impl Future<Output = Result<(), StorageError>> + Send + '_;

    /// A run.
    ///
    /// # Parameters:
    /// - `run_id`: the run.
    ///
    /// # Returns
    /// The row, or `None`.
    ///
    /// # Errors
    /// The store's failure.
    fn run(&self, run_id: u64) -> impl Future<Output = Result<Option<RunRecord>, StorageError>> + Send + '_;

    /// The runs of a repository, newest first.
    ///
    /// # Parameters:
    /// - `repo`: the repository.
    ///
    /// # Returns
    /// The rows.
    ///
    /// # Errors
    /// The store's failure.
    fn runs(&self, repo: u64) -> impl Future<Output = Result<Vec<RunRecord>, StorageError>> + Send + '_;

    /// Saves a run if nobody saved it since it was read.
    ///
    /// # Parameters:
    /// - `run`: the row as read and changed; its `version` is the one read.
    ///
    /// # Returns
    /// Whether it was saved (the stored version is then one higher).
    ///
    /// # Errors
    /// The store's failure.
    fn save_run(&self, run: RunRecord) -> impl Future<Output = Result<bool, StorageError>> + Send + '_;

    /// Deletes a run and its jobs.
    ///
    /// # Parameters:
    /// - `run_id`: the run.
    ///
    /// # Returns
    /// Whether a run was deleted.
    ///
    /// # Errors
    /// The store's failure.
    fn delete_run(&self, run_id: u64) -> impl Future<Output = Result<bool, StorageError>> + Send + '_;

    /// Inserts jobs (a new attempt).
    ///
    /// # Parameters:
    /// - `jobs`: the rows.
    ///
    /// # Errors
    /// The store's failure.
    fn insert_jobs(&self, jobs: Vec<JobRecord>) -> impl Future<Output = Result<(), StorageError>> + Send + '_;

    /// A job.
    ///
    /// # Parameters:
    /// - `job_id`: the job.
    ///
    /// # Returns
    /// The row, or `None`.
    ///
    /// # Errors
    /// The store's failure.
    fn job(&self, job_id: u64) -> impl Future<Output = Result<Option<JobRecord>, StorageError>> + Send + '_;

    /// The job with a protocol job id.
    ///
    /// # Parameters:
    /// - `external_id`: the protocol id.
    ///
    /// # Returns
    /// The row, or `None`.
    ///
    /// # Errors
    /// The store's failure.
    fn job_by_external(&self, external_id: &Guid) -> impl Future<Output = Result<Option<JobRecord>, StorageError>> + Send + '_;

    /// The jobs of a run, every attempt, by id.
    ///
    /// # Parameters:
    /// - `run_id`: the run.
    ///
    /// # Returns
    /// The rows.
    ///
    /// # Errors
    /// The store's failure.
    fn jobs_of_run(&self, run_id: u64) -> impl Future<Output = Result<Vec<JobRecord>, StorageError>> + Send + '_;

    /// Every job that has not completed, by id.
    ///
    /// # Returns
    /// The rows.
    ///
    /// # Errors
    /// The store's failure.
    fn open_jobs(&self) -> impl Future<Output = Result<Vec<JobRecord>, StorageError>> + Send + '_;

    /// Saves a job if nobody saved it since it was read.
    ///
    /// # Parameters:
    /// - `job`: the row as read and changed.
    ///
    /// # Returns
    /// Whether it was saved.
    ///
    /// # Errors
    /// The store's failure.
    fn save_job(&self, job: JobRecord) -> impl Future<Output = Result<bool, StorageError>> + Send + '_;

    /// Inserts a runner.
    ///
    /// # Parameters:
    /// - `runner`: the row.
    ///
    /// # Errors
    /// [`StorageError::Conflict`] when the owner has a runner of that name.
    fn insert_runner(&self, runner: RunnerRecord) -> impl Future<Output = Result<(), StorageError>> + Send + '_;

    /// A runner.
    ///
    /// # Parameters:
    /// - `id`: the runner.
    ///
    /// # Returns
    /// The row, or `None`.
    ///
    /// # Errors
    /// The store's failure.
    fn runner(&self, id: u64) -> impl Future<Output = Result<Option<RunnerRecord>, StorageError>> + Send + '_;

    /// The runner with an OAuth client id.
    ///
    /// # Parameters:
    /// - `client_id`: the client id.
    ///
    /// # Returns
    /// The row, or `None`.
    ///
    /// # Errors
    /// The store's failure.
    fn runner_by_client(&self, client_id: &Guid) -> impl Future<Output = Result<Option<RunnerRecord>, StorageError>> + Send + '_;

    /// The runners of an owner, by id.
    ///
    /// # Parameters:
    /// - `owner`: the owner.
    ///
    /// # Returns
    /// The rows.
    ///
    /// # Errors
    /// The store's failure.
    fn runners(&self, owner: RunnerOwner) -> impl Future<Output = Result<Vec<RunnerRecord>, StorageError>> + Send + '_;

    /// Saves a runner if nobody saved it since it was read
    /// (`version_row`).
    ///
    /// # Parameters:
    /// - `runner`: the row as read and changed.
    ///
    /// # Returns
    /// Whether it was saved.
    ///
    /// # Errors
    /// The store's failure.
    fn save_runner(&self, runner: RunnerRecord) -> impl Future<Output = Result<bool, StorageError>> + Send + '_;

    /// Deletes a runner with its sessions.
    ///
    /// # Parameters:
    /// - `id`: the runner.
    ///
    /// # Returns
    /// Whether it existed.
    ///
    /// # Errors
    /// The store's failure.
    fn delete_runner(&self, id: u64) -> impl Future<Output = Result<bool, StorageError>> + Send + '_;

    /// The runner groups of an owner (the default group is implied).
    ///
    /// # Parameters:
    /// - `owner`: the owner.
    ///
    /// # Returns
    /// The stored groups, by id.
    ///
    /// # Errors
    /// The store's failure.
    fn groups(&self, owner: RunnerOwner) -> impl Future<Output = Result<Vec<RunnerGroup>, StorageError>> + Send + '_;

    /// Creates or replaces a group, keyed by (owner, id).
    ///
    /// # Parameters:
    /// - `group`: the group.
    ///
    /// # Errors
    /// The store's failure.
    fn save_group(&self, group: RunnerGroup) -> impl Future<Output = Result<(), StorageError>> + Send + '_;

    /// Deletes a group.
    ///
    /// # Parameters:
    /// - `owner`: the owner.
    /// - `id`: the group.
    ///
    /// # Returns
    /// Whether it existed.
    ///
    /// # Errors
    /// The store's failure.
    fn delete_group(&self, owner: RunnerOwner, id: u64) -> impl Future<Output = Result<bool, StorageError>> + Send + '_;

    /// Replaces the runner's sessions with this one.
    ///
    /// # Parameters:
    /// - `session`: the new session.
    ///
    /// # Errors
    /// The store's failure.
    fn put_session(&self, session: SessionRecord) -> impl Future<Output = Result<(), StorageError>> + Send + '_;

    /// A session.
    ///
    /// # Parameters:
    /// - `id`: the session id.
    ///
    /// # Returns
    /// The row, or `None`.
    ///
    /// # Errors
    /// The store's failure.
    fn session(&self, id: &Guid) -> impl Future<Output = Result<Option<SessionRecord>, StorageError>> + Send + '_;

    /// Deletes a session.
    ///
    /// # Parameters:
    /// - `id`: the session id.
    ///
    /// # Errors
    /// The store's failure.
    fn delete_session(&self, id: &Guid) -> impl Future<Output = Result<(), StorageError>> + Send + '_;

    /// Stores a credential.
    ///
    /// # Parameters:
    /// - `record`: the digest and what it grants.
    ///
    /// # Errors
    /// The store's failure.
    fn insert_credential(&self, record: CredentialRecord) -> impl Future<Output = Result<(), StorageError>> + Send + '_;

    /// The credential with a digest.
    ///
    /// # Parameters:
    /// - `digest`: [`crate::crypto::TokenDigest`] of the presented token.
    ///
    /// # Returns
    /// The row, or `None`.
    ///
    /// # Errors
    /// The store's failure.
    fn credential(&self, digest: &str) -> impl Future<Output = Result<Option<CredentialRecord>, StorageError>> + Send + '_;

    /// Revokes the credentials matching a predicate on their kind (the
    /// runtime token of a job, every token of a runner).
    ///
    /// # Parameters:
    /// - `kind`: the exact kind to revoke.
    ///
    /// # Returns
    /// How many were revoked.
    ///
    /// # Errors
    /// The store's failure.
    fn revoke_credentials(&self, kind: crate::model::CredentialKind) -> impl Future<Output = Result<u64, StorageError>> + Send + '_;

    /// Revokes one credential (single-use tokens).
    ///
    /// # Parameters:
    /// - `digest`: the credential.
    ///
    /// # Returns
    /// Whether it was usable before (only one caller wins).
    ///
    /// # Errors
    /// The store's failure.
    fn revoke_credential(&self, digest: &str) -> impl Future<Output = Result<bool, StorageError>> + Send + '_;

    /// Deletes credentials that expired before `before`.
    ///
    /// # Parameters:
    /// - `before`: the cut-off.
    ///
    /// # Errors
    /// The store's failure.
    fn purge_credentials(&self, before: Timestamp) -> impl Future<Output = Result<(), StorageError>> + Send + '_;

    /// Records a review of pending deployments.
    ///
    /// # Parameters:
    /// - `approval`: the review.
    ///
    /// # Errors
    /// The store's failure.
    fn insert_approval(&self, approval: ApprovalRecord) -> impl Future<Output = Result<(), StorageError>> + Send + '_;

    /// The reviews of a run, oldest first.
    ///
    /// # Parameters:
    /// - `run_id`: the run.
    ///
    /// # Returns
    /// The rows.
    ///
    /// # Errors
    /// The store's failure.
    fn approvals(&self, run_id: u64) -> impl Future<Output = Result<Vec<ApprovalRecord>, StorageError>> + Send + '_;

    /// A sealed key (the OIDC signing key, a secrets decryption key),
    /// storing `candidate` when the name has none.
    ///
    /// # Parameters:
    /// - `name`: the key's name (`oidc`, `secrets:<owner>`).
    /// - `candidate`: a freshly sealed key, used only if none is stored.
    ///
    /// # Returns
    /// The stored sealed key (the candidate or an earlier one).
    ///
    /// # Errors
    /// The store's failure.
    fn sealed_key(&self, name: String, candidate: Vec<u8>) -> impl Future<Output = Result<Vec<u8>, StorageError>> + Send + '_;
}

#[derive(Default)]
struct Tables {
    seq: BTreeMap<Sequence, u64>,
    run_numbers: BTreeMap<u64, u64>,
    workflows: BTreeMap<u64, WorkflowRecord>,
    runs: BTreeMap<u64, RunRecord>,
    jobs: BTreeMap<u64, JobRecord>,
    runners: BTreeMap<u64, RunnerRecord>,
    groups: BTreeMap<(RunnerOwnerKey, u64), RunnerGroup>,
    sessions: BTreeMap<String, SessionRecord>,
    credentials: BTreeMap<String, CredentialRecord>,
    approvals: Vec<ApprovalRecord>,
    keys: BTreeMap<String, Vec<u8>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct RunnerOwnerKey(u8, u64);

impl From<RunnerOwner> for RunnerOwnerKey {
    fn from(o: RunnerOwner) -> Self {
        match o {
            RunnerOwner::Repository(id) => Self(0, id),
            RunnerOwner::Organization(id) => Self(1, id),
            RunnerOwner::Enterprise(id) => Self(2, id),
        }
    }
}

/// The in-memory [`EngineStore`]: one mutex over every table, so each
/// call is atomic.
#[derive(Default)]
pub struct MemEngineStore {
    t: Mutex<Tables>,
}

impl MemEngineStore {
    fn with<R>(&self, f: impl FnOnce(&mut Tables) -> R) -> R {
        f(&mut self.t.lock().unwrap_or_else(|e| e.into_inner()))
    }
}

impl EngineStore for MemEngineStore {
    fn next_id(&self, seq: Sequence) -> impl Future<Output = Result<u64, StorageError>> + Send + '_ {
        ready(Ok(self.with(|t| {
            let floor = if seq == Sequence::Group { gitvault_actions::runners::DEFAULT_GROUP_ID } else { 0 };
            let v = t.seq.entry(seq).or_insert(floor);
            *v += 1;
            *v
        })))
    }

    fn next_run_number(&self, workflow_id: u64) -> impl Future<Output = Result<u64, StorageError>> + Send + '_ {
        ready(Ok(self.with(|t| {
            let v = t.run_numbers.entry(workflow_id).or_insert(0);
            *v += 1;
            *v
        })))
    }

    fn workflows(&self, repo: u64) -> impl Future<Output = Result<Vec<WorkflowRecord>, StorageError>> + Send + '_ {
        ready(Ok(self.with(|t| t.workflows.values().filter(|w| w.repository_id == repo).cloned().collect())))
    }

    fn upsert_workflow(&self, row: WorkflowRecord) -> impl Future<Output = Result<WorkflowRecord, StorageError>> + Send + '_ {
        ready(Ok(self.with(|t| {
            if let Some(w) = t.workflows.values_mut().find(|w| w.repository_id == row.repository_id && w.path == row.path) {
                w.name = row.name;
                w.updated_at = row.updated_at;
                return w.clone();
            }
            t.workflows.insert(row.id, row.clone());
            row
        })))
    }

    fn insert_run(&self, run: RunRecord, jobs: Vec<JobRecord>) -> impl Future<Output = Result<(), StorageError>> + Send + '_ {
        self.with(|t| {
            t.runs.insert(run.id, run);
            for j in jobs {
                t.jobs.insert(j.id, j);
            }
        });
        ready(Ok(()))
    }

    fn run(&self, run_id: u64) -> impl Future<Output = Result<Option<RunRecord>, StorageError>> + Send + '_ {
        ready(Ok(self.with(|t| t.runs.get(&run_id).cloned())))
    }

    fn runs(&self, repo: u64) -> impl Future<Output = Result<Vec<RunRecord>, StorageError>> + Send + '_ {
        ready(Ok(self.with(|t| t.runs.values().rev().filter(|r| r.repository_id == repo).cloned().collect())))
    }

    fn save_run(&self, mut run: RunRecord) -> impl Future<Output = Result<bool, StorageError>> + Send + '_ {
        ready(Ok(self.with(|t| match t.runs.get(&run.id) {
            Some(cur) if cur.version == run.version => {
                run.version += 1;
                t.runs.insert(run.id, run);
                true
            }
            _ => false,
        })))
    }

    fn delete_run(&self, run_id: u64) -> impl Future<Output = Result<bool, StorageError>> + Send + '_ {
        ready(Ok(self.with(|t| {
            t.jobs.retain(|_, j| j.run_id != run_id);
            t.runs.remove(&run_id).is_some()
        })))
    }

    fn insert_jobs(&self, jobs: Vec<JobRecord>) -> impl Future<Output = Result<(), StorageError>> + Send + '_ {
        self.with(|t| {
            for j in jobs {
                t.jobs.insert(j.id, j);
            }
        });
        ready(Ok(()))
    }

    fn job(&self, job_id: u64) -> impl Future<Output = Result<Option<JobRecord>, StorageError>> + Send + '_ {
        ready(Ok(self.with(|t| t.jobs.get(&job_id).cloned())))
    }

    fn job_by_external(&self, external_id: &Guid) -> impl Future<Output = Result<Option<JobRecord>, StorageError>> + Send + '_ {
        ready(Ok(self.with(|t| t.jobs.values().find(|j| &j.external_id == external_id).cloned())))
    }

    fn jobs_of_run(&self, run_id: u64) -> impl Future<Output = Result<Vec<JobRecord>, StorageError>> + Send + '_ {
        ready(Ok(self.with(|t| t.jobs.values().filter(|j| j.run_id == run_id).cloned().collect())))
    }

    fn open_jobs(&self) -> impl Future<Output = Result<Vec<JobRecord>, StorageError>> + Send + '_ {
        ready(Ok(self.with(|t| t.jobs.values().filter(|j| !j.completed()).cloned().collect())))
    }

    fn save_job(&self, mut job: JobRecord) -> impl Future<Output = Result<bool, StorageError>> + Send + '_ {
        ready(Ok(self.with(|t| match t.jobs.get(&job.id) {
            Some(cur) if cur.version == job.version => {
                job.version += 1;
                t.jobs.insert(job.id, job);
                true
            }
            _ => false,
        })))
    }

    fn insert_runner(&self, runner: RunnerRecord) -> impl Future<Output = Result<(), StorageError>> + Send + '_ {
        ready(self.with(|t| {
            if t.runners.values().any(|r| r.owner == runner.owner && r.name.eq_ignore_ascii_case(&runner.name)) {
                return Err(StorageError::Conflict { table: "actions_engine_runners" });
            }
            t.runners.insert(runner.id, runner);
            Ok(())
        }))
    }

    fn runner(&self, id: u64) -> impl Future<Output = Result<Option<RunnerRecord>, StorageError>> + Send + '_ {
        ready(Ok(self.with(|t| t.runners.get(&id).cloned())))
    }

    fn runner_by_client(&self, client_id: &Guid) -> impl Future<Output = Result<Option<RunnerRecord>, StorageError>> + Send + '_ {
        ready(Ok(self.with(|t| t.runners.values().find(|r| &r.client_id == client_id).cloned())))
    }

    fn runners(&self, owner: RunnerOwner) -> impl Future<Output = Result<Vec<RunnerRecord>, StorageError>> + Send + '_ {
        ready(Ok(self.with(|t| t.runners.values().filter(|r| r.owner == owner).cloned().collect())))
    }

    fn save_runner(&self, mut runner: RunnerRecord) -> impl Future<Output = Result<bool, StorageError>> + Send + '_ {
        ready(Ok(self.with(|t| match t.runners.get(&runner.id) {
            Some(cur) if cur.version_row == runner.version_row => {
                runner.version_row += 1;
                t.runners.insert(runner.id, runner);
                true
            }
            _ => false,
        })))
    }

    fn delete_runner(&self, id: u64) -> impl Future<Output = Result<bool, StorageError>> + Send + '_ {
        ready(Ok(self.with(|t| {
            t.sessions.retain(|_, s| s.runner_id != id);
            t.runners.remove(&id).is_some()
        })))
    }

    fn groups(&self, owner: RunnerOwner) -> impl Future<Output = Result<Vec<RunnerGroup>, StorageError>> + Send + '_ {
        let k = RunnerOwnerKey::from(owner);
        ready(Ok(self.with(|t| t.groups.iter().filter(|((o, _), _)| *o == k).map(|(_, g)| g.clone()).collect())))
    }

    fn save_group(&self, group: RunnerGroup) -> impl Future<Output = Result<(), StorageError>> + Send + '_ {
        self.with(|t| t.groups.insert((group.owner.into(), group.id), group));
        ready(Ok(()))
    }

    fn delete_group(&self, owner: RunnerOwner, id: u64) -> impl Future<Output = Result<bool, StorageError>> + Send + '_ {
        ready(Ok(self.with(|t| t.groups.remove(&(owner.into(), id)).is_some())))
    }

    fn put_session(&self, session: SessionRecord) -> impl Future<Output = Result<(), StorageError>> + Send + '_ {
        self.with(|t| {
            t.sessions.retain(|_, s| s.runner_id != session.runner_id);
            t.sessions.insert(session.id.as_str().to_owned(), session);
        });
        ready(Ok(()))
    }

    fn session(&self, id: &Guid) -> impl Future<Output = Result<Option<SessionRecord>, StorageError>> + Send + '_ {
        ready(Ok(self.with(|t| t.sessions.get(id.as_str()).cloned())))
    }

    fn delete_session(&self, id: &Guid) -> impl Future<Output = Result<(), StorageError>> + Send + '_ {
        self.with(|t| t.sessions.remove(id.as_str()));
        ready(Ok(()))
    }

    fn insert_credential(&self, record: CredentialRecord) -> impl Future<Output = Result<(), StorageError>> + Send + '_ {
        self.with(|t| t.credentials.insert(record.digest.clone(), record));
        ready(Ok(()))
    }

    fn credential(&self, digest: &str) -> impl Future<Output = Result<Option<CredentialRecord>, StorageError>> + Send + '_ {
        ready(Ok(self.with(|t| t.credentials.get(digest).cloned())))
    }

    fn revoke_credentials(&self, kind: crate::model::CredentialKind) -> impl Future<Output = Result<u64, StorageError>> + Send + '_ {
        ready(Ok(self.with(|t| {
            let mut n = 0;
            for c in t.credentials.values_mut().filter(|c| c.kind == kind && !c.revoked) {
                c.revoked = true;
                n += 1;
            }
            n
        })))
    }

    fn revoke_credential(&self, digest: &str) -> impl Future<Output = Result<bool, StorageError>> + Send + '_ {
        ready(Ok(self.with(|t| match t.credentials.get_mut(digest) {
            Some(c) if !c.revoked => {
                c.revoked = true;
                true
            }
            _ => false,
        })))
    }

    fn purge_credentials(&self, before: Timestamp) -> impl Future<Output = Result<(), StorageError>> + Send + '_ {
        self.with(|t| t.credentials.retain(|_, c| c.expires_at >= before));
        ready(Ok(()))
    }

    fn insert_approval(&self, approval: ApprovalRecord) -> impl Future<Output = Result<(), StorageError>> + Send + '_ {
        self.with(|t| t.approvals.push(approval));
        ready(Ok(()))
    }

    fn approvals(&self, run_id: u64) -> impl Future<Output = Result<Vec<ApprovalRecord>, StorageError>> + Send + '_ {
        ready(Ok(self.with(|t| t.approvals.iter().filter(|a| a.run_id == run_id).cloned().collect())))
    }

    fn sealed_key(&self, name: String, candidate: Vec<u8>) -> impl Future<Output = Result<Vec<u8>, StorageError>> + Send + '_ {
        ready(Ok(self.with(|t| t.keys.entry(name).or_insert(candidate).clone())))
    }
}
