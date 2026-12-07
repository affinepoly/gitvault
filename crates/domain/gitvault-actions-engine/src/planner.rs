//! From a workflow file and an event to a run: trigger matching, matrix
//! expansion, the server-side evaluation of job fields, and the runner's
//! step JSON. Also the job condition evaluator built on the workflow
//! expression language.

use std::collections::BTreeMap;

use gitvault_workflows::{
    ExprContext, Expression, JobDef, JobStatus, Limits, PermissionLevel, Permissions, TemplateToken, TriggerEvent, Value as WValue, Workflow,
};
use serde_json::{json, Value};

use crate::crypto::Guid;
use crate::engine::{ConditionEvaluator, NeedsStatus};
use crate::error::EngineError;
use crate::model::{JobPlan, PullRequestFacts, RunTrust};
use crate::ports::{ActionsSettings, RepoFacts};
use crate::runs::{NewJob, NewRun};

/// Where workflow files live in a repository: the legacy directory and
/// GitHub's.
pub const WORKFLOW_DIRS: [&str; 2] = [gitvault_actions::workflow::WORKFLOWS_PATH, ".github/workflows/"];

/// The event a run is planned for.
#[derive(Clone, Debug, PartialEq)]
pub struct EventFacts {
    /// `push`, `pull_request`, `pull_request_target`, `workflow_dispatch`.
    pub event: String,
    /// What the triggers are matched against.
    pub trigger: TriggerEvent,
    /// The full ref the run is for.
    pub git_ref: String,
    /// The commit the run checks out.
    pub head_sha: String,
    /// The branch, if any.
    pub head_branch: Option<String>,
    /// The user the run acts for.
    pub actor_id: u64,
    /// The user who caused the event.
    pub triggering_actor_id: u64,
    /// The repository the head commit lives in.
    pub head_repository_id: u64,
    /// The pull request, for pull request events.
    pub pull_request: Option<PullRequestFacts>,
    /// `github.event`.
    pub payload: Value,
    /// `workflow_dispatch` inputs as sent.
    pub inputs: serde_json::Map<String, Value>,
    /// The commit the workflow file was read from.
    pub workflow_sha: String,
    /// The run title when the workflow has no `run-name` (commit message
    /// head, pull request title).
    pub title: String,
}

impl RunTrust {
    /// What a run may receive.
    ///
    /// # Parameters:
    /// - `repo`: the repository.
    /// - `settings`: its Actions settings.
    /// - `from_fork`: the run is for a pull request from a fork.
    ///
    /// # Returns
    /// Full trust for the repository's own runs; for fork runs, secrets
    /// and write tokens only on non-public repositories that allow them.
    pub fn for_run(repo: &RepoFacts, settings: &ActionsSettings, from_fork: bool) -> Self {
        if !from_fork {
            return Self::FULL;
        }
        Self { secrets: !repo.public() && settings.fork_secrets, write_token: !repo.public() && settings.fork_write_tokens }
    }
}

/// Plans runs from workflow files.
#[derive(Default)]
pub struct Planner {
    limits: Limits,
}

impl Planner {
    /// Whether a path is a workflow file.
    ///
    /// # Parameters:
    /// - `path`: the repository path.
    ///
    /// # Returns
    /// `true` for `*.yml` and `*.yaml` directly in one of [`WORKFLOW_DIRS`].
    pub fn is_workflow_path(path: &str) -> bool {
        WORKFLOW_DIRS.iter().any(|d| {
            path.strip_prefix(d).is_some_and(|f| !f.contains('/') && !f.is_empty() && (f.ends_with(".yml") || f.ends_with(".yaml")))
        })
    }

    /// The `github` context the server evaluates job fields with.
    fn github(repo: &RepoFacts, facts: &EventFacts) -> WValue {
        let ref_name = facts.git_ref.strip_prefix("refs/heads/").or_else(|| facts.git_ref.strip_prefix("refs/tags/")).unwrap_or(&facts.git_ref);
        WValue::from_json(&json!({
            "event_name": facts.event,
            "event": facts.payload,
            "ref": facts.git_ref,
            "ref_name": ref_name,
            "ref_type": if facts.git_ref.starts_with("refs/tags/") { "tag" } else { "branch" },
            "sha": facts.head_sha,
            "repository": repo.full_name(),
            "repository_owner": repo.owner_login,
            "head_ref": facts.pull_request.as_ref().map(|p| p.head_ref.clone()).unwrap_or_default(),
            "base_ref": facts.pull_request.as_ref().map(|p| p.base_ref.clone()).unwrap_or_default(),
            "actor_id": facts.actor_id.to_string(),
        }))
    }

    /// Plans the run of one workflow file for an event.
    ///
    /// # Parameters:
    /// - `repo`: the repository.
    /// - `settings`: its Actions settings.
    /// - `vars`: its configuration variables (`vars` context).
    /// - `path`: the workflow file path.
    /// - `source`: the file contents.
    /// - `facts`: the event.
    ///
    /// # Returns
    /// The run, or `None` when the workflow does not run for this event.
    /// An invalid file yields a run that fails at once (as legacy shows a
    /// failed run for it), except for events it could not name.
    ///
    /// # Errors
    /// [`EngineError::Invalid`] for `workflow_dispatch` with bad inputs or
    /// without the trigger.
    pub fn plan(
        &self,
        repo: &RepoFacts,
        settings: &ActionsSettings,
        vars: &BTreeMap<String, String>,
        path: &str,
        source: &str,
        facts: &EventFacts,
    ) -> Result<Option<NewRun>, EngineError> {
        let base = |name: String, jobs: Vec<NewJob>, failure: Option<String>, inputs: Value, title: String| NewRun {
            repository_id: repo.id,
            workflow_path: path.to_owned(),
            name,
            event: facts.event.clone(),
            head_sha: facts.head_sha.clone(),
            head_branch: facts.head_branch.clone(),
            git_ref: facts.git_ref.clone(),
            display_title: title,
            actor_id: facts.actor_id,
            triggering_actor_id: facts.triggering_actor_id,
            head_repository_id: facts.head_repository_id,
            pull_request: facts.pull_request.clone(),
            event_payload: facts.payload.clone(),
            inputs,
            workflow_sha: facts.workflow_sha.clone(),
            jobs,
            startup_failure: failure,
        };
        let wf = match Workflow::parse(source, &self.limits) {
            Ok(wf) => wf,
            Err(e) => {
                if matches!(facts.trigger, TriggerEvent::WorkflowDispatch) {
                    return Err(EngineError::invalid(format!("Invalid workflow file: {}", e.message())));
                }
                // Only push events show a failed run for a broken file.
                if facts.event != "push" {
                    return Ok(None);
                }
                return Ok(Some(base(path.to_owned(), vec![], Some(format!("Invalid workflow file: {}", e.message())), Value::Null, facts.title.clone())));
            }
        };
        if !wf.on.matches(&facts.trigger) {
            if matches!(facts.trigger, TriggerEvent::WorkflowDispatch) {
                return Err(EngineError::invalid("Workflow does not have 'workflow_dispatch' trigger"));
            }
            return Ok(None);
        }
        let inputs = if matches!(facts.trigger, TriggerEvent::WorkflowDispatch) {
            wf.on.resolve_dispatch_inputs(&facts.inputs).map_err(|e| EngineError::invalid(e.message()))?
        } else {
            WValue::Null
        };
        let from_fork = facts.pull_request.as_ref().is_some_and(|p| p.from_fork);
        let trust = RunTrust::for_run(repo, settings, from_fork);
        // Runs that may not read secrets see no configuration variables
        // either, not even in the run name or matrix.
        let vars_v = if trust.secrets {
            WValue::from_json(&Value::Object(vars.iter().map(|(k, v)| (k.clone(), json!(v))).collect()))
        } else {
            WValue::from_json(&Value::Object(serde_json::Map::new()))
        };
        let ctx = ExprContext::new().with("github", Self::github(repo, facts)).with("inputs", inputs.clone()).with("vars", vars_v);
        let name = wf.name.clone().unwrap_or_else(|| path.to_owned());
        let title = match wf.display_title(&ctx, &self.limits) {
            Ok(Some(t)) if wf.run_name.is_some() => t,
            _ => facts.title.clone(),
        };
        let env_tokens = |n: &Option<gitvault_workflows::Node>| -> Option<Value> {
            n.as_ref().and_then(|n| TemplateToken::from_node(n, &self.limits).ok()).map(|t| t.to_runner_json())
        };
        let mut jobs = Vec::new();
        for job in &wf.jobs {
            match self.plan_job(&wf, job, &ctx, settings, trust, &env_tokens) {
                Ok(mut js) => jobs.append(&mut js),
                Err(reason) => jobs.push(NewJob {
                    key: job.id.clone(),
                    name: job.name.clone().unwrap_or_else(|| job.id.clone()),
                    needs: job.needs.clone(),
                    labels: vec![],
                    plan: JobPlan { unsupported: Some(reason), ..JobPlan::default() },
                }),
            }
        }
        Ok(Some(base(name, jobs, None, inputs.to_json(), title)))
    }

    fn plan_job(
        &self,
        wf: &Workflow,
        job: &JobDef,
        ctx: &ExprContext,
        settings: &ActionsSettings,
        trust: RunTrust,
        env_tokens: &dyn Fn(&Option<gitvault_workflows::Node>) -> Option<Value>,
    ) -> Result<Vec<NewJob>, String> {
        let at = |e: gitvault_workflows::WorkflowError| e.message().to_owned();
        if job.uses.is_some() {
            return Err("Reusable workflows are not supported by this server yet".into());
        }
        if job.container.is_some() || job.services.is_some() {
            return Err("Job containers and service containers are not supported by this server yet".into());
        }
        // Check the condition parses now; it is evaluated when the needs finish.
        job.condition(&self.limits).map_err(at)?;
        let combos = match &job.strategy {
            Some(s) => s.expand(ctx, &self.limits).map_err(at)?,
            None => vec![gitvault_workflows::MatrixCombo::default()],
        };
        let total = combos.len();
        let fail_fast = match &job.strategy {
            Some(s) => s.fail_fast(ctx, &self.limits).map_err(at)?,
            None => true,
        };
        let mut perms = Permissions::resolve(job.permissions.as_ref(), wf.permissions.as_ref(), settings.default_write);
        if !trust.write_token {
            Permissions::cap(&mut perms, PermissionLevel::Read);
            // ID tokens need `write`; read-only runs get none.
            perms.remove("id-token");
        }
        let permissions: BTreeMap<String, String> =
            perms.into_iter().filter(|(_, l)| *l != PermissionLevel::None).map(|(k, l)| (k, l.as_str().to_owned())).collect();
        let mut out = Vec::new();
        for (i, combo) in combos.iter().enumerate() {
            let matrix = job.strategy.as_ref().and_then(|s| s.matrix.as_ref()).map(|_| combo.as_value());
            let strategy = json!({ "fail-fast": fail_fast, "job-index": i, "job-total": total, "max-parallel": total });
            let jctx = ctx
                .clone()
                .with("matrix", matrix.clone().unwrap_or(WValue::Null))
                .with("strategy", WValue::from_json(&strategy));
            let runs_on = job.runs_on_labels(&jctx, &self.limits).map_err(at)?;
            if runs_on.labels.is_empty() {
                return Err("Runner groups without labels are not supported by this server".into());
            }
            let environment = job.environment_ref(&jctx, &self.limits).map_err(at)?.map(|(n, _)| n);
            let timeout = job.timeout_minutes(&jctx, &self.limits).map_err(at)?;
            let continue_on_error = job.continue_on_error(&jctx, &self.limits).map_err(at)?;
            let mut step_ids = Vec::new();
            for _ in &job.steps {
                step_ids.push(Guid::random().map_err(|e| e.public_message())?.as_str().to_owned());
            }
            let steps = job.runner_steps(&step_ids).map_err(at)?;
            let outputs = if job.outputs.is_empty() {
                None
            } else {
                let mut pairs = Vec::new();
                for (k, v) in &job.outputs {
                    pairs.push((TemplateToken::String(k.clone()), TemplateToken::from_string(v, &self.limits).map_err(at)?));
                }
                Some(TemplateToken::Mapping(pairs).to_runner_json())
            };
            out.push(NewJob {
                key: job.id.clone(),
                name: job.display_name(&jctx, &self.limits, combo).map_err(at)?,
                needs: job.needs.clone(),
                labels: runs_on.labels,
                plan: JobPlan {
                    condition: job.if_cond.clone(),
                    steps,
                    environment_variables: [env_tokens(&wf.env), env_tokens(&job.env)].into_iter().flatten().collect(),
                    defaults: [env_tokens(&wf.defaults), env_tokens(&job.defaults)].into_iter().flatten().collect(),
                    matrix: matrix.map(|m| m.to_json()),
                    strategy: Some(strategy),
                    permissions: permissions.clone(),
                    environment,
                    timeout_minutes: timeout.ceil().clamp(1.0, 7.0 * 24.0 * 60.0) as u32,
                    continue_on_error,
                    outputs,
                    unsupported: None,
                },
            });
        }
        Ok(out)
    }
}

/// Job conditions evaluated with the workflow expression language.
#[derive(Default)]
pub struct WorkflowConditions {
    limits: Limits,
}

impl ConditionEvaluator for WorkflowConditions {
    fn evaluate(&self, condition: Option<&str>, contexts: &Value, s: NeedsStatus) -> Result<bool, String> {
        let expr = Expression::condition(condition, &self.limits).map_err(|e| e.message().to_owned())?;
        let mut ctx = ExprContext::new();
        if let Value::Object(o) = contexts {
            for (k, v) in o {
                ctx = ctx.with(k, WValue::from_json(v));
            }
        }
        ctx.status = JobStatus { needs_all_succeeded: s.all_succeeded, any_needs_failed: s.any_failed, run_cancelled: s.cancelled };
        Ok(expr.evaluate(&ctx).map_err(|e| e.message().to_owned())?.truthy())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo() -> RepoFacts {
        RepoFacts {
            id: 1,
            name: "r".into(),
            owner_login: "o".into(),
            owner_id: 2,
            owner_is_org: false,
            visibility: "public".into(),
            default_branch: "main".into(),
        }
    }

    fn push() -> EventFacts {
        EventFacts {
            event: "push".into(),
            trigger: TriggerEvent::Push { ref_name: "refs/heads/main".into(), changed_paths: None },
            git_ref: "refs/heads/main".into(),
            head_sha: "a".repeat(40),
            head_branch: Some("main".into()),
            actor_id: 3,
            triggering_actor_id: 3,
            head_repository_id: 1,
            pull_request: None,
            payload: json!({}),
            inputs: Default::default(),
            workflow_sha: "a".repeat(40),
            title: "commit".into(),
        }
    }

    #[test]
    fn plans_matrix_jobs_and_steps() {
        let src = "name: CI\non: push\njobs:\n  build:\n    runs-on: self-hosted\n    strategy:\n      matrix:\n        n: [1, 2]\n    steps:\n      - run: echo ${{ matrix.n }}\n  after:\n    needs: build\n    runs-on: [self-hosted, linux]\n    steps:\n      - run: echo done\n";
        let run = Planner::default()
            .plan(&repo(), &ActionsSettings::default(), &BTreeMap::new(), ".github/workflows/ci.yml", src, &push())
            .unwrap()
            .unwrap();
        assert_eq!(run.name, "CI");
        assert_eq!(run.jobs.len(), 3);
        assert_eq!(run.jobs[0].name, "build (1)");
        assert_eq!(run.jobs[2].needs, vec!["build".to_string()]);
        assert_eq!(run.jobs[2].labels, vec!["self-hosted".to_string(), "linux".to_string()]);
        assert_eq!(run.jobs[0].plan.steps.len(), 1);
        assert_eq!(run.jobs[0].plan.permissions.get("contents").map(String::as_str), Some("read"));
    }

    #[test]
    fn skips_unmatched_events_and_fails_broken_files_on_push() {
        let p = Planner::default();
        let none = p.plan(&repo(), &ActionsSettings::default(), &BTreeMap::new(), "x", "on: pull_request\njobs:\n  a:\n    runs-on: x\n    steps:\n      - run: a\n", &push());
        assert!(none.unwrap().is_none());
        let broken = p.plan(&repo(), &ActionsSettings::default(), &BTreeMap::new(), "x", "on: [push\n", &push()).unwrap().unwrap();
        assert!(broken.startup_failure.is_some());
    }

    #[test]
    fn uses_steps_are_unsupported_jobs() {
        let src = "on: push\njobs:\n  a:\n    runs-on: x\n    steps:\n      - uses: actions/checkout@v4\n";
        let run = Planner::default().plan(&repo(), &ActionsSettings::default(), &BTreeMap::new(), "x", src, &push()).unwrap().unwrap();
        assert!(run.jobs[0].plan.unsupported.is_some());
    }

    #[test]
    fn fork_runs_get_read_tokens() {
        let src = "on: pull_request\npermissions: write-all\njobs:\n  a:\n    runs-on: x\n    steps:\n      - run: a\n";
        let mut f = push();
        f.event = "pull_request".into();
        f.trigger = TriggerEvent::PullRequest { target: false, action: "opened".into(), base_ref: "main".into(), changed_paths: None };
        f.pull_request = Some(PullRequestFacts { number: 1, head_ref: "x".into(), base_ref: "main".into(), head_sha: "b".into(), from_fork: true });
        let run = Planner::default().plan(&repo(), &ActionsSettings::default(), &BTreeMap::new(), "x", src, &f).unwrap().unwrap();
        assert!(run.jobs[0].plan.permissions.values().all(|v| v == "read"));
        assert!(!run.jobs[0].plan.permissions.contains_key("id-token"));
    }

    #[test]
    fn fork_runs_see_no_variables_in_names() {
        let src = "on: [push, pull_request]\nrun-name: v=${{ vars.TOKENISH }}\njobs:\n  a:\n    runs-on: x\n    steps:\n      - run: a\n";
        let vars = BTreeMap::from([("TOKENISH".to_string(), "abc".to_string())]);
        let trusted = Planner::default().plan(&repo(), &ActionsSettings::default(), &vars, "x", src, &push()).unwrap().unwrap();
        assert_eq!(trusted.display_title, "v=abc");
        let mut f = push();
        f.event = "pull_request".into();
        f.trigger = TriggerEvent::PullRequest { target: false, action: "opened".into(), base_ref: "main".into(), changed_paths: None };
        f.pull_request = Some(PullRequestFacts { number: 1, head_ref: "x".into(), base_ref: "main".into(), head_sha: "b".into(), from_fork: true });
        let fork = Planner::default().plan(&repo(), &ActionsSettings::default(), &vars, "x", src, &f).unwrap().unwrap();
        assert_eq!(fork.display_title, "v=");
    }

    #[test]
    fn conditions_use_status_and_contexts() {
        let c = WorkflowConditions::default();
        let ok = NeedsStatus { all_succeeded: true, any_failed: false, cancelled: false };
        let failed = NeedsStatus { all_succeeded: false, any_failed: true, cancelled: false };
        assert!(c.evaluate(None, &json!({}), ok).unwrap());
        assert!(!c.evaluate(None, &json!({}), failed).unwrap());
        assert!(c.evaluate(Some("failure()"), &json!({}), failed).unwrap());
        assert!(c.evaluate(Some("github.ref == 'refs/heads/main'"), &json!({ "github": { "ref": "refs/heads/main" } }), ok).unwrap());
        assert!(!c.evaluate(Some("github.ref == 'refs/heads/x'"), &json!({ "github": { "ref": "refs/heads/main" } }), ok).unwrap());
    }
}
