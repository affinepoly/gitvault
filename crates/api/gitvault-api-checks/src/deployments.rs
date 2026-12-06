//! Deployments (`app/api/deployments.rb`) and deployment statuses
//! (`app/api/deployment_statuses.rb`).

use std::collections::HashMap;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, Query, RawQuery, State};
use axum::http::HeaderMap;
use axum::response::Response;
use serde::Serialize;
use serde_json::Value;

use gitvault_api::shared::request::{find_repo, Authed};
use gitvault_checks::deployment::{
    check_deletable, commit_statuses_failed, validate_deployment, Deployment, DeploymentState, NewDeployment,
    NewDeploymentStatus,
};
use gitvault_checks::ports::DeploymentStore;
use gitvault_checks::service::{combined_status, create_deployment_status};
use gitvault_checks::{ChecksError, Invalid};
use gitvault_core::auth::Action;
use gitvault_core::ports::RepoInfo;

use crate::common::{
    actor_id, app_id, caller, check_access, empty, internal, invalid, invalid_request, ok, opt_bool, opt_string, page,
    parse_id, parse_object, ref_to_sha, repo_access, respond, with_link, Fail, Result,
};
use crate::{serial, ChecksBackend};

/// repos/list-deployments (deployments.rb:11-36): newest first, filtered by
/// the non-blank `ref`, `sha`, `task` and `environment` parameters.
pub async fn list<B: ChecksBackend>(
    State(b): State<Arc<B>>,
    Path(id): Path<String>,
    Query(q): Query<HashMap<String, String>>,
    RawQuery(raw): RawQuery,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let cfg = b.config().clone();
    respond(&cfg, async {
        let p = caller(&*b, &auth, &headers)?;
        let repo = repo_access(&*b, &p, &id, Action::ReadDeployments, None).await?;
        let mut rows = b.list_deployments(repo.id).await.map_err(internal)?;
        let f = |k: &str| q.get(k).map(String::as_str).filter(|v| !v.is_empty());
        if let Some(v) = f("ref") {
            rows.retain(|d| d.git_ref.as_deref() == Some(v));
        }
        if let Some(v) = f("sha") {
            rows.retain(|d| d.sha.as_str() == v);
        }
        if let Some(v) = f("task") {
            rows.retain(|d| d.task == v);
        }
        if let Some(v) = f("environment") {
            rows.retain(|d| d.environment.as_deref() == Some(v));
        }
        rows.sort_by_key(|x| std::cmp::Reverse(x.id));
        let (rows, link) = page(&cfg, &rows, &q, raw.as_deref(), &format!("/repositories/{id}/deployments"));
        let body: Vec<_> = rows.iter().map(|d| serial::deployment(&*b, &repo, d)).collect();
        Ok(with_link(ok(200, &body), link))
    })
    .await
}

/// `api_error(:Deployment, :required_contexts, :invalid, contexts:)`.
#[derive(Serialize)]
struct ContextsError {
    contexts: Vec<ContextState>,
    resource: &'static str,
    field: &'static str,
    code: &'static str,
}

#[derive(Serialize)]
struct ContextState {
    context: String,
    state: &'static str,
}

/// repos/create-deployment (deployments.rb:43-103). `auto_merge` is not
/// performed (see the crate report): the deployment is created as if it were
/// `false`.
pub async fn create<B: ChecksBackend>(
    State(b): State<Arc<B>>,
    Path(id): Path<String>,
    auth: Authed,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = b.config().clone();
    respond(&cfg, async {
        let p = caller(&*b, &auth, &headers)?;
        let repo = repo_access(&*b, &p, &id, Action::WriteDeployments, None).await?;
        let data = parse_object(&body)?;
        let git_ref = opt_string(&data, "ref")?;
        // find_ref (deployments.rb:136-144).
        let no_ref = || Fail::status(422, format!("No ref found for: {}", git_ref.as_deref().unwrap_or("")));
        let sha = match &git_ref {
            Some(r) => ref_to_sha(&*b, &repo, r).await?.ok_or_else(no_ref)?,
            None => return Err(no_ref()),
        };
        let required_contexts = match data.get("required_contexts") {
            None | Some(Value::Null) => None,
            Some(Value::Array(a)) => Some(
                a.iter()
                    .map(|v| v.as_str().map(str::to_owned))
                    .collect::<Option<Vec<_>>>()
                    .ok_or_else(|| invalid_request("For 'items', is not a string."))?,
            ),
            Some(v) => return Err(invalid_request(&format!("For 'required_contexts', {v} is not an array."))),
        };
        let new = NewDeployment {
            repo: repo.id,
            sha: sha.as_str().to_owned(),
            git_ref: git_ref.clone(),
            // Column default 'deploy'.
            task: opt_string(&data, "task")?.unwrap_or_else(|| "deploy".into()),
            // Column default 'production'; only an explicit `production`
            // defaults production_environment to true (deployments.rb:61-63).
            production_environment: Some(
                opt_bool(&data, "production_environment")?
                    .unwrap_or(opt_string(&data, "environment")?.as_deref() == Some("production")),
            ),
            environment: Some(opt_string(&data, "environment")?.unwrap_or_else(|| "production".into())),
            transient_environment: opt_bool(&data, "transient_environment")?,
            description: opt_string(&data, "description")?,
            payload: data.get("payload").filter(|v| !v.is_null()).map(Value::to_string),
            creator_id: actor_id(&p).unwrap_or(0),
            integration_id: app_id(&*b, &p),
            required_contexts,
        };
        // failed_commit_statuses? (deployments.rb:89-94).
        let combined = combined_status(b.statuses(), b.checks(), repo.id, &sha).await.map_err(internal)?;
        let reported: Vec<_> = combined.contexts.iter().map(|c| (c.context.clone(), c.state)).collect();
        if commit_statuses_failed(new.required_contexts.as_deref(), &reported) {
            let err = ContextsError {
                contexts: reported.iter().map(|(c, s)| ContextState { context: c.clone(), state: s.as_str() }).collect(),
                resource: "Deployment",
                field: "required_contexts",
                code: "invalid",
            };
            return Err(Fail::Errors {
                status: 409,
                message: format!("Conflict: Commit status checks failed for {}.", git_ref.as_deref().unwrap_or("")),
                errors: serde_json::to_string(&[err]).expect("serializes"),
            });
        }
        let (oid, transient, production) = validate_deployment(&new).map_err(|e| invalid("Deployment", &e))?;
        let d = Deployment {
            id: 0,
            repo: repo.id,
            sha: oid,
            git_ref: new.git_ref,
            task: new.task,
            latest_environment: new.environment.clone(),
            environment: new.environment,
            transient_environment: transient,
            production_environment: production,
            description: new.description,
            payload: new.payload,
            creator_id: new.creator_id,
            integration_id: new.integration_id,
            created_at: b.now(),
            latest_status_state: None,
            latest_deployment_status_id: None,
        };
        let saved = b.deployments().save_deployment(&d).await.map_err(internal)?;
        Ok(ok(201, &serial::deployment(&*b, &repo, &saved)))
    })
    .await
}

async fn find_deployment<B: ChecksBackend>(b: &B, repo: &RepoInfo, raw: &str) -> Result<Deployment> {
    b.deployments().deployment(repo.id, parse_id(raw)?).await.map_err(internal)?.ok_or_else(Fail::not_found)
}

/// repos/get-deployment (deployments.rb:106-113).
pub async fn get_one<B: ChecksBackend>(
    State(b): State<Arc<B>>,
    Path((id, dep)): Path<(String, String)>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let cfg = b.config().clone();
    respond(&cfg, async {
        let p = caller(&*b, &auth, &headers)?;
        let repo = repo_access(&*b, &p, &id, Action::ReadDeployments, None).await?;
        let d = find_deployment(&*b, &repo, &dep).await?;
        Ok(ok(200, &serial::deployment(&*b, &repo, &d)))
    })
    .await
}

/// repos/delete-deployment (deployments.rb:116-134).
pub async fn delete<B: ChecksBackend>(
    State(b): State<Arc<B>>,
    Path((id, dep)): Path<(String, String)>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let cfg = b.config().clone();
    respond(&cfg, async {
        let p = caller(&*b, &auth, &headers)?;
        let repo = repo_access(&*b, &p, &id, Action::WriteDeployments, None).await?;
        let d = find_deployment(&*b, &repo, &dep).await?;
        let same_env =
            b.list_deployments(repo.id).await.map_err(internal)?.iter().filter(|o| o.environment == d.environment).count();
        if let Err(e @ ChecksError::ActiveDeploymentNotDeletable) = check_deletable(&d, same_env as u64, b.now()) {
            return Err(Fail::Errors {
                status: 422,
                message: "Validation Failed".into(),
                errors: Value::Array(vec![Value::from(e.to_string())]).to_string(),
            });
        }
        b.delete_deployment(repo.id, d.id).await.map_err(internal)?;
        Ok(empty(204))
    })
    .await
}

/// `find_repo_deployment!` then `control_access` (deployment_statuses.rb:123-127):
/// the deployment is looked up before access is checked.
async fn deployment_access<B: ChecksBackend>(
    b: &B,
    p: &gitvault_core::auth::Principal,
    id: &str,
    dep: &str,
    action: Action,
) -> Result<(RepoInfo, Deployment)> {
    let repo = find_repo(b, id).await?;
    let d = find_deployment(b, &repo, dep).await?;
    check_access(b, p, &repo, action, None)?;
    Ok((repo, d))
}

/// repos/create-deployment-status (deployment_statuses.rb:14-93).
pub async fn create_status<B: ChecksBackend>(
    State(b): State<Arc<B>>,
    Path((id, dep)): Path<(String, String)>,
    auth: Authed,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = b.config().clone();
    respond(&cfg, async {
        let p = caller(&*b, &auth, &headers)?;
        let (repo, d) = deployment_access(&*b, &p, &id, &dep, Action::WriteDeployments).await?;
        let data = parse_object(&body)?;
        let state = opt_string(&data, "state")?.unwrap_or_default();
        if DeploymentState::parse(&state).is_none() {
            return Err(Fail::Errors {
                status: 422,
                message: "Validation Failed".into(),
                errors: r#"[{"resource":"DeploymentStatus","code":"custom","field":"state","message":"state is not included in the list"}]"#.into(),
            });
        }
        let target_url = opt_string(&data, "target_url")?;
        let new = NewDeploymentStatus {
            state,
            description: opt_string(&data, "description")?,
            environment: opt_string(&data, "environment")?,
            environment_url: opt_string(&data, "environment_url")?,
            log_url: opt_string(&data, "log_url")?.or(target_url),
            creator_id: actor_id(&p).unwrap_or(0),
            integration_id: app_id(&*b, &p),
            auto_inactive: Some(opt_bool(&data, "auto_inactive")?.unwrap_or(true)),
        };
        match create_deployment_status(b.deployments(), repo.id, d.id, new, b.now()).await {
            Ok(s) => Ok(ok(201, &serial::deployment_status(&*b, &repo, &s))),
            // log_url errors are reported on target_url (deployment_statuses.rb:83-88).
            Err(ChecksError::Invalid(errs)) => {
                let mut errs: Vec<Invalid> = errs.into_iter().filter(|e| e.field != "log_url").collect::<Vec<_>>();
                if let Err(more) = log_url_errors(&data) {
                    errs.extend(more);
                }
                Err(invalid("DeploymentStatus", &errs))
            }
            Err(e) => Err(crate::common::domain("DeploymentStatus", e)),
        }
    })
    .await
}

/// The `log_url` validation, renamed to `target_url`.
fn log_url_errors(data: &serde_json::Map<String, Value>) -> std::result::Result<(), Vec<Invalid>> {
    let url = data
        .get("log_url")
        .and_then(Value::as_str)
        .or_else(|| data.get("target_url").and_then(Value::as_str));
    match url {
        Some(u) if !u.is_empty() && !u.starts_with("http") => Err(vec![Invalid::new("target_url", "must use http(s) scheme")]),
        _ => Ok(()),
    }
}

/// repos/list-deployment-statuses (deployment_statuses.rb:96-106): newest first.
pub async fn list_statuses<B: ChecksBackend>(
    State(b): State<Arc<B>>,
    Path((id, dep)): Path<(String, String)>,
    Query(q): Query<HashMap<String, String>>,
    RawQuery(raw): RawQuery,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let cfg = b.config().clone();
    respond(&cfg, async {
        let p = caller(&*b, &auth, &headers)?;
        let (repo, d) = deployment_access(&*b, &p, &id, &dep, Action::ReadDeployments).await?;
        let rows = b.deployments().statuses(repo.id, d.id).await.map_err(internal)?;
        let path = format!("/repositories/{id}/deployments/{dep}/statuses");
        let (rows, link) = page(&cfg, &rows, &q, raw.as_deref(), &path);
        let body: Vec<_> = rows.iter().map(|s| serial::deployment_status(&*b, &repo, s)).collect();
        Ok(with_link(ok(200, &body), link))
    })
    .await
}

/// repos/get-deployment-status (deployment_statuses.rb:109-119).
pub async fn get_status<B: ChecksBackend>(
    State(b): State<Arc<B>>,
    Path((id, dep, status_id)): Path<(String, String, String)>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let cfg = b.config().clone();
    respond(&cfg, async {
        let p = caller(&*b, &auth, &headers)?;
        let (repo, d) = deployment_access(&*b, &p, &id, &dep, Action::ReadDeployments).await?;
        let sid = parse_id(&status_id)?;
        let rows = b.deployments().statuses(repo.id, d.id).await.map_err(internal)?;
        let s = rows.into_iter().find(|s| s.id == sid).ok_or_else(Fail::not_found)?;
        Ok(ok(200, &serial::deployment_status(&*b, &repo, &s)))
    })
    .await
}
