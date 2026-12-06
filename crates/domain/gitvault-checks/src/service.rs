//! Commands and queries over the ports.
//!
//! Not yet transactional and no outbox rows: legacy fires webhooks, socket
//! notifications and auto-merge from `after_commit` callbacks
//! (status.rb:48-53, deployment_status.rb). Under fundamental 08 those become
//! outbox events written with the row; that needs a `Transactional` port here.

use gitvault_core::{Oid, RepoId};

use crate::check::{
    latest_runs_for_sha, latest_runs_in_suite, update_suite_after_run_change, CheckRun, SuiteContext,
};
use crate::deployment::{
    apply_status, auto_inactive, validate_deployment_status, DeploymentState, DeploymentStatus, NewDeploymentStatus,
};
use crate::error::ChecksError;
use crate::ports::{CheckStore, DeploymentStore, StatusStore};
use crate::required::{commits_to_check, evaluate, CommitGraph, Decision, EvalOptions, ReportedCheck, ReportedSource, RequiredCheck};
use crate::state::{rollup_short_text, rollup_state, RollupState, State};
use crate::status::{validate, CommitStatus, NewStatus, PerShaLimit, StatusCounts};

/// Creates a commit status (`Statuses::Service.create_status`, service.rb:263).
pub async fn create_status<S: StatusStore>(
    store: &S,
    new: NewStatus,
    per_sha: PerShaLimit,
    now: u64,
) -> Result<CommitStatus, ChecksError> {
    let mut counts = StatusCounts::default();
    if let Some(sha) = Oid::new(&new.sha.to_ascii_lowercase()) {
        // Counted with the raw context, as legacy does.
        counts.per_sha_and_context = store.count_per_sha_and_context(new.repo, &sha, &new.context).await?;
        if per_sha != PerShaLimit::Off {
            counts.per_sha = store.count_per_sha(new.repo, &sha).await?;
        }
    }
    let valid = validate(new, counts, per_sha).map_err(ChecksError::Invalid)?;
    Ok(store.insert(&valid, now).await?)
}

/// The reported checks for some commits, in legacy `Loader` order: current
/// statuses (id order) then latest check runs (id order)
/// (status_check_evaluator/loader.rb:36-77).
pub async fn load_reported<S: StatusStore, C: CheckStore>(
    statuses: &S,
    checks: &C,
    repo: RepoId,
    commits: &[Oid],
    contexts: Option<&[String]>,
) -> Result<Vec<ReportedCheck>, ChecksError> {
    if commits.is_empty() {
        return Ok(Vec::new());
    }
    let mut out: Vec<ReportedCheck> = statuses
        .current_for_shas(repo, commits, contexts)
        .await?
        .into_iter()
        .map(|s| ReportedCheck {
            source: ReportedSource::Status { id: s.id },
            context: s.context,
            state: s.state.state(),
            integration_id: s.integration_id,
            commit: s.sha,
        })
        .collect();
    let suites = checks.suites_for_shas(repo, commits).await?;
    let ids: Vec<u64> = suites.iter().map(|s| s.id).collect();
    let runs = checks.runs_for_suites(repo, &ids).await?;
    for r in latest_runs_for_sha(&suites, &runs) {
        let suite = suites.iter().find(|s| s.id == r.check_suite_id).expect("run belongs to a loaded suite");
        out.push(ReportedCheck {
            source: ReportedSource::CheckRun { id: r.id },
            context: r.visible_name().to_owned(),
            state: r.state(),
            integration_id: Some(suite.app_id),
            commit: suite.head_sha.clone(),
        });
    }
    Ok(out)
}

/// Loads what the evaluator needs and runs it: the entry point protection
/// code will call instead of failing closed.
pub async fn evaluate_required<S: StatusStore, C: CheckStore>(
    statuses: &S,
    checks: &C,
    repo: RepoId,
    required: &[RequiredCheck],
    graph: &CommitGraph,
    opts: EvalOptions,
) -> Result<Decision, ChecksError> {
    let commits = commits_to_check(graph, opts);
    let contexts: Vec<String> = required.iter().map(|r| r.context.clone()).collect();
    let reported = load_reported(statuses, checks, repo, &commits, Some(&contexts)).await?;
    Ok(evaluate(required, &reported, graph, opts))
}

/// `CombinedStatus` for one sha (packages/actions/app/models/combined_status.rb):
/// current statuses then latest check runs, and their rollup.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CombinedStatus {
    pub sha: Oid,
    pub contexts: Vec<ReportedCheck>,
    pub state: RollupState,
    pub short_text: Option<String>,
}

pub async fn combined_status<S: StatusStore, C: CheckStore>(
    statuses: &S,
    checks: &C,
    repo: RepoId,
    sha: &Oid,
) -> Result<CombinedStatus, ChecksError> {
    let contexts = load_reported(statuses, checks, repo, std::slice::from_ref(sha), None).await?;
    let states: Vec<State> = contexts.iter().map(|c| c.state).collect();
    let state = rollup_state(&states);
    Ok(CombinedStatus { sha: sha.clone(), short_text: rollup_short_text(&states, state), contexts, state })
}

/// Saves a run (after callbacks and validation) and recomputes its suite.
pub async fn save_check_run<C: CheckStore>(
    checks: &C,
    mut run: CheckRun,
    ctx: SuiteContext,
    now: u64,
) -> Result<CheckRun, ChecksError> {
    let suite = checks.suite(run.repo, run.check_suite_id).await?.ok_or(ChecksError::NotFound)?;
    run.apply_save_callbacks(now, run.id == 0);
    run.validate().map_err(ChecksError::Invalid)?;
    let saved = checks.save_run(&run).await?;
    let runs = checks.runs_for_suites(run.repo, &[suite.id]).await?;
    let latest = latest_runs_in_suite(&runs);
    if let Some(up) = update_suite_after_run_change(&suite, &latest, ctx, now) {
        let mut s = suite;
        s.status = up.status;
        s.conclusion = up.conclusion;
        s.completed_at = up.completed_at;
        checks.save_suite(&s).await?;
    }
    Ok(saved)
}

/// Creates a deployment status, moves the deployment's latest fields, and
/// (when `auto_inactive`) marks older deployments in the environment
/// inactive. Legacy runs the last step in a deduplicated background job
/// (`CreateAutoInactiveDeploymentStatuses`, include_production = true); here it
/// runs inline.
pub async fn create_deployment_status<D: DeploymentStore>(
    store: &D,
    repo: RepoId,
    deployment_id: u64,
    new: NewDeploymentStatus,
    now: u64,
) -> Result<DeploymentStatus, ChecksError> {
    let mut deployment = store.deployment(repo, deployment_id).await?.ok_or(ChecksError::NotFound)?;
    let existing = store.statuses(repo, deployment_id).await?;
    let v = validate_deployment_status(new, &deployment, existing.first(), existing.len() as u64)
        .map_err(ChecksError::Invalid)?;
    let status = store
        .insert_status(&DeploymentStatus {
            id: 0,
            deployment_id,
            repo,
            state: v.state,
            description: v.description,
            environment: v.environment,
            environment_url: v.environment_url,
            log_url: v.log_url,
            creator_id: v.creator_id,
            integration_id: v.integration_id,
            created_at: now,
        })
        .await?;
    apply_status(&mut deployment, &status);
    store.save_deployment(&deployment).await?;
    if v.auto_inactive {
        let candidates = store.with_latest_in_environment(repo, deployment.latest_environment.as_deref()).await?;
        let to_write = auto_inactive(&deployment, Some(&status), candidates.iter().map(|(d, s)| (d, s)), true, None);
        for i in to_write {
            let inactive = store
                .insert_status(&DeploymentStatus {
                    id: 0,
                    deployment_id: i.deployment_id,
                    repo,
                    state: DeploymentState::Inactive,
                    description: None,
                    environment: i.environment,
                    environment_url: None,
                    log_url: i.log_url,
                    creator_id: i.creator_id,
                    integration_id: None,
                    created_at: now,
                })
                .await?;
            if let Some((mut d, _)) = candidates.iter().find(|(d, _)| d.id == i.deployment_id).cloned() {
                apply_status(&mut d, &inactive);
                store.save_deployment(&d).await?;
            }
        }
    }
    Ok(status)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::check::tests::{run, suite};
    use crate::check::{CheckStatus, Conclusion};
    use crate::deployment::Deployment;
    use crate::memory::{MemChecks, MemDeployments, MemStatuses};
    use crate::required::CheckCode;

    fn repo() -> RepoId {
        RepoId::new(1).unwrap()
    }

    fn sha() -> Oid {
        Oid::new(&"a".repeat(40)).unwrap()
    }

    fn new_status(ctx: &str, state: &str) -> NewStatus {
        NewStatus {
            repo: repo(),
            sha: "a".repeat(40),
            context: ctx.into(),
            state: state.into(),
            description: None,
            target_url: None,
            creator_id: 1,
            integration_id: None,
        }
    }

    #[tokio::test]
    async fn combined_status_and_required_from_store() {
        let st = MemStatuses::default();
        let ch = MemChecks::default();
        create_status(&st, new_status("ci", "failure"), PerShaLimit::Off, 1).await.unwrap();
        create_status(&st, new_status("ci", "success"), PerShaLimit::Off, 2).await.unwrap();
        let s = ch.save_suite(&suite(0)).await.unwrap();
        save_check_run(&ch, run(0, s.id, "build", CheckStatus::InProgress, None), SuiteContext::default(), 3)
            .await
            .unwrap();
        let c = combined_status(&st, &ch, repo(), &sha()).await.unwrap();
        assert_eq!(c.state, RollupState::Pending);
        assert_eq!(c.contexts.len(), 2);
        save_check_run(&ch, run(0, s.id, "build", CheckStatus::Completed, Some(Conclusion::Success)), SuiteContext::default(), 4)
            .await
            .unwrap();
        let c = combined_status(&st, &ch, repo(), &sha()).await.unwrap();
        assert_eq!((c.state, c.short_text.as_deref()), (RollupState::Success, Some("2 / 2 checks OK")));
        assert_eq!(ch.suite(repo(), s.id).await.unwrap().unwrap().conclusion, Some(Conclusion::Success));

        let graph = CommitGraph::push(sha(), Oid::new(&"1".repeat(40)).unwrap(), vec![], None);
        let req = [RequiredCheck::new("ci", None), RequiredCheck::new("build", Some(9)), RequiredCheck::new("e2e", None)];
        let d = evaluate_required(&st, &ch, repo(), &req, &graph, EvalOptions::default()).await.unwrap();
        assert_eq!(d.summary()[1], ("build", State::Success, CheckCode::Success));
        assert_eq!(d.message().unwrap(), "Required status check \"e2e\" is expected.");
    }

    #[tokio::test]
    async fn per_context_limit_from_store() {
        let st = MemStatuses::default();
        for i in 0..900 {
            create_status(&st, new_status("ci", "pending"), PerShaLimit::Off, i).await.unwrap();
        }
        let e = create_status(&st, new_status("ci", "success"), PerShaLimit::Off, 901).await.unwrap_err();
        assert!(matches!(e, ChecksError::Invalid(ref v) if v[0].message == crate::status::PER_SHA_AND_CONTEXT_MESSAGE));
        create_status(&st, new_status("other", "success"), PerShaLimit::Off, 902).await.unwrap();
    }

    #[tokio::test]
    async fn deployment_status_auto_inactive() {
        let store = MemDeployments::default();
        let mk = |created_at| Deployment {
            id: 0,
            repo: repo(),
            sha: sha(),
            git_ref: None,
            task: "deploy".into(),
            environment: Some("staging".into()),
            latest_environment: Some("staging".into()),
            transient_environment: false,
            production_environment: false,
            description: None,
            payload: None,
            creator_id: 1,
            integration_id: None,
            created_at,
            latest_status_state: None,
            latest_deployment_status_id: None,
        };
        let old = store.save_deployment(&mk(1)).await.unwrap();
        let newer = store.save_deployment(&mk(2)).await.unwrap();
        let ok = |auto| NewDeploymentStatus {
            state: "success".into(),
            description: None,
            environment: None,
            environment_url: None,
            log_url: Some("https://log/1".into()),
            creator_id: 3,
            integration_id: None,
            auto_inactive: auto,
        };
        create_deployment_status(&store, repo(), old.id, ok(None), 10).await.unwrap();
        create_deployment_status(&store, repo(), newer.id, ok(None), 20).await.unwrap();
        let old_now = store.deployment(repo(), old.id).await.unwrap().unwrap();
        assert_eq!(old_now.latest_status_state, Some(DeploymentState::Inactive));
        let inactive = store.statuses(repo(), old.id).await.unwrap();
        assert_eq!((inactive[0].creator_id, inactive[0].log_url.as_deref()), (3, Some("https://log/1")));
        assert_eq!(
            store.deployment(repo(), newer.id).await.unwrap().unwrap().latest_status_state,
            Some(DeploymentState::Success)
        );
    }
}
