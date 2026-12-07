//! Use cases that combine the domain rules with the ports. Authorization
//! (`control_access :write_actions`, etc.) is the caller's job (fundamental 07).

use crate::error::{ActionsError, RerunVerb};
use crate::ports::{CredentialKind, CredentialStore, RunService, RunStore, SecretKeys, StoreOutcome, TokenSigner, Upstream};
use crate::run::{cancel_failure, decide_cancel, plan_approval, plan_rerun, CancelDecision, RerunPlan, RerunScope, RerunSource, RunFlags, WorkflowRun};
use crate::runners::{registration_token_scope, RunnerOwner, RunnerToken, RunnerTokenKind, RUNNER_TOKEN_TTL};
use crate::secrets::{pack_for_storage, validate_org_secret, validate_secret, SecretOwner, Visibility};
use crate::variables::{validate_new_org_variable, validate_new_variable};
use crate::Timestamp;

/// What happened to a cancel request (the API answers 202 for both).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CancelOutcome {
    Requested,
    CompletedLocally,
}

async fn load<S: RunStore>(store: &S, repository_id: u64, run_id: u64) -> Result<WorkflowRun, ActionsError> {
    store.load_run(repository_id, run_id).await?.ok_or(ActionsError::NotFound)
}

/// `POST .../cancel` / `.../force-cancel` (app/api/workflow_runs.rb:550-636).
pub async fn cancel_run<S: RunStore, R: RunService>(
    store: &S,
    runs: &R,
    repository_id: u64,
    run_id: u64,
    force: bool,
    now: Timestamp,
    flags: RunFlags,
) -> Result<CancelOutcome, ActionsError> {
    let run = load(store, repository_id, run_id).await?;
    match decide_cancel(&run, force, now, flags)? {
        CancelDecision::CompleteStuckRerunLocally => {
            if store.complete_stuck_rerun(repository_id, run_id, now).await? {
                Ok(CancelOutcome::CompletedLocally)
            } else {
                Err(ActionsError::Upstream { message: "Failed to cancel workflow run".into() })
            }
        }
        CancelDecision::CallRunService { force } => match runs.cancel(&run, force).await {
            Ok(()) => {
                store.mark_cancel_requested(repository_id, run_id, now).await?;
                Ok(CancelOutcome::Requested)
            }
            Err(Upstream { status, .. }) => Err(cancel_failure(status, flags)),
        },
    }
}

async fn submit_rerun<S: RunStore, R: RunService>(store: &S, runs: &R, run: &WorkflowRun, plan: RerunPlan) -> Result<RerunPlan, ActionsError> {
    runs.request_rerun(run, &plan)
        .await
        .map_err(|u| ActionsError::Upstream { message: u.message.unwrap_or_else(|| "Failed to rerun workflow".into()) })?;
    store.reset_for_rerun(run.repository_id, run.id, &plan).await?;
    Ok(plan)
}

/// `retry_workflow` (app/api/workflow_runs.rb:844-863) and job rerun.
#[allow(clippy::too_many_arguments)]
pub async fn rerun<S: RunStore, R: RunService>(
    store: &S,
    runs: &R,
    repository_id: u64,
    run_id: u64,
    scope: RerunScope,
    source: RerunSource,
    enable_debug_logging: bool,
    now: Timestamp,
    flags: RunFlags,
) -> Result<RerunPlan, ActionsError> {
    let run = load(store, repository_id, run_id).await?;
    let plan = plan_rerun(&run, scope, source, enable_debug_logging, now, flags)
        .map_err(|refusal| ActionsError::Rerun { refusal, verb: RerunVerb::Retry })?;
    submit_rerun(store, runs, &run, plan).await
}

/// `POST .../approve` (app/api/workflow_runs.rb:454-497).
pub async fn approve<S: RunStore, R: RunService>(
    store: &S,
    runs: &R,
    repository_id: u64,
    run_id: u64,
    now: Timestamp,
    flags: RunFlags,
) -> Result<RerunPlan, ActionsError> {
    let run = load(store, repository_id, run_id).await?;
    let plan = plan_approval(&run, now, flags)?;
    submit_rerun(store, runs, &run, plan).await
}

/// Registration / removal token issuance (app/api/repository_runners.rb:46-49, 139-142).
///
/// Removal tokens carry a `:remove` suffix on the scope so the signer
/// issues a token that only removes runners: each token has one purpose.
pub async fn issue_runner_token<T: TokenSigner>(
    signer: &T,
    owner: RunnerOwner,
    user_id: u64,
    kind: RunnerTokenKind,
    now: Timestamp,
) -> Result<RunnerToken, ActionsError> {
    let expires_at = now + RUNNER_TOKEN_TTL;
    let scope = match kind {
        RunnerTokenKind::Registration => registration_token_scope(owner),
        RunnerTokenKind::Removal => format!("{}:remove", registration_token_scope(owner)),
    };
    let token = signer
        .sign(user_id, &scope, expires_at)
        .await
        .map_err(|u| ActionsError::Upstream { message: u.message.unwrap_or_else(|| "Failed to sign token".into()) })?;
    Ok(RunnerToken { token, expires_at })
}

fn kredz_error(u: Upstream) -> ActionsError {
    match u.status {
        422 | 400 => ActionsError::invalid(u.message.unwrap_or_else(|| "Unprocessable Entity".into())),
        404 => ActionsError::NotFound,
        409 => ActionsError::conflict(u.message.unwrap_or_else(|| "Conflict".into())),
        503 => ActionsError::Unavailable("Secrets unavailable. Please try again later.".into()),
        _ => ActionsError::Upstream { message: u.message.unwrap_or_else(|| "Secret was not stored".into()) },
    }
}

/// `PUT .../secrets/:name` for repo, environment and org secrets
/// (app/api/actions_secrets.rb:147-195; organization_actions_secrets.rb:147-190).
/// `visibility` is `None` for repo/env secrets (stored as `VISIBILITY_OWNER`).
#[allow(clippy::too_many_arguments)]
pub async fn put_secret<K: SecretKeys, C: CredentialStore>(
    keys: &K,
    creds: &C,
    owner: SecretOwner,
    name: &str,
    encrypted_value: &str,
    key_id: &str,
    visibility: Option<Option<Visibility>>,
    now: Timestamp,
) -> Result<StoreOutcome, ActionsError> {
    let vis = match visibility {
        None => {
            validate_secret(name, encrypted_value)?;
            Visibility::Owner
        }
        Some(v) => {
            validate_org_secret(name, encrypted_value, v.as_ref())?;
            v.expect("validated")
        }
    };
    let (current, _) = keys.current_key(owner).await.map_err(|_| ActionsError::Upstream { message: "Unable to parse key material.".into() })?;
    let packed = pack_for_storage(encrypted_value, key_id, current)?;
    creds.store(CredentialKind::Secret, owner, name, packed, vis, now).await.map_err(kredz_error)
}

/// `POST .../variables` (app/api/actions_variables.rb:104-140). Rails sends
/// `Base64.strict_encode64(value)` to Varz (`:125`). Legacy relies on Varz to
/// refuse an existing name (`already_exists`, passed through by
/// `rescue_from_variables_errors`); this port checks first and answers 409 with
/// a placeholder message, since the Varz text is not in the legacy tree.
pub async fn create_variable<C: CredentialStore>(
    creds: &C,
    owner: SecretOwner,
    name: &str,
    value: &str,
    visibility: Option<Option<Visibility>>,
    now: Timestamp,
) -> Result<StoreOutcome, ActionsError> {
    let vis = match visibility {
        None => {
            validate_new_variable(Some(name), Some(value))?;
            Visibility::Owner
        }
        Some(v) => {
            validate_new_org_variable(Some(name), Some(value), v.as_ref())?;
            v.expect("validated")
        }
    };
    if creds.fetch(CredentialKind::Variable, owner, name).await.map_err(kredz_error)?.is_some() {
        return Err(ActionsError::conflict("Already exists"));
    }
    let encoded = crate::secrets::base64_strict_encode(value.as_bytes());
    creds.store(CredentialKind::Variable, owner, name, encoded, vis, now).await.map_err(kredz_error)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::{MemCredentials, MemRunService, MemRuns, MemSecretKeys, MemTokenSigner};
    use crate::run::tests::{run, NOW};
    use crate::run::{Conclusion, Status};
    use crate::secrets::{base64_strict_decode, embed};
    use crate::HOUR;

    #[tokio::test]
    async fn cancel_through_ports() {
        let store = MemRuns::default();
        let svc = MemRunService::default();
        let mut r = run();
        r.status = Status::InProgress;
        r.conclusion = None;
        r.latest_execution.as_mut().unwrap().completed = false;
        store.insert(r);
        let out = cancel_run(&store, &svc, 10, 1, false, NOW, RunFlags::default()).await.unwrap();
        assert_eq!(out, CancelOutcome::Requested);
        assert_eq!(svc.cancels.lock().unwrap().as_slice(), &[(1, false)]);
        assert_eq!(store.get(10, 1).unwrap().cancelled_at, Some(NOW));

        *svc.fail_with.lock().unwrap() = Some(Upstream { status: 404, message: None });
        let f = RunFlags { cancel_run_handle_404: true, ..RunFlags::default() };
        let e = cancel_run(&store, &svc, 10, 1, false, NOW, f).await.unwrap_err();
        assert_eq!(e.message(), "Cannot cancel a workflow run that is not in progress.");
        assert_eq!(cancel_run(&store, &svc, 10, 2, false, NOW, f).await, Err(ActionsError::NotFound));
    }

    #[tokio::test]
    async fn stuck_rerun_completes_locally() {
        let store = MemRuns::default();
        let svc = MemRunService::default();
        let mut r = run();
        r.status = Status::Queued;
        r.conclusion = None;
        r.updated_at = NOW - 13 * HOUR;
        store.insert(r);
        let f = RunFlags { cancel_stuck_rerun: true, ..RunFlags::default() };
        assert_eq!(cancel_run(&store, &svc, 10, 1, false, NOW, f).await, Ok(CancelOutcome::CompletedLocally));
        assert!(store.get(10, 1).unwrap().cancelled());
        assert!(svc.cancels.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn rerun_and_approve() {
        let store = MemRuns::default();
        let svc = MemRunService::default();
        store.insert(run());
        let plan = rerun(&store, &svc, 10, 1, RerunScope::FailedJobs, RerunSource::PublicApi, false, NOW, RunFlags::default()).await.unwrap();
        assert_eq!(plan.attempt, 2);
        assert_eq!(store.get(10, 1).unwrap().status, Status::Queued);
        let e = rerun(&store, &svc, 10, 1, RerunScope::All, RerunSource::PublicApi, false, NOW, RunFlags::default()).await.unwrap_err();
        assert_eq!(e.message(), "This workflow is already running");

        let mut fork = run();
        fork.id = 2;
        fork.conclusion = Some(Conclusion::ActionRequired);
        fork.triggered_by_pull_request = true;
        fork.head_repository_id = 99;
        store.insert(fork);
        approve(&store, &svc, 10, 2, NOW, RunFlags::default()).await.unwrap();
        assert_eq!(svc.reruns.lock().unwrap().len(), 2);
    }

    #[tokio::test]
    async fn runner_token() {
        let t = issue_runner_token(&MemTokenSigner, RunnerOwner::Repository(4), 7, RunnerTokenKind::Registration, NOW).await.unwrap();
        assert_eq!(t.expires_at, NOW + HOUR);
        assert_eq!(t.token, format!("7:RegisterActionsRunner:4:{}", NOW + HOUR));
    }

    #[tokio::test]
    async fn secrets_through_ports() {
        let keys = MemSecretKeys { key_id: 42 };
        let creds = MemCredentials::with_limit(1);
        let owner = SecretOwner::Repository(1);
        assert_eq!(put_secret(&keys, &creds, owner, "A", "Zm9v", "42", None, NOW).await, Ok(StoreOutcome::Created));
        let raw = creds.raw_value(CredentialKind::Secret, owner, "A").unwrap();
        assert_eq!(base64_strict_decode(&raw).unwrap(), embed(42, b"foo"));
        assert_eq!(put_secret(&keys, &creds, owner, "A", "YmFy", "42", None, NOW).await, Ok(StoreOutcome::Updated));
        assert!(matches!(put_secret(&keys, &creds, owner, "B", "YmFy", "42", None, NOW).await, Err(ActionsError::Invalid(_))));
        assert!(put_secret(&keys, &creds, owner, "C", "YmFy", "41", None, NOW).await.is_err());

        let org = SecretOwner::Organization(1);
        let e = put_secret(&keys, &creds, org, "A", "Zm9v", "42", Some(None), NOW).await.unwrap_err();
        assert_eq!(e.message(), "Unknown visibility.");
        assert!(put_secret(&keys, &creds, org, "A", "Zm9v", "42", Some(Some(Visibility::Selected(vec![1]))), NOW).await.is_ok());
    }

    #[tokio::test]
    async fn variables_through_ports() {
        let creds = MemCredentials::with_limit(10);
        let owner = SecretOwner::Repository(1);
        assert!(create_variable(&creds, owner, "V", "1", None, NOW).await.is_ok());
        assert!(matches!(create_variable(&creds, owner, "V", "1", None, NOW).await, Err(ActionsError::StateConflict(_))));
        assert_eq!(create_variable(&creds, owner, "W", "", None, NOW).await.unwrap_err().message(), "Variable value cannot be empty.");
    }
}
