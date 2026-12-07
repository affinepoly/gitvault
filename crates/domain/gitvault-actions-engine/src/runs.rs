//! The run lifecycle: creating runs, moving jobs along as their needs
//! finish (job conditions, environment gates), cancelling, re-running and
//! approving runs, and the periodic sweep (lapsed offers, lost runners,
//! wait timers).

use std::collections::BTreeMap;

use gitvault_actions::run::{ActionRequiredReason, Conclusion, Status};
use gitvault_actions::Timestamp;
use gitvault_environments::{Environment, Rule};
use serde_json::{json, Value};

use crate::crypto::Guid;
use crate::message::JobMessage;
use crate::engine::{Engine, NeedsStatus};
use crate::error::EngineError;
use crate::model::{
    ApprovalRecord, CredentialKind, JobPlan, JobRecord, LogKey, PendingGate, PullRequestFacts, RunRecord, RunTrust, WorkflowRecord,
};
use crate::ports::{EngineHost, LogStore};
use crate::store::{EngineStore, Sequence};

/// A job of a new run.
#[derive(Clone, Debug, PartialEq)]
pub struct NewJob {
    /// The job id in the workflow.
    pub key: String,
    /// The display name.
    pub name: String,
    /// Keys of the jobs it needs.
    pub needs: Vec<String>,
    /// `runs-on` labels.
    pub labels: Vec<String>,
    /// What it runs.
    pub plan: JobPlan,
}

/// A run to create.
#[derive(Clone, Debug, PartialEq)]
pub struct NewRun {
    /// The repository.
    pub repository_id: u64,
    /// `.github/workflows/<file>`.
    pub workflow_path: String,
    /// The workflow name.
    pub name: String,
    /// The event.
    pub event: String,
    /// The commit.
    pub head_sha: String,
    /// The branch.
    pub head_branch: Option<String>,
    /// The full ref.
    pub git_ref: String,
    /// The title the run list shows.
    pub display_title: String,
    /// The user the run acts for.
    pub actor_id: u64,
    /// The user who caused it.
    pub triggering_actor_id: u64,
    /// Where the head commit lives.
    pub head_repository_id: u64,
    /// The pull request, for pull request events.
    pub pull_request: Option<PullRequestFacts>,
    /// `github.event`.
    pub event_payload: Value,
    /// `inputs`.
    pub inputs: Value,
    /// The commit the workflow was read from.
    pub workflow_sha: String,
    /// The jobs.
    pub jobs: Vec<NewJob>,
    /// The workflow file is invalid: the run fails at once with this reason.
    pub startup_failure: Option<String>,
}

/// A deployment review (`POST .../pending_deployments`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Review {
    /// The environments reviewed.
    pub environment_ids: Vec<u64>,
    /// Approve (else reject).
    pub approve: bool,
    /// The reviewer's comment.
    pub comment: String,
}

/// Branch and tag patterns of deployment policies (`File.fnmatch` with
/// `**` crossing `/`): matched without backtracking blow-ups.
pub struct RefPattern;

impl RefPattern {
    /// Whether `name` matches `pattern`.
    ///
    /// # Parameters:
    /// - `pattern`: `*` (no `/`), `**` (anything), `?` (one character but `/`).
    /// - `name`: the branch or tag name.
    ///
    /// # Returns
    /// Whether it matches.
    pub fn matches(pattern: &str, name: &str) -> bool {
        #[derive(Clone, Copy, PartialEq)]
        enum Tok {
            Char(char),
            Any,
            Star,
            DoubleStar,
        }
        let mut toks = Vec::new();
        let mut it = pattern.chars().peekable();
        while let Some(c) = it.next() {
            match c {
                '*' if it.peek() == Some(&'*') => {
                    it.next();
                    toks.push(Tok::DoubleStar);
                }
                '*' => toks.push(Tok::Star),
                '?' => toks.push(Tok::Any),
                c => toks.push(Tok::Char(c)),
            }
        }
        let s: Vec<char> = name.chars().collect();
        // reach[i]: the pattern prefix matches s[..i].
        let mut reach = vec![false; s.len() + 1];
        reach[0] = true;
        for t in toks {
            let mut next = vec![false; s.len() + 1];
            match t {
                Tok::Star | Tok::DoubleStar => {
                    for i in 0..=s.len() {
                        if reach[i] || (i > 0 && next[i - 1] && (t == Tok::DoubleStar || s[i - 1] != '/')) {
                            next[i] = true;
                        }
                    }
                }
                Tok::Any => {
                    for i in 1..=s.len() {
                        next[i] = reach[i - 1] && s[i - 1] != '/';
                    }
                }
                Tok::Char(c) => {
                    for i in 1..=s.len() {
                        next[i] = reach[i - 1] && s[i - 1] == c;
                    }
                }
            }
            reach = next;
        }
        reach[s.len()]
    }
}

impl<S: EngineStore, L: LogStore> Engine<S, L> {
    /// Creates a run and queues the jobs that can start.
    ///
    /// # Parameters:
    /// - `host`: the application.
    /// - `new`: the run.
    ///
    /// # Returns
    /// The run.
    ///
    /// # Errors
    /// [`EngineError::NotFound`] when the repository is gone, the store's
    /// failure otherwise.
    pub async fn create_run<H: EngineHost>(&self, host: &H, new: NewRun) -> Result<RunRecord, EngineError> {
        let repo = host.repo_facts(new.repository_id).await.ok_or(EngineError::NotFound)?;
        let settings = host.settings(&repo).await;
        let now = self.now();
        let from_fork = new.pull_request.as_ref().is_some_and(|p| p.from_fork);
        let trust = RunTrust::for_run(&repo, &settings, from_fork);
        let needs_approval = from_fork && settings.fork_approval_required && !host.user_can_write(&repo, new.triggering_actor_id).await;
        let workflow = self.workflow_for(repo.id, &new.workflow_path, &new.name).await?;
        let id = self.store.next_id(Sequence::Run).await?;
        let run = RunRecord {
            id,
            repository_id: repo.id,
            workflow_id: workflow.id,
            workflow_path: new.workflow_path,
            name: new.name,
            run_number: self.store.next_run_number(workflow.id).await?,
            attempt: 1,
            event: new.event,
            head_sha: new.head_sha,
            head_branch: new.head_branch,
            git_ref: new.git_ref,
            display_title: new.display_title,
            actor_id: new.actor_id,
            triggering_actor_id: new.triggering_actor_id,
            status: if needs_approval { Status::Completed } else { Status::Queued },
            conclusion: needs_approval.then_some(Conclusion::ActionRequired),
            created_at: now,
            updated_at: now,
            run_started_at: Some(now),
            cancelled_at: None,
            check_suite_id: id,
            head_repository_id: new.head_repository_id,
            pull_request: new.pull_request,
            trust,
            action_required_reason: needs_approval.then_some(ActionRequiredReason::UntrustedWorkflow),
            plan_id: Guid::random()?,
            event_payload: new.event_payload,
            inputs: new.inputs,
            workflow_sha: new.workflow_sha,
            logs_deleted: false,
            failure: None,
            version: 0,
        };
        let mut run = run;
        if let Some(reason) = new.startup_failure {
            run.status = Status::Completed;
            run.conclusion = Some(Conclusion::StartupFailure);
            run.action_required_reason = None;
            run.failure = Some(reason);
            self.store.insert_run(run.clone(), vec![]).await?;
            return Ok(run);
        }
        let mut jobs = Vec::new();
        for j in new.jobs {
            jobs.push(self.new_job_row(&run, j).await?);
        }
        self.store.insert_run(run.clone(), jobs).await?;
        if !needs_approval {
            self.advance_run(host, run.id).await?;
        }
        Ok(self.store.run(run.id).await?.unwrap_or(run))
    }

    async fn workflow_for(&self, repo: u64, path: &str, name: &str) -> Result<WorkflowRecord, EngineError> {
        if let Some(w) = self.store.workflows(repo).await?.into_iter().find(|w| w.path == path) {
            if w.name == name {
                return Ok(w);
            }
        }
        let now = self.now();
        Ok(self
            .store
            .upsert_workflow(WorkflowRecord {
                id: self.store.next_id(Sequence::Workflow).await?,
                repository_id: repo,
                path: path.to_owned(),
                name: name.to_owned(),
                created_at: now,
                updated_at: now,
            })
            .await?)
    }

    async fn new_job_row(&self, run: &RunRecord, j: NewJob) -> Result<JobRecord, EngineError> {
        Ok(JobRecord {
            id: self.store.next_id(Sequence::Job).await?,
            run_id: run.id,
            repository_id: run.repository_id,
            attempt: run.attempt,
            key: j.key,
            name: j.name,
            needs: j.needs,
            status: Status::Pending,
            conclusion: None,
            created_at: self.now(),
            started_at: None,
            completed_at: None,
            labels: j.labels,
            runner: None,
            plan: j.plan,
            external_id: Guid::random()?,
            timeline_id: Guid::random()?,
            request_id: self.store.next_id(Sequence::Request).await?,
            assignment: None,
            locked_until: None,
            steps: vec![],
            outputs: BTreeMap::new(),
            gate: None,
            cancel_requested: false,
            job_token: None,
            failure: None,
            reused: false,
            version: 0,
        })
    }

    /// The jobs of a run's latest attempt.
    ///
    /// # Parameters:
    /// - `run`: the run.
    ///
    /// # Returns
    /// The jobs, by id.
    ///
    /// # Errors
    /// The store's failure.
    pub async fn current_jobs(&self, run: &RunRecord) -> Result<Vec<JobRecord>, EngineError> {
        Ok(self.store.jobs_of_run(run.id).await?.into_iter().filter(|j| j.attempt == run.attempt).collect())
    }

    /// Finishes a job the server decides (skipped, cancelled, failed).
    pub(crate) async fn finish_job<H: EngineHost>(
        &self,
        host: &H,
        mut job: JobRecord,
        conclusion: Conclusion,
        failure: Option<String>,
    ) -> Result<bool, EngineError> {
        let now = self.now();
        let token = job.job_token.take();
        job.status = Status::Completed;
        job.conclusion = Some(conclusion);
        job.completed_at = Some(now);
        job.assignment = None;
        job.locked_until = None;
        if failure.is_some() {
            job.failure = failure.clone();
        }
        let runner = job.runner.as_ref().map(|r| r.id);
        let id = job.id;
        if !self.store.save_job(job).await? {
            return Ok(false);
        }
        if let Some(msg) = failure {
            self.logs.write(&LogKey::Job { job_id: id }, format!("{}Z ##[error]{msg}\n", JobMessage::time(now).trim_end_matches('Z')).into_bytes(), true).await?;
        }
        self.end_job_credentials(host, id, token, runner).await?;
        Ok(true)
    }

    /// Revokes a finished job's tokens and frees its runner.
    pub(crate) async fn end_job_credentials<H: EngineHost>(&self, host: &H, job_id: u64, token: Option<u64>, runner: Option<u64>) -> Result<(), EngineError> {
        self.store.revoke_credentials(CredentialKind::JobRuntime { job_id }).await?;
        if let Some(handle) = token {
            host.revoke_job_token(handle).await;
        }
        if let Some(rid) = runner {
            for _ in 0..8 {
                let Some(mut r) = self.store.runner(rid).await? else { break };
                if r.busy_job != Some(job_id) {
                    break;
                }
                r.busy_job = None;
                if r.ephemeral {
                    r.retired = true;
                }
                let ephemeral = r.ephemeral;
                if self.store.save_runner(r).await? {
                    if ephemeral {
                        self.store.revoke_credentials(CredentialKind::RunnerAccess { runner_id: rid }).await?;
                    }
                    break;
                }
            }
        }
        self.wake_runners();
        Ok(())
    }

    /// Moves a run along: decides jobs whose needs finished, then sets
    /// the run's status and conclusion.
    ///
    /// # Parameters:
    /// - `host`: the application.
    /// - `run_id`: the run.
    ///
    /// # Errors
    /// The store's failure.
    pub async fn advance_run<H: EngineHost>(&self, host: &H, run_id: u64) -> Result<(), EngineError> {
        for _ in 0..16 {
            let Some(run) = self.store.run(run_id).await? else { return Ok(()) };
            if run.action_required_reason.is_some() {
                return Ok(());
            }
            let jobs = self.current_jobs(&run).await?;
            let mut changed = false;
            let mut retry = false;
            for job in jobs.iter().filter(|j| j.status == Status::Pending) {
                let needs: Vec<&JobRecord> = jobs.iter().filter(|n| job.needs.contains(&n.key)).collect();
                if needs.iter().any(|n| !n.completed()) {
                    continue;
                }
                let ok = self.decide_job(host, &run, job.clone(), &needs).await?;
                changed = true;
                retry |= !ok;
            }
            if retry {
                continue;
            }
            if changed {
                // Decisions can unblock more jobs (skips cascade).
                continue;
            }
            return self.settle_run(run, &jobs).await;
        }
        Err(EngineError::conflict("The run changed; try again"))
    }

    async fn decide_job<H: EngineHost>(&self, host: &H, run: &RunRecord, mut job: JobRecord, needs: &[&JobRecord]) -> Result<bool, EngineError> {
        if let Some(reason) = job.plan.unsupported.clone() {
            return self.finish_job(host, job, Conclusion::Failure, Some(reason)).await;
        }
        let status = NeedsStatus {
            all_succeeded: needs.iter().all(|n| n.result() == "success"),
            any_failed: needs.iter().any(|n| n.result() == "failure"),
            cancelled: run.cancelled_at.is_some(),
        };
        let contexts = json!({
            "github": { "event_name": run.event, "ref": run.git_ref, "sha": run.head_sha, "event": run.event_payload,
                        "head_ref": run.pull_request.as_ref().map(|p| p.head_ref.clone()).unwrap_or_default(),
                        "base_ref": run.pull_request.as_ref().map(|p| p.base_ref.clone()).unwrap_or_default(),
                        "run_attempt": run.attempt.to_string(), "workflow": run.name },
            "needs": Self::needs_context(needs),
            "inputs": run.inputs,
        });
        match self.conditions.evaluate(job.plan.condition.as_deref(), &contexts, status) {
            Err(msg) => return self.finish_job(host, job, Conclusion::Failure, Some(msg)).await,
            Ok(false) => return self.finish_job(host, job, Conclusion::Skipped, None).await,
            Ok(true) => {}
        }
        if status.cancelled {
            return self.finish_job(host, job, Conclusion::Cancelled, None).await;
        }
        if let Some(env_name) = job.plan.environment.clone() {
            let env = match host.environment(run.repository_id, env_name.clone()).await {
                Ok(e) => e,
                Err(e) => return self.finish_job(host, job, Conclusion::Failure, Some(e.public_message())).await,
            };
            if !self.ref_may_deploy(host, run, &env).await {
                let target = run.head_branch.clone().unwrap_or_else(|| run.git_ref.clone());
                let msg = format!("Branch \"{target}\" is not allowed to deploy to {} due to environment protection rules.", env.name);
                return self.finish_job(host, job, Conclusion::Failure, Some(msg)).await;
            }
            let now = self.now();
            let mut gate = PendingGate {
                environment_id: env.id,
                environment_name: env.name.clone(),
                wait_until: None,
                wait_started_at: None,
                reviewers: vec![],
                prevent_self_review: false,
                approved: false,
            };
            for g in &env.gates {
                match &g.rule {
                    Rule::WaitTimer { minutes } if *minutes > 0 => {
                        gate.wait_started_at = Some(now);
                        gate.wait_until = Some(now + i64::from(*minutes) * 60);
                    }
                    Rule::RequiredReviewers { reviewers, prevent_self_review } if !reviewers.is_empty() => {
                        gate.reviewers = reviewers.clone();
                        gate.prevent_self_review = *prevent_self_review;
                    }
                    _ => {}
                }
            }
            if gate.wait_until.is_some() || !gate.reviewers.is_empty() {
                job.status = Status::Waiting;
                job.gate = Some(gate);
                return self.store.save_job(job).await.map_err(Into::into);
            }
            job.gate = Some(gate);
        }
        job.status = Status::Queued;
        let saved = self.store.save_job(job).await?;
        self.wake_runners();
        Ok(saved)
    }

    /// The `needs` context of a job (plain JSON).
    pub(crate) fn needs_context(needs: &[&JobRecord]) -> Value {
        let mut out = serde_json::Map::new();
        for n in needs {
            let entry = out.entry(n.key.clone()).or_insert_with(|| json!({ "result": n.result(), "outputs": {} }));
            // Matrix jobs: any failure wins, outputs of the last one.
            if n.result() != "success" && entry["result"] == "success" {
                entry["result"] = json!(n.result());
            }
            for (k, v) in &n.outputs {
                entry["outputs"][k] = json!(v);
            }
        }
        Value::Object(out)
    }

    async fn ref_may_deploy<H: EngineHost>(&self, host: &H, run: &RunRecord, env: &Environment) -> bool {
        let Some(Rule::BranchPolicy { protected_branches, policies }) =
            env.gates.iter().map(|g| &g.rule).find(|r| matches!(r, Rule::BranchPolicy { .. }))
        else {
            return true;
        };
        let (name, is_tag) = match run.git_ref.strip_prefix("refs/tags/") {
            Some(t) => (t.to_owned(), true),
            None => (run.head_branch.clone().unwrap_or_else(|| run.git_ref.trim_start_matches("refs/heads/").to_owned()), false),
        };
        if run.pull_request.is_some() && run.event == "pull_request" {
            // Pull request runs deploy from the merge ref, which no policy names.
            return false;
        }
        if *protected_branches {
            return !is_tag && host.branch_protected(run.repository_id, name).await;
        }
        policies.iter().any(|p| p.is_tag() == is_tag && RefPattern::matches(p.name(), &name))
    }

    async fn settle_run(&self, mut run: RunRecord, jobs: &[JobRecord]) -> Result<(), EngineError> {
        let (status, conclusion) = if jobs.iter().all(JobRecord::completed) {
            let failed = jobs.iter().any(|j| j.conclusion == Some(Conclusion::Failure) && !j.plan.continue_on_error);
            let timed_out = jobs.iter().any(|j| j.conclusion == Some(Conclusion::TimedOut));
            let cancelled = run.cancelled_at.is_some() || jobs.iter().any(|j| j.conclusion == Some(Conclusion::Cancelled));
            let c = if failed {
                Conclusion::Failure
            } else if timed_out {
                Conclusion::TimedOut
            } else if cancelled {
                Conclusion::Cancelled
            } else if !jobs.is_empty() && jobs.iter().all(|j| j.conclusion == Some(Conclusion::Skipped)) {
                Conclusion::Skipped
            } else {
                Conclusion::Success
            };
            (Status::Completed, Some(c))
        } else if jobs.iter().any(|j| !j.reused && (j.started_at.is_some() || j.completed())) {
            (Status::InProgress, None)
        } else if jobs.iter().any(|j| j.status == Status::Waiting) {
            (Status::Waiting, None)
        } else {
            (Status::Queued, None)
        };
        if run.status == status && run.conclusion == conclusion {
            return Ok(());
        }
        run.status = status;
        run.conclusion = conclusion;
        run.updated_at = self.now();
        self.store.save_run(run).await?;
        Ok(())
    }

    /// Cancels a run: jobs that have not started end as cancelled; running
    /// jobs are told to stop (or, with `force`, ended at once).
    ///
    /// # Parameters:
    /// - `host`: the application.
    /// - `run_id`: the run.
    /// - `force`: end running jobs without waiting for their runners.
    ///
    /// # Errors
    /// [`EngineError::Conflict`] when the run already completed.
    pub async fn cancel_run<H: EngineHost>(&self, host: &H, run_id: u64, force: bool) -> Result<(), EngineError> {
        let mut run = self.store.run(run_id).await?.ok_or(EngineError::NotFound)?;
        if run.status == Status::Completed && !force {
            return Err(EngineError::conflict("Cannot cancel a workflow run that is completed."));
        }
        if run.cancelled_at.is_none() {
            run.cancelled_at = Some(self.now());
            if run.action_required_reason.take().is_some() {
                run.conclusion = None;
            }
            if !self.store.save_run(run.clone()).await? {
                return Err(EngineError::conflict("The run changed; try again"));
            }
        }
        for job in self.current_jobs(&run).await?.into_iter().filter(|j| !j.completed()) {
            self.request_cancel_job_record(host, job, force).await?;
        }
        self.advance_run(host, run_id).await
    }

    /// Cancels one job (a runner was deleted, or the run was cancelled).
    pub(crate) async fn request_cancel_job(&self, job_id: u64, force: bool) -> Result<(), EngineError> {
        for _ in 0..8 {
            let Some(mut job) = self.store.job(job_id).await? else { return Ok(()) };
            if job.completed() {
                return Ok(());
            }
            if force {
                job.status = Status::Completed;
                job.conclusion = Some(Conclusion::Cancelled);
                job.completed_at = Some(self.now());
            } else {
                job.cancel_requested = true;
            }
            if self.store.save_job(job).await? {
                self.store.revoke_credentials(CredentialKind::JobRuntime { job_id }).await?;
                self.wake_runners();
                return Ok(());
            }
        }
        Err(EngineError::conflict("The job changed; try again"))
    }

    async fn request_cancel_job_record<H: EngineHost>(&self, host: &H, job: JobRecord, force: bool) -> Result<(), EngineError> {
        let running = job.status == Status::InProgress;
        if running && !force {
            let mut job = job;
            job.cancel_requested = true;
            self.store.save_job(job).await?;
            self.wake_runners();
            return Ok(());
        }
        self.finish_job(host, job, Conclusion::Cancelled, None).await?;
        Ok(())
    }

    /// Re-runs a completed run as a new attempt.
    ///
    /// # Parameters:
    /// - `host`: the application.
    /// - `run_id`: the run.
    /// - `actor`: who asks (the new triggering actor).
    /// - `only`: re-run these jobs (and the jobs that need them) only;
    ///   `None` re-runs every job. Other jobs keep their results.
    ///
    /// # Returns
    /// The run.
    ///
    /// # Errors
    /// [`EngineError::Conflict`] when the run has not completed or waits
    /// for an approval.
    pub async fn rerun<H: EngineHost>(&self, host: &H, run_id: u64, actor: u64, only: Option<Vec<u64>>) -> Result<RunRecord, EngineError> {
        let mut run = self.store.run(run_id).await?.ok_or(EngineError::NotFound)?;
        if run.status != Status::Completed || run.action_required_reason.is_some() {
            return Err(EngineError::conflict("This workflow run is not completed"));
        }
        let old = self.current_jobs(&run).await?;
        let mut rerun_keys: Vec<String> = match &only {
            None => old.iter().map(|j| j.key.clone()).collect(),
            Some(ids) => old.iter().filter(|j| ids.contains(&j.id)).map(|j| j.key.clone()).collect(),
        };
        if rerun_keys.is_empty() {
            return Err(EngineError::NotFound);
        }
        // Jobs that need a re-run job run again too.
        loop {
            let more: Vec<String> = old
                .iter()
                .filter(|j| !rerun_keys.contains(&j.key) && j.needs.iter().any(|n| rerun_keys.contains(n)))
                .map(|j| j.key.clone())
                .collect();
            if more.is_empty() {
                break;
            }
            rerun_keys.extend(more);
        }
        run.attempt += 1;
        run.plan_id = Guid::random()?;
        run.status = Status::Queued;
        run.conclusion = None;
        run.cancelled_at = None;
        run.triggering_actor_id = actor;
        run.run_started_at = Some(self.now());
        run.updated_at = self.now();
        let mut jobs = Vec::new();
        for j in &old {
            let mut row = self
                .new_job_row(&run, NewJob { key: j.key.clone(), name: j.name.clone(), needs: j.needs.clone(), labels: j.labels.clone(), plan: j.plan.clone() })
                .await?;
            if !rerun_keys.contains(&j.key) {
                row.status = Status::Completed;
                row.conclusion = j.conclusion;
                row.started_at = j.started_at;
                row.completed_at = j.completed_at;
                row.outputs = j.outputs.clone();
                row.steps = j.steps.clone();
                row.runner = j.runner.clone();
                row.reused = true;
            }
            jobs.push(row);
        }
        if !self.store.save_run(run.clone()).await? {
            return Err(EngineError::conflict("The run changed; try again"));
        }
        self.store.insert_jobs(jobs).await?;
        self.advance_run(host, run_id).await?;
        Ok(self.store.run(run_id).await?.unwrap_or(run))
    }

    /// Approves a fork pull request run that waits for an approval.
    ///
    /// # Parameters:
    /// - `host`: the application.
    /// - `run_id`: the run.
    ///
    /// # Errors
    /// [`EngineError::Forbidden`] when the run does not wait for one.
    pub async fn approve_run<H: EngineHost>(&self, host: &H, run_id: u64) -> Result<(), EngineError> {
        let mut run = self.store.run(run_id).await?.ok_or(EngineError::NotFound)?;
        if run.action_required_reason.is_none() || run.cancelled_at.is_some() {
            return Err(EngineError::forbidden("This run is not from a fork pull request or has already been approved."));
        }
        run.action_required_reason = None;
        run.status = Status::Queued;
        run.conclusion = None;
        run.updated_at = self.now();
        if !self.store.save_run(run).await? {
            return Err(EngineError::conflict("The run changed; try again"));
        }
        self.advance_run(host, run_id).await
    }

    /// The jobs of a run waiting on environment gates.
    ///
    /// # Parameters:
    /// - `run_id`: the run.
    ///
    /// # Returns
    /// The waiting jobs.
    ///
    /// # Errors
    /// The store's failure.
    pub async fn waiting_jobs(&self, run_id: u64) -> Result<Vec<JobRecord>, EngineError> {
        let Some(run) = self.store.run(run_id).await? else { return Ok(vec![]) };
        Ok(self.current_jobs(&run).await?.into_iter().filter(|j| j.status == Status::Waiting && j.gate.is_some()).collect())
    }

    /// Whether a user may review a gate.
    ///
    /// # Parameters:
    /// - `host`: the application.
    /// - `run`: the run.
    /// - `gate`: the gate.
    /// - `user`: the user.
    ///
    /// # Returns
    /// `true` when the user is one of the reviewers (and not the
    /// triggering actor when self-review is prevented).
    pub async fn can_review<H: EngineHost>(&self, host: &H, run: &RunRecord, gate: &PendingGate, user: u64) -> bool {
        if gate.prevent_self_review && user == run.triggering_actor_id {
            return false;
        }
        for r in &gate.reviewers {
            if host.is_reviewer(user, *r).await {
                return true;
            }
        }
        false
    }

    /// Approves or rejects pending deployments of a run.
    ///
    /// # Parameters:
    /// - `host`: the application.
    /// - `run_id`: the run.
    /// - `user`: the reviewer.
    /// - `review`: the decision.
    ///
    /// # Returns
    /// The environments reviewed.
    ///
    /// # Errors
    /// [`EngineError::Invalid`] when an environment is not waiting for the
    /// user's review.
    pub async fn review_deployments<H: EngineHost>(&self, host: &H, run_id: u64, user: u64, review: Review) -> Result<Vec<u64>, EngineError> {
        let run = self.store.run(run_id).await?.ok_or(EngineError::NotFound)?;
        let waiting = self.waiting_jobs(run_id).await?;
        if review.environment_ids.is_empty() {
            return Err(EngineError::invalid("environment_ids must not be empty"));
        }
        for env in &review.environment_ids {
            let gates: Vec<&JobRecord> = waiting.iter().filter(|j| j.gate.as_ref().is_some_and(|g| g.environment_id == *env && !g.approved)).collect();
            let Some(first) = gates.first() else {
                return Err(EngineError::invalid(format!("Environment {env} is not waiting for a review")));
            };
            let gate = first.gate.as_ref().ok_or(EngineError::NotFound)?;
            if gate.reviewers.is_empty() || !self.can_review(host, &run, gate, user).await {
                return Err(EngineError::invalid(format!("You are not a required reviewer for environment {env}")));
            }
        }
        for job in waiting.into_iter().filter(|j| j.gate.as_ref().is_some_and(|g| review.environment_ids.contains(&g.environment_id))) {
            if review.approve {
                let mut job = job;
                if let Some(g) = job.gate.as_mut() {
                    g.approved = true;
                }
                self.store.save_job(job).await?;
            } else {
                self.finish_job(host, job, Conclusion::Failure, Some("The deployment was rejected.".into())).await?;
            }
        }
        self.store
            .insert_approval(ApprovalRecord {
                run_id,
                environment_ids: review.environment_ids.clone(),
                state: if review.approve { "approved" } else { "rejected" }.into(),
                user_id: user,
                comment: review.comment.chars().take(1024).collect(),
                created_at: self.now(),
            })
            .await?;
        self.sweep(host).await?;
        self.advance_run(host, run_id).await?;
        Ok(review.environment_ids)
    }

    /// The periodic sweep: offers that lapsed go back to the queue, jobs
    /// whose runner stopped renewing fail, finished wait timers and
    /// approved gates release their jobs, and expired credentials go.
    ///
    /// # Parameters:
    /// - `host`: the application.
    ///
    /// # Errors
    /// The store's failure.
    pub async fn sweep<H: EngineHost>(&self, host: &H) -> Result<(), EngineError> {
        let now = self.now();
        let mut touched = Vec::new();
        for mut job in self.store.open_jobs().await? {
            match job.status {
                Status::Queued if job.assignment.as_ref().is_some_and(|a| a.reserved_until < now) => {
                    job.assignment = None;
                    if self.store.save_job(job).await? {
                        self.wake_runners();
                    }
                }
                Status::InProgress if job.locked_until.is_some_and(|t| t < now) => {
                    touched.push(job.run_id);
                    self.finish_job(host, job, Conclusion::Failure, Some("The runner has lost communication with the server.".into())).await?;
                }
                Status::InProgress if job.started_at.is_some_and(|t| t + self.config.max_job_secs < now) => {
                    touched.push(job.run_id);
                    self.finish_job(host, job, Conclusion::TimedOut, Some("The job has exceeded the maximum execution time.".into())).await?;
                }
                Status::Waiting => {
                    let Some(g) = &job.gate else { continue };
                    let timer_done = g.wait_until.is_none_or(|t| t <= now);
                    let reviewed = g.reviewers.is_empty() || g.approved;
                    if timer_done && reviewed {
                        job.status = Status::Queued;
                        touched.push(job.run_id);
                        if self.store.save_job(job).await? {
                            self.wake_runners();
                        }
                    }
                }
                _ => {}
            }
        }
        touched.sort_unstable();
        touched.dedup();
        for run in touched {
            self.advance_run(host, run).await?;
        }
        self.store.purge_credentials(now - 86_400).await?;
        Ok(())
    }

    /// The reviews of a run's deployments.
    ///
    /// # Parameters:
    /// - `run_id`: the run.
    ///
    /// # Returns
    /// The reviews, oldest first.
    ///
    /// # Errors
    /// The store's failure.
    pub async fn approvals(&self, run_id: u64) -> Result<Vec<ApprovalRecord>, EngineError> {
        Ok(self.store.approvals(run_id).await?)
    }

    /// Deletes a run with its jobs and logs.
    ///
    /// # Parameters:
    /// - `run_id`: the run.
    ///
    /// # Returns
    /// Whether it existed.
    ///
    /// # Errors
    /// [`EngineError::Conflict`] while the run is in progress.
    pub async fn delete_run(&self, run_id: u64) -> Result<bool, EngineError> {
        let Some(run) = self.store.run(run_id).await? else { return Ok(false) };
        if run.status != Status::Completed {
            return Err(EngineError::conflict("Cannot delete a workflow run that is not completed."));
        }
        for j in self.store.jobs_of_run(run_id).await? {
            self.logs.delete_job(j.id).await?;
        }
        Ok(self.store.delete_run(run_id).await?)
    }

    /// The time a job token for a job should expire.
    pub(crate) fn job_deadline(&self, job: &JobRecord, now: Timestamp) -> Timestamp {
        let limit = i64::from(job.plan.timeout_minutes.max(1)) * 60 + 600;
        now + limit.min(self.config.max_job_secs)
    }
}


#[cfg(test)]
mod tests {
    use super::RefPattern;

    #[test]
    fn ref_patterns() {
        assert!(RefPattern::matches("main", "main"));
        assert!(RefPattern::matches("release/*", "release/1.0"));
        assert!(!RefPattern::matches("release/*", "release/1.0/x"));
        assert!(RefPattern::matches("release/**", "release/1.0/x"));
        assert!(RefPattern::matches("v?.*", "v1.2"));
        assert!(!RefPattern::matches("main", "main2"));
        let long = "a".repeat(5000);
        assert!(!RefPattern::matches(&"*a".repeat(200), &format!("{long}b")));
    }
}
