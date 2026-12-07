//! Workflow runs (`app/api/workflow_runs.rb`), jobs (`app/api/jobs.rb`) and
//! artifact metadata (`app/api/artifacts.rb`). JSON from
//! `app/api/serializer/{workflows,jobs,artifacts}_dependency.rb`.

use std::sync::Arc;

use axum::extract::State;
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use serde::Serialize;
use serde_json::Value;

use gitvault_actions::ports::RunStore;
use gitvault_actions::run::{check_delete_logs, check_delete_run, Conclusion, RerunScope, RerunSource, WorkflowRun};
use gitvault_actions::service;
use gitvault_actions::storage::Artifact;
use gitvault_api::response::ApiError;
use gitvault_api::shared::node_id::repo_scoped_node_id;
use gitvault_core::ports::RepoInfo;

use crate::access::{domain, empty, enter, DELETE_ARTIFACT, json, nwo, paginate, respond, storage, time, web_base, with_link, Req, READ_ACTIONS, WRITE_ACTIONS};
use crate::body;
use crate::ports::{ActionsStore, JobDetails, RunDetails};
use crate::workflows::find_workflow;
use crate::ActionsBackend;

// ------------------------------------------------------------------ runs

/// `workflow_run_hash` (workflows_dependency.rb:11-30 over
/// `simple_workflow_run_hash`, :91-121). `pull_requests` is always empty and
/// `head_commit` is `null`: neither is modelled here.
#[derive(Serialize, Clone)]
struct RunBody {
    id: u64,
    name: String,
    node_id: String,
    head_branch: Option<String>,
    head_sha: String,
    path: String,
    display_title: String,
    run_number: u64,
    event: String,
    status: &'static str,
    conclusion: Option<&'static str>,
    workflow_id: u64,
    check_suite_id: u64,
    check_suite_node_id: String,
    url: String,
    html_url: String,
    pull_requests: Vec<Value>,
    created_at: String,
    updated_at: String,
    actor: Value,
    run_attempt: u32,
    referenced_workflows: Vec<Value>,
    run_started_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    triggering_actor: Option<Value>,
    jobs_url: String,
    logs_url: String,
    check_suite_url: String,
    artifacts_url: String,
    cancel_url: String,
    rerun_url: String,
    previous_attempt_url: Option<String>,
    workflow_url: String,
    head_commit: Value,
    repository: Value,
    head_repository: Value,
}

fn run_body<B: ActionsBackend>(b: &B, repo: &RepoInfo, d: &RunDetails, run: &WorkflowRun) -> RunBody {
    let api = &b.config().api_base;
    let nwo = nwo(repo);
    let prefix = format!("{api}/repos/{nwo}/actions/runs/{}", run.id);
    let attempt = run.current_attempt();
    RunBody {
        id: run.id,
        name: d.name.clone(),
        node_id: repo_scoped_node_id("WFR", repo.id, run.id),
        head_branch: d.head_branch.clone(),
        head_sha: d.head_sha.clone(),
        path: run.workflow_file_path.clone(),
        display_title: d.display_title.clone(),
        run_number: run.run_number,
        event: d.event.clone(),
        status: run.status.as_str(),
        conclusion: run.conclusion.map(Conclusion::as_str),
        workflow_id: run.workflow_id,
        check_suite_id: d.check_suite_id,
        check_suite_node_id: repo_scoped_node_id("CS", repo.id, d.check_suite_id),
        url: prefix.clone(),
        html_url: format!("{}/{nwo}/actions/runs/{}", web_base(b.config()), run.id),
        pull_requests: Vec::new(),
        created_at: time(run.created_at),
        updated_at: time(run.updated_at),
        actor: d.actor_id.map_or(Value::Null, |u| b.user_json(u)),
        run_attempt: attempt,
        referenced_workflows: Vec::new(),
        run_started_at: time(run.created_at),
        triggering_actor: run.latest_execution.as_ref().map(|_| d.triggering_actor_id.map_or(Value::Null, |u| b.user_json(u))),
        jobs_url: format!("{prefix}/jobs"),
        logs_url: format!("{prefix}/logs"),
        check_suite_url: format!("{api}/repos/{nwo}/check-suites/{}", d.check_suite_id),
        artifacts_url: format!("{prefix}/artifacts"),
        cancel_url: format!("{prefix}/cancel"),
        rerun_url: format!("{prefix}/rerun"),
        previous_attempt_url: (attempt > 1).then(|| format!("{prefix}/attempts/{}", attempt - 1)),
        workflow_url: format!("{api}/repos/{nwo}/actions/workflows/{}", run.workflow_id),
        head_commit: Value::Null,
        repository: b.repository_json(repo.id),
        head_repository: b.repository_json(repo.id),
    }
}

async fn load_run<B: ActionsBackend>(b: &B, repo: &RepoInfo, run_id: &str) -> Result<WorkflowRun, ApiError> {
    let id = run_id.parse::<u64>().map_err(|_| ApiError::not_found())?;
    b.runs().load_run(repo.id.get(), id).await.map_err(storage)?.ok_or_else(ApiError::not_found)
}

async fn details<B: ActionsBackend>(b: &B, repo: &RepoInfo, run_id: u64) -> Result<RunDetails, ApiError> {
    b.store().runs(repo.id.get()).await.map_err(storage)?.into_iter().find(|d| d.id == run_id).ok_or_else(ApiError::not_found)
}

/// The `status` filter matches a status or a conclusion (`WorkflowRun.status_or_conclusion`).
fn matches_filters(r: &Req, d: &RunDetails, run: &WorkflowRun) -> bool {
    let eq = |k: &str, v: Option<&str>| r.q(k).is_none_or(|want| want.is_empty() || Some(want) == v);
    eq("branch", d.head_branch.as_deref())
        && eq("event", Some(&d.event))
        && eq("head_sha", Some(&d.head_sha))
        && r.q("status").is_none_or(|s| s.is_empty() || s == run.status.as_str() || Some(s) == run.conclusion.map(Conclusion::as_str))
}

async fn list_runs<B: ActionsBackend>(b: &B, r: &Req, repo: &RepoInfo, workflow_id: Option<u64>, url: String) -> Result<Response, ApiError> {
    let mut rows = Vec::new();
    for d in b.store().runs(repo.id.get()).await.map_err(storage)? {
        if workflow_id.is_some_and(|w| w != d.workflow_id) {
            continue;
        }
        if let Some(run) = b.runs().load_run(repo.id.get(), d.id).await.map_err(storage)? {
            if matches_filters(r, &d, &run) {
                rows.push((d, run));
            }
        }
    }
    let (page, link) = paginate(&rows, r, url, 30, 100);
    #[derive(Serialize)]
    struct Body {
        total_count: usize,
        workflow_runs: Vec<RunBody>,
    }
    let body = Body { total_count: rows.len(), workflow_runs: page.iter().map(|(d, run)| run_body(b, repo, d, run)).collect() };
    Ok(with_link(json(200, &body), link))
}

/// actions/list-workflow-runs-for-repo (workflow_runs.rb:97). Filters:
/// `branch`, `event`, `status`, `head_sha`. Search-backed filters (`actor`,
/// `created`, `check_suite_id`) are not ported.
pub async fn list<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
    respond(b.config(), async {
        let (_, repo) = enter(&*b, &r, READ_ACTIONS).await?;
        let url = format!("{}/repositories/{}/actions/runs", b.config().api_base, repo.id.get());
        list_runs(&*b, &r, &repo, None, url).await
    })
    .await
}

/// actions/list-workflow-runs (workflow_runs.rb:11).
pub async fn list_for_workflow<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
    respond(b.config(), async {
        let (_, repo) = enter(&*b, &r, READ_ACTIONS).await?;
        let w = find_workflow(&*b, &repo, r.p("workflow_id")).await?;
        let url = format!("{}/repositories/{}/actions/workflows/{}/runs", b.config().api_base, repo.id.get(), r.p("workflow_id"));
        list_runs(&*b, &r, &repo, Some(w.workflow.id), url).await
    })
    .await
}

/// actions/get-workflow-run (workflow_runs.rb:239).
pub async fn get_one<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
    respond(b.config(), async {
        let (_, repo) = enter(&*b, &r, READ_ACTIONS).await?;
        let run = load_run(&*b, &repo, r.p("run_id")).await?;
        let d = details(&*b, &repo, run.id).await?;
        Ok(json(200, &run_body(&*b, &repo, &d, &run)))
    })
    .await
}

/// actions/delete-workflow-run (workflow_runs.rb:424-451).
pub async fn delete<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
    respond(b.config(), async {
        let (_, repo) = enter(&*b, &r, WRITE_ACTIONS).await?;
        let run = load_run(&*b, &repo, r.p("run_id")).await?;
        check_delete_run(&run, b.now()).map_err(domain)?;
        b.store().delete_run(repo.id.get(), run.id).await.map_err(storage)?;
        Ok(empty(204))
    })
    .await
}

async fn logs_redirect<B: ActionsBackend>(b: &B, r: &Req, attempt: Option<u32>) -> Result<Response, ApiError> {
    let (p, repo) = enter(b, r, READ_ACTIONS).await?;
    // Log downloads are never anonymous, even on public repositories.
    if p.actor_id().is_none() {
        return Err(ApiError::not_found());
    }
    let run = load_run(b, &repo, r.p("run_id")).await?;
    if let Some(zip) = b.store().logs_archive(repo.id.get(), run.id, attempt).await.map_err(storage)? {
        let mut res = (StatusCode::OK, zip).into_response();
        res.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static("application/zip"));
        let name = format!("attachment; filename=logs_{}.zip", run.id);
        res.headers_mut().insert(header::CONTENT_DISPOSITION, HeaderValue::from_str(&name).map_err(|_| ApiError::status(500))?);
        return Ok(res);
    }
    let url = b.store().logs_url(repo.id.get(), run.id, attempt).await.map_err(storage)?.ok_or_else(ApiError::not_found)?;
    let mut res = StatusCode::FOUND.into_response();
    res.headers_mut().insert(header::LOCATION, HeaderValue::from_str(&url).map_err(|_| ApiError::status(500))?);
    Ok(res)
}

/// actions/download-workflow-run-logs (workflow_runs.rb:284): the archive
/// itself (200, `application/zip`) when the store serves it
/// ([`ActionsStore::logs_archive`]), else a 302 to the results service URL
/// from [`ActionsStore::logs_url`].
pub async fn logs<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
    respond(b.config(), logs_redirect(&*b, &r, None)).await
}

/// actions/download-workflow-run-attempt-logs (workflow_runs.rb:340).
pub async fn attempt_logs<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
    respond(b.config(), async {
        let attempt = r.p("attempt").parse::<u32>().map_err(|_| ApiError::not_found())?;
        logs_redirect(&*b, &r, Some(attempt)).await
    })
    .await
}

/// actions/delete-workflow-run-logs (workflow_runs.rb:397-421).
pub async fn delete_logs<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
    respond(b.config(), async {
        let (_, repo) = enter(&*b, &r, WRITE_ACTIONS).await?;
        let run = load_run(&*b, &repo, r.p("run_id")).await?;
        check_delete_logs(&run).map_err(domain)?;
        b.store().delete_logs(repo.id.get(), run.id).await.map_err(storage)?;
        Ok(empty(204))
    })
    .await
}

/// actions/approve-workflow-run (workflow_runs.rb:454-497).
pub async fn approve<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
    respond(b.config(), async {
        let (_, repo) = enter(&*b, &r, WRITE_ACTIONS).await?;
        let run = load_run(&*b, &repo, r.p("run_id")).await?;
        service::approve(b.runs(), b.run_service(), repo.id.get(), run.id, b.now(), b.run_flags(repo.id)).await.map_err(domain)?;
        Ok(empty(201))
    })
    .await
}

async fn do_retry<B: ActionsBackend>(b: &B, r: &Req, scope: RerunScope, read_debug: bool) -> Result<Response, ApiError> {
    let (_, repo) = enter(b, r, WRITE_ACTIONS).await?;
    let data = body::object(&r.body)?;
    let debug = if read_debug { body::opt_bool(&data, "enable_debug_logging")?.unwrap_or(false) } else { false };
    let run = load_run(b, &repo, r.p("run_id")).await?;
    service::rerun(b.runs(), b.run_service(), repo.id.get(), run.id, scope, RerunSource::PublicApi, debug, b.now(), b.run_flags(repo.id))
        .await
        .map_err(domain)?;
    Ok(empty(201))
}

/// actions/re-run-workflow (workflow_runs.rb:500).
pub async fn rerun<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
    respond(b.config(), do_retry(&*b, &r, RerunScope::All, true)).await
}

/// actions/retry-workflow (workflow_runs.rb:518).
pub async fn retry<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
    respond(b.config(), do_retry(&*b, &r, RerunScope::All, false)).await
}

/// actions/re-run-workflow-failed-jobs (workflow_runs.rb:533).
pub async fn rerun_failed<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
    respond(b.config(), do_retry(&*b, &r, RerunScope::FailedJobs, true)).await
}

async fn do_cancel<B: ActionsBackend>(b: &B, r: &Req, force: bool) -> Result<Response, ApiError> {
    let (_, repo) = enter(b, r, WRITE_ACTIONS).await?;
    let run = load_run(b, &repo, r.p("run_id")).await?;
    service::cancel_run(b.runs(), b.run_service(), repo.id.get(), run.id, force, b.now(), b.run_flags(repo.id)).await.map_err(domain)?;
    Ok(empty(202))
}

/// actions/cancel-workflow-run (workflow_runs.rb:550-592).
pub async fn cancel<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
    respond(b.config(), do_cancel(&*b, &r, false)).await
}

/// actions/force-cancel-workflow-run (workflow_runs.rb:595-637).
pub async fn force_cancel<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
    respond(b.config(), do_cancel(&*b, &r, true)).await
}

// ------------------------------------------------------------------ jobs

/// `job_hash` (jobs_dependency.rb:11-77).
#[derive(Serialize, Clone)]
struct JobBody {
    id: u64,
    run_id: u64,
    workflow_name: String,
    head_branch: Option<String>,
    run_url: String,
    run_attempt: u32,
    node_id: String,
    head_sha: String,
    url: String,
    html_url: String,
    status: &'static str,
    conclusion: Option<&'static str>,
    created_at: String,
    started_at: Option<String>,
    completed_at: Option<String>,
    name: String,
    steps: Vec<Value>,
    check_run_url: String,
    labels: Vec<String>,
    runner_id: Option<u64>,
    runner_name: Option<String>,
    runner_group_id: Option<u64>,
    runner_group_name: Option<String>,
}

fn job_body<B: ActionsBackend>(b: &B, repo: &RepoInfo, run: Option<&RunDetails>, j: &JobDetails) -> JobBody {
    let api = &b.config().api_base;
    let nwo = nwo(repo);
    JobBody {
        id: j.id,
        run_id: j.run_id,
        workflow_name: run.map(|d| d.name.clone()).unwrap_or_default(),
        head_branch: run.and_then(|d| d.head_branch.clone()),
        run_url: format!("{api}/repos/{nwo}/actions/runs/{}", j.run_id),
        run_attempt: j.run_attempt.max(1),
        node_id: repo_scoped_node_id("CR", repo.id, j.id),
        head_sha: j.head_sha.clone(),
        url: format!("{api}/repos/{nwo}/actions/jobs/{}", j.id),
        html_url: format!("{}/{nwo}/actions/runs/{}/job/{}", web_base(b.config()), j.run_id, j.id),
        status: j.status.as_str(),
        conclusion: j.conclusion.map(Conclusion::as_str),
        created_at: time(j.created_at),
        started_at: j.started_at.map(time),
        completed_at: j.completed_at.map(time),
        name: j.name.clone(),
        steps: j
            .steps
            .iter()
            .map(|st| {
                serde_json::json!({
                    "name": st.name,
                    "status": st.status.as_str(),
                    "conclusion": st.conclusion.map(Conclusion::as_str),
                    "number": st.number,
                    "started_at": st.started_at.map(time),
                    "completed_at": st.completed_at.map(time),
                })
            })
            .collect(),
        check_run_url: format!("{api}/repos/{nwo}/check-runs/{}", j.id),
        labels: j.labels.clone(),
        runner_id: j.runner_id,
        runner_name: j.runner_name.clone(),
        runner_group_id: j.runner_group_id,
        runner_group_name: j.runner_group_name.clone(),
    }
}

/// actions/list-jobs-for-workflow-run (jobs.rb:10-35). `filter=latest`
/// (default) keeps the latest attempt's jobs; `filter=all` keeps every attempt.
pub async fn list_jobs<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
    respond(b.config(), async {
        let (_, repo) = enter(&*b, &r, READ_ACTIONS).await?;
        let run = load_run(&*b, &repo, r.p("run_id")).await?;
        let d = details(&*b, &repo, run.id).await.ok();
        let mut jobs = b.store().jobs(repo.id.get(), run.id).await.map_err(storage)?;
        if r.q("filter") != Some("all") {
            let latest = run.current_attempt();
            jobs.retain(|j| j.run_attempt.max(1) == latest);
        }
        let url = format!("{}/repositories/{}/actions/runs/{}/jobs", b.config().api_base, repo.id.get(), run.id);
        let (page, link) = paginate(&jobs, &r, url, 30, 100);
        #[derive(Serialize)]
        struct Body {
            total_count: usize,
            jobs: Vec<JobBody>,
        }
        let body = Body { total_count: jobs.len(), jobs: page.iter().map(|j| job_body(&*b, &repo, d.as_ref(), j)).collect() };
        Ok(with_link(json(200, &body), link))
    })
    .await
}

/// actions/get-job-for-workflow-run (jobs.rb:60).
pub async fn get_job<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
    respond(b.config(), async {
        let (_, repo) = enter(&*b, &r, READ_ACTIONS).await?;
        let id = r.p("job_id").parse::<u64>().map_err(|_| ApiError::not_found())?;
        let j = b.store().job(repo.id.get(), id).await.map_err(storage)?.ok_or_else(ApiError::not_found)?;
        let d = details(&*b, &repo, j.run_id).await.ok();
        Ok(json(200, &job_body(&*b, &repo, d.as_ref(), &j)))
    })
    .await
}

// ------------------------------------------------------------- artifacts

#[derive(Serialize, Clone)]
struct ArtifactRun {
    id: u64,
    repository_id: u64,
    head_repository_id: u64,
    head_branch: Option<String>,
    head_sha: String,
}

/// `artifact_hash` (artifacts_dependency.rb:15-61).
#[derive(Serialize, Clone)]
struct ArtifactBody {
    id: u64,
    node_id: String,
    name: String,
    size_in_bytes: u64,
    url: String,
    archive_download_url: String,
    expired: bool,
    digest: Option<String>,
    created_at: String,
    updated_at: String,
    expires_at: String,
    workflow_run: Option<ArtifactRun>,
}

/// Legacy (v1) global id: `base64("0" + type.length + ":" + type + id)`.
fn legacy_node_id(type_name: &str, id: u64) -> String {
    STANDARD.encode(format!("0{}:{type_name}{id}", type_name.len()))
}

async fn artifact_body<B: ActionsBackend>(b: &B, repo: &RepoInfo, a: &Artifact) -> Result<ArtifactBody, ApiError> {
    let url = format!("{}/repos/{}/actions/artifacts/{}", b.config().api_base, nwo(repo), a.id);
    let mut workflow_run = None;
    if let Some(run_id) = a.workflow_run_id {
        if let (Some(run), Ok(d)) = (b.runs().load_run(repo.id.get(), run_id).await.map_err(storage)?, details(b, repo, run_id).await) {
            workflow_run = Some(ArtifactRun {
                id: run.id,
                repository_id: run.repository_id,
                head_repository_id: run.head_repository_id,
                head_branch: d.head_branch,
                head_sha: d.head_sha,
            });
        }
    }
    Ok(ArtifactBody {
        id: a.id,
        node_id: legacy_node_id("Artifact", a.id),
        name: a.name.clone(),
        size_in_bytes: a.size,
        archive_download_url: format!("{url}/zip"),
        url,
        expired: a.expired(b.now()),
        digest: a.digest.clone(),
        created_at: time(a.created_at),
        updated_at: time(a.created_at),
        expires_at: time(a.effective_expires_at()),
        workflow_run,
    })
}

async fn list_artifacts_inner<B: ActionsBackend>(b: &B, r: &Req, run_id: Option<&str>) -> Result<Response, ApiError> {
    let (_, repo) = enter(b, r, READ_ACTIONS).await?;
    let mut rows = b.store().artifacts(repo.id.get()).await.map_err(storage)?;
    let url = match run_id {
        Some(id) => {
            let run = load_run(b, &repo, id).await?;
            rows.retain(|a| a.workflow_run_id == Some(run.id));
            format!("{}/repositories/{}/actions/runs/{}/artifacts", b.config().api_base, repo.id.get(), run.id)
        }
        None => format!("{}/repositories/{}/actions/artifacts", b.config().api_base, repo.id.get()),
    };
    if let Some(name) = r.q("name").filter(|n| !n.is_empty()) {
        rows.retain(|a| a.name == name);
    }
    let (page, link) = paginate(&rows, r, url, 30, 100);
    let mut artifacts = Vec::with_capacity(page.len());
    for a in &page {
        artifacts.push(artifact_body(b, &repo, a).await?);
    }
    #[derive(Serialize)]
    struct Body {
        total_count: usize,
        artifacts: Vec<ArtifactBody>,
    }
    Ok(with_link(json(200, &Body { total_count: rows.len(), artifacts }), link))
}

/// actions/list-artifacts-for-repo (artifacts.rb:55).
pub async fn list_artifacts<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
    respond(b.config(), list_artifacts_inner(&*b, &r, None)).await
}

/// actions/list-workflow-run-artifacts (artifacts.rb:8).
pub async fn list_run_artifacts<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
    respond(b.config(), async {
        let id = r.p("run_id").to_owned();
        list_artifacts_inner(&*b, &r, Some(&id)).await
    })
    .await
}

async fn find_artifact<B: ActionsBackend>(b: &B, repo: &RepoInfo, id: &str) -> Result<Artifact, ApiError> {
    let id = id.parse::<u64>().map_err(|_| ApiError::not_found())?;
    b.store().artifacts(repo.id.get()).await.map_err(storage)?.into_iter().find(|a| a.id == id).ok_or_else(ApiError::not_found)
}

/// actions/get-artifact (artifacts.rb:37).
pub async fn get_artifact<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
    respond(b.config(), async {
        let (_, repo) = enter(&*b, &r, READ_ACTIONS).await?;
        let a = find_artifact(&*b, &repo, r.p("artifact_id")).await?;
        Ok(json(200, &artifact_body(&*b, &repo, &a).await?))
    })
    .await
}

/// actions/delete-artifact (artifacts.rb:222).
pub async fn delete_artifact<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
    respond(b.config(), async {
        let (_, repo) = enter(&*b, &r, DELETE_ARTIFACT).await?;
        let a = find_artifact(&*b, &repo, r.p("artifact_id")).await?;
        b.store().delete_artifact(repo.id.get(), a.id).await.map_err(storage)?;
        Ok(empty(204))
    })
    .await
}
