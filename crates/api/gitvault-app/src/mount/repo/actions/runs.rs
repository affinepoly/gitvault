//! The REST ports of `gitvault-api-actions` over the engine, for [`Full`]:
//! [`ActionsStore`] (workflows, runs, jobs, logs, deployment reviews),
//! [`RunStore`] / [`RunService`] (cancel, re-run, approve) and
//! [`WorkflowDispatcher`] (`workflow_dispatch`).
//!
//! Jobs of a run held for a fork pull request approval are not listed
//! (nor their logs served) until the run is approved.

use std::future::Future;

use serde_json::{json, Value};

use gitvault_actions::ports::{RunService, RunStore, Upstream};
use gitvault_actions::run::{Execution, Job, RerunPlan, WorkflowRun};
use gitvault_actions::storage::Artifact;
use gitvault_actions::workflow::{Workflow, WorkflowState};
use gitvault_actions::{ActionsError, Timestamp};
use gitvault_actions_engine::model::{JobRecord, RunRecord};
use gitvault_actions_engine::planner::{EventFacts, Planner};
use gitvault_actions_engine::ports::EngineHost;
use gitvault_actions_engine::runs::Review;
use gitvault_actions_engine::store::EngineStore;
use gitvault_actions_engine::EngineError;
use gitvault_api_actions::ports::{JobDetails, RunDetails, WorkflowRow};
use gitvault_api_actions::{
    ActionsStore, DeploymentReview, EnvironmentRef, JobStep, PendingDeployment, ReviewRequest, ReviewerRef, WorkflowDispatcher,
};
use gitvault_core::StorageError;
use gitvault_environments::{Environment, EnvironmentStore, ReviewerKind};
use gitvault_workflows::TriggerEvent;

use super::triggers::WorkflowFiles;
use crate::state::Full;

/// Conversions between the engine's rows and the REST ports' shapes.
pub struct EngineViews;

impl EngineViews {
    /// The run as the run rules see it.
    ///
    /// # Parameters:
    /// - `run`: the engine's run.
    /// - `jobs`: its current jobs.
    ///
    /// # Returns
    /// The run.
    pub fn workflow_run(run: &RunRecord, jobs: &[JobRecord]) -> WorkflowRun {
        WorkflowRun {
            id: run.id,
            repository_id: run.repository_id,
            workflow_id: run.workflow_id,
            run_number: run.run_number,
            status: run.status,
            conclusion: run.conclusion,
            created_at: run.created_at,
            updated_at: run.updated_at,
            cancelled_at: run.cancelled_at,
            rerequestable: true,
            head_repository_id: run.head_repository_id,
            triggered_by_pull_request: run.pull_request.is_some(),
            actor_is_actions_bot: false,
            workflow_disabled: false,
            workflow_run_missing: false,
            workflow_file_path: run.workflow_path.clone(),
            imposer_repository_id: 0,
            action_required_reason: run.action_required_reason,
            logs_expired: run.logs_deleted,
            latest_execution: Some(Execution {
                attempt: run.attempt,
                external_id: run.plan_id.to_string(),
                completed: run.status == gitvault_actions::run::Status::Completed,
                run_stamp_url: None,
            }),
            jobs: jobs
                .iter()
                .enumerate()
                .map(|(i, j)| Job {
                    check_run_id: j.id,
                    external_id: Some(j.external_id.to_string()),
                    number: Some(i as u32 + 1),
                    status: j.status,
                    conclusion: j.conclusion,
                })
                .collect(),
        }
    }

    /// The run's display columns.
    ///
    /// # Parameters:
    /// - `run`: the engine's run.
    ///
    /// # Returns
    /// The details.
    pub fn details(run: &RunRecord) -> RunDetails {
        RunDetails {
            id: run.id,
            workflow_id: run.workflow_id,
            name: run.name.clone(),
            head_branch: run.head_branch.clone(),
            head_sha: run.head_sha.clone(),
            event: run.event.clone(),
            display_title: run.display_title.clone(),
            check_suite_id: run.check_suite_id,
            actor_id: Some(run.actor_id),
            triggering_actor_id: Some(run.triggering_actor_id),
        }
    }

    /// A job's display columns.
    ///
    /// # Parameters:
    /// - `run`: the job's run.
    /// - `j`: the job.
    ///
    /// # Returns
    /// The details.
    pub fn job(run: &RunRecord, j: &JobRecord) -> JobDetails {
        JobDetails {
            id: j.id,
            run_id: j.run_id,
            run_attempt: j.attempt,
            name: j.name.clone(),
            head_sha: run.head_sha.clone(),
            status: j.status,
            conclusion: j.conclusion,
            created_at: j.created_at,
            started_at: j.started_at,
            completed_at: j.completed_at,
            labels: j.labels.clone(),
            runner_id: j.runner.as_ref().map(|r| r.id),
            runner_name: j.runner.as_ref().map(|r| r.name.clone()),
            runner_group_id: j.runner.as_ref().map(|r| r.group_id),
            runner_group_name: j.runner.as_ref().map(|r| r.group_name.clone()),
            steps: j
                .steps
                .iter()
                .map(|st| JobStep {
                    name: st.name.clone(),
                    status: st.status,
                    conclusion: st.conclusion,
                    number: st.number,
                    started_at: st.started_at,
                    completed_at: st.completed_at,
                })
                .collect(),
        }
    }

    /// An environment as the deployment endpoints show it.
    ///
    /// # Parameters:
    /// - `e`: the environment.
    ///
    /// # Returns
    /// The reference.
    pub fn environment(e: &Environment) -> EnvironmentRef {
        EnvironmentRef {
            id: e.id,
            name: e.name.clone(),
            created_at: e.created_at,
            updated_at: e.updated_at,
            can_admins_bypass: e.can_admins_bypass(),
        }
    }

    /// The engine's failure as a store failure (messages carry no values).
    ///
    /// # Parameters:
    /// - `e`: the failure.
    ///
    /// # Returns
    /// The store error.
    pub fn storage(e: EngineError) -> StorageError {
        match e {
            EngineError::Storage(s) => s,
            other => StorageError::Other(other.public_message()),
        }
    }

    /// The engine's failure as a domain error.
    ///
    /// # Parameters:
    /// - `e`: the failure.
    ///
    /// # Returns
    /// The domain error.
    pub fn domain(e: EngineError) -> ActionsError {
        match e {
            EngineError::NotFound => ActionsError::NotFound,
            EngineError::Invalid(m) => ActionsError::Invalid(m),
            EngineError::Forbidden(m) => ActionsError::Forbidden(m),
            EngineError::Conflict(m) => ActionsError::StateConflict(m),
            other => ActionsError::Upstream { message: other.public_message() },
        }
    }

    /// The engine's failure as a service answer.
    ///
    /// # Parameters:
    /// - `e`: the failure.
    ///
    /// # Returns
    /// The status and public message.
    pub fn upstream(e: EngineError) -> Upstream {
        Upstream { status: e.status(), message: Some(e.public_message()) }
    }
}

impl Full {
    /// A run of a repository from the engine.
    async fn engine_run(&self, repo: u64, run_id: u64) -> Result<Option<RunRecord>, StorageError> {
        let run = self.repo.actions.engine.store().run(run_id).await?;
        Ok(run.filter(|r| r.repository_id == repo))
    }

    /// The environments of a repository by id.
    async fn environment_refs(&self, repo: u64, ids: &[u64]) -> Vec<EnvironmentRef> {
        let all = self.repo.environments.environments.list(repo).await.unwrap_or_default();
        ids.iter().filter_map(|id| all.iter().find(|e| e.id == *id).map(EngineViews::environment)).collect()
    }
}

impl ActionsStore for Full {
    async fn workflows(&self, repo: u64) -> Result<Vec<WorkflowRow>, StorageError> {
        let rows = self.repo.actions.engine.store().workflows(repo).await?;
        let mut out: Vec<WorkflowRow> = rows
            .into_iter()
            .map(|w| {
                self.repo.actions.store.workflow(repo, w.id).unwrap_or(WorkflowRow {
                    workflow: Workflow {
                        id: w.id,
                        repository_id: w.repository_id,
                        path: w.path.clone(),
                        name: w.name.clone(),
                        state: WorkflowState::Active,
                        imposer_repository_id: 0,
                        present_in_default_branch: true,
                        enabled_at: Some(w.created_at),
                        disabled_at: None,
                    },
                    created_at: w.created_at,
                    updated_at: w.updated_at,
                })
            })
            .collect();
        out.sort_by_key(|w| w.workflow.id);
        Ok(out)
    }

    fn save_workflow(&self, row: WorkflowRow) -> impl Future<Output = Result<(), StorageError>> + Send + '_ {
        ActionsStore::save_workflow(&self.repo.actions.store, row)
    }

    async fn runs(&self, repo: u64) -> Result<Vec<RunDetails>, StorageError> {
        let mut rows = self.repo.actions.engine.store().runs(repo).await?;
        rows.sort_by_key(|r| std::cmp::Reverse(r.id));
        Ok(rows.iter().map(EngineViews::details).collect())
    }

    async fn delete_run(&self, repo: u64, run_id: u64) -> Result<bool, StorageError> {
        if self.engine_run(repo, run_id).await?.is_none() {
            return Ok(false);
        }
        self.repo.actions.engine.delete_run(run_id).await.map_err(EngineViews::storage)
    }

    async fn jobs(&self, repo: u64, run_id: u64) -> Result<Vec<JobDetails>, StorageError> {
        let Some(run) = self.engine_run(repo, run_id).await? else { return Ok(Vec::new()) };
        if run.action_required_reason.is_some() {
            return Ok(Vec::new());
        }
        let mut jobs = self.repo.actions.engine.store().jobs_of_run(run_id).await?;
        jobs.sort_by_key(|j| j.id);
        Ok(jobs.iter().map(|j| EngineViews::job(&run, j)).collect())
    }

    async fn job(&self, repo: u64, job_id: u64) -> Result<Option<JobDetails>, StorageError> {
        let Some(job) = self.repo.actions.engine.store().job(job_id).await? else { return Ok(None) };
        let Some(run) = self.engine_run(repo, job.run_id).await? else { return Ok(None) };
        if run.action_required_reason.is_some() {
            return Ok(None);
        }
        Ok(Some(EngineViews::job(&run, &job)))
    }

    fn artifacts(&self, _repo: u64) -> impl Future<Output = Result<Vec<Artifact>, StorageError>> + Send + '_ {
        std::future::ready(Ok(Vec::new()))
    }

    fn delete_artifact(&self, _repo: u64, _id: u64) -> impl Future<Output = Result<bool, StorageError>> + Send + '_ {
        std::future::ready(Ok(false))
    }

    fn environment_id(&self, repo: u64, name: String) -> impl Future<Output = Result<Option<u64>, StorageError>> + Send + '_ {
        let found = self.repo.environments.environments.find(repo, name);
        async move { Ok(found.await?.map(|e| e.id)) }
    }

    fn logs_url(&self, _repo: u64, _run_id: u64, _attempt: Option<u32>) -> impl Future<Output = Result<Option<String>, StorageError>> + Send + '_ {
        std::future::ready(Ok(None))
    }

    async fn delete_logs(&self, repo: u64, run_id: u64) -> Result<bool, StorageError> {
        let engine = &self.repo.actions.engine;
        let Some(mut run) = self.engine_run(repo, run_id).await? else { return Ok(false) };
        if run.logs_deleted {
            return Ok(false);
        }
        for j in engine.store().jobs_of_run(run_id).await? {
            gitvault_actions_engine::ports::LogStore::delete_job(engine.logs(), j.id).await.map_err(EngineViews::storage)?;
        }
        run.logs_deleted = true;
        engine.store().save_run(run).await
    }

    async fn logs_archive(&self, repo: u64, run_id: u64, attempt: Option<u32>) -> Result<Option<Vec<u8>>, StorageError> {
        let Some(run) = self.engine_run(repo, run_id).await? else { return Ok(None) };
        if run.logs_deleted || run.action_required_reason.is_some() || attempt.is_some_and(|a| a != run.attempt) {
            return Ok(None);
        }
        self.repo.actions.engine.run_logs_zip(&run).await.map(Some).map_err(EngineViews::storage)
    }

    async fn job_log(&self, repo: u64, job_id: u64) -> Result<Option<Vec<u8>>, StorageError> {
        let engine = &self.repo.actions.engine;
        let Some(job) = engine.store().job(job_id).await? else { return Ok(None) };
        let Some(run) = self.engine_run(repo, job.run_id).await? else { return Ok(None) };
        if run.logs_deleted || run.action_required_reason.is_some() {
            return Ok(None);
        }
        engine.job_log(&job).await.map_err(EngineViews::storage)
    }

    async fn pending_deployments(&self, repo: u64, run_id: u64, user: Option<u64>) -> Result<Vec<PendingDeployment>, StorageError> {
        let engine = &self.repo.actions.engine;
        let Some(run) = self.engine_run(repo, run_id).await? else { return Ok(Vec::new()) };
        let environments = self.repo.environments.environments.list(repo).await?;
        let mut out: Vec<PendingDeployment> = Vec::new();
        for job in engine.waiting_jobs(run_id).await.map_err(EngineViews::storage)? {
            let Some(gate) = &job.gate else { continue };
            if gate.approved || out.iter().any(|d| d.environment.id == gate.environment_id) {
                continue;
            }
            let environment = environments.iter().find(|e| e.id == gate.environment_id).map(EngineViews::environment).unwrap_or(EnvironmentRef {
                id: gate.environment_id,
                name: gate.environment_name.clone(),
                created_at: run.created_at,
                updated_at: run.created_at,
                can_admins_bypass: true,
            });
            let can = match user {
                Some(u) => !gate.reviewers.is_empty() && engine.can_review(self, &run, gate, u).await,
                None => false,
            };
            let wait_timer = match (gate.wait_until, gate.wait_started_at) {
                (Some(until), Some(start)) => ((until - start).max(0) / 60) as u32,
                _ => 0,
            };
            out.push(PendingDeployment {
                environment,
                wait_timer,
                wait_timer_started_at: gate.wait_started_at,
                current_user_can_approve: can,
                reviewers: gate
                    .reviewers
                    .iter()
                    .map(|r| match r.kind {
                        ReviewerKind::User => ReviewerRef::User(r.id),
                        ReviewerKind::Team => ReviewerRef::Team(r.id),
                    })
                    .collect(),
            });
        }
        Ok(out)
    }

    async fn review_deployments(&self, repo: u64, run_id: u64, user: u64, review: ReviewRequest) -> Result<Vec<EnvironmentRef>, ActionsError> {
        if self.engine_run(repo, run_id).await.map_err(ActionsError::Storage)?.is_none() {
            return Err(ActionsError::NotFound);
        }
        let review = Review { environment_ids: review.environment_ids, approve: review.approve, comment: review.comment };
        let ids = self.repo.actions.engine.review_deployments(self, run_id, user, review).await.map_err(EngineViews::domain)?;
        Ok(self.environment_refs(repo, &ids).await)
    }

    async fn deployment_reviews(&self, repo: u64, run_id: u64) -> Result<Vec<DeploymentReview>, StorageError> {
        if self.engine_run(repo, run_id).await?.is_none() {
            return Ok(Vec::new());
        }
        let mut rows = self.repo.actions.engine.approvals(run_id).await.map_err(EngineViews::storage)?;
        rows.reverse();
        let mut out = Vec::with_capacity(rows.len());
        for a in rows {
            out.push(DeploymentReview {
                user_id: a.user_id,
                state: a.state,
                comment: a.comment,
                environments: self.environment_refs(repo, &a.environment_ids).await,
            });
        }
        Ok(out)
    }
}

impl RunStore for Full {
    async fn load_run(&self, repository_id: u64, run_id: u64) -> Result<Option<WorkflowRun>, StorageError> {
        let Some(run) = self.engine_run(repository_id, run_id).await? else { return Ok(None) };
        let jobs = self.repo.actions.engine.current_jobs(&run).await.map_err(EngineViews::storage)?;
        Ok(Some(EngineViews::workflow_run(&run, &jobs)))
    }

    /// The engine records the cancellation itself.
    fn mark_cancel_requested(&self, _repository_id: u64, _run_id: u64, _at: Timestamp) -> impl Future<Output = Result<(), StorageError>> + Send + '_ {
        std::future::ready(Ok(()))
    }

    /// Re-runs are never stuck in a requeue here.
    fn complete_stuck_rerun(&self, _repository_id: u64, _run_id: u64, _now: Timestamp) -> impl Future<Output = Result<bool, StorageError>> + Send + '_ {
        std::future::ready(Ok(false))
    }

    /// The engine resets the run when it starts the new attempt.
    fn reset_for_rerun(&self, _repository_id: u64, _run_id: u64, _plan: &RerunPlan) -> impl Future<Output = Result<(), StorageError>> + Send + '_ {
        std::future::ready(Ok(()))
    }
}

impl RunService for Full {
    fn cancel(&self, run: &WorkflowRun, force: bool) -> impl Future<Output = Result<(), Upstream>> + Send + '_ {
        let id = run.id;
        async move { self.repo.actions.engine.cancel_run(self, id, force).await.map_err(EngineViews::upstream) }
    }

    /// An approval releases the hold (`releases_untrusted_hold`); other
    /// plans start a new attempt for the request's user, of every job or of
    /// the jobs the plan names (and the jobs that need them).
    fn request_rerun(&self, run: &WorkflowRun, plan: &RerunPlan) -> impl Future<Output = Result<(), Upstream>> + Send + '_ {
        let (id, plan) = (run.id, plan.clone());
        let jobs: Vec<(String, u64)> = run.jobs.iter().map(|j| (j.external_id.clone().unwrap_or_default(), j.check_run_id)).collect();
        async move {
            let engine = &self.repo.actions.engine;
            if plan.releases_untrusted_hold {
                return engine.approve_run(self, id).await.map_err(EngineViews::upstream);
            }
            let record = engine.store().run(id).await.map_err(|e| EngineViews::upstream(EngineError::Storage(e)))?.ok_or(Upstream { status: 404, message: None })?;
            let actor = crate::actor::RequestActor::current().unwrap_or(record.triggering_actor_id);
            let only = plan.partial.map(|p| jobs.iter().filter(|(ext, _)| p.job_ids.contains(ext)).map(|(_, id)| *id).collect());
            engine.rerun(self, id, actor, only).await.map(|_| ()).map_err(EngineViews::upstream)
        }
    }
}

impl WorkflowDispatcher for Full {
    async fn resolve_ref(&self, repo: u64, r#ref: String) -> Option<String> {
        WorkflowFiles::resolve_ref(self, repo, &r#ref).await.map(|(name, _)| name)
    }

    async fn has_dispatch_trigger(&self, repo: u64, path: String, qualified_ref: String) -> bool {
        let Some((_, sha)) = WorkflowFiles::resolve_ref(self, repo, &qualified_ref).await else { return false };
        let Some(source) = WorkflowFiles::one(self, repo, &sha, &path).await else { return false };
        gitvault_workflows::Workflow::parse(&source, &Default::default()).is_ok_and(|wf| wf.on.matches(&TriggerEvent::WorkflowDispatch))
    }

    async fn dispatch(&self, repo: u64, actor_id: u64, path: String, qualified_ref: String, inputs: Value) -> Result<u64, Upstream> {
        let invalid = |m: String| Upstream { status: 422, message: Some(m) };
        let (_, sha) = WorkflowFiles::resolve_ref(self, repo, &qualified_ref).await.ok_or_else(|| invalid("No ref found".into()))?;
        let source = WorkflowFiles::one(self, repo, &sha, &path).await.ok_or_else(|| invalid("Workflow file not found".into()))?;
        let facts_repo = EngineHost::repo_facts(self, repo).await.ok_or(Upstream { status: 404, message: None })?;
        let settings = EngineHost::settings(self, &facts_repo).await;
        if !settings.enabled {
            return Err(invalid("Actions are disabled for this repository".into()));
        }
        let vars = EngineHost::job_variables(self, &facts_repo, None).await.unwrap_or_default();
        let inputs = match inputs {
            Value::Object(m) => m,
            Value::Null => serde_json::Map::new(),
            _ => return Err(invalid("inputs must be an object".into())),
        };
        let login = EngineHost::user_login(self, actor_id).unwrap_or_default();
        let facts = EventFacts {
            event: "workflow_dispatch".into(),
            trigger: TriggerEvent::WorkflowDispatch,
            git_ref: qualified_ref.clone(),
            head_sha: sha.clone(),
            head_branch: qualified_ref.strip_prefix("refs/heads/").map(str::to_owned),
            actor_id,
            triggering_actor_id: actor_id,
            head_repository_id: repo,
            pull_request: None,
            payload: json!({
                "ref": qualified_ref,
                "inputs": Value::Object(inputs.clone()),
                "workflow": path,
                "repository": { "id": repo, "name": facts_repo.name, "full_name": facts_repo.full_name() },
                "sender": { "id": actor_id, "login": login },
            }),
            inputs,
            workflow_sha: sha,
            title: String::new(),
        };
        let planned = Planner::default().plan(&facts_repo, &settings, &vars, &path, &source, &facts);
        let mut new = match planned {
            Ok(Some(n)) => n,
            Ok(None) => return Err(invalid("Workflow does not have 'workflow_dispatch' trigger".into())),
            Err(e) => return Err(invalid(e.public_message())),
        };
        if new.display_title.is_empty() {
            new.display_title = new.name.clone();
        }
        let run = self.repo.actions.engine.create_run(self, new).await.map_err(EngineViews::upstream)?;
        Ok(run.id)
    }
}
