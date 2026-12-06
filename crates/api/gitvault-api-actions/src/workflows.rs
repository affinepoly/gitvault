//! Workflows (`app/api/workflows.rb`), JSON from `simple_workflow_hash`
//! (`app/api/serializer/workflows_dependency.rb:203-264`).

use std::sync::Arc;

use axum::extract::State;
use axum::response::Response;
use serde::Serialize;
use serde_json::Value;

use gitvault_actions::workflow::{check_dispatch, disable_api, enable_api, full_path_from_filename, DYNAMIC_BASE_PATH};
use gitvault_api::response::ApiError;
use gitvault_api::shared::node_id::repo_scoped_node_id;
use gitvault_core::ports::RepoInfo;

use crate::access::{domain, empty, enter, json, nwo, paginate, respond, storage, time_ms, web_base, with_link, Req, READ_ACTIONS, WRITE_ACTIONS};
use crate::body;
use crate::ports::{ActionsStore, WorkflowDispatcher, WorkflowRow};
use crate::ActionsBackend;

#[derive(Serialize, Clone)]
pub struct WorkflowBody {
    id: u64,
    node_id: String,
    name: String,
    path: String,
    state: &'static str,
    created_at: String,
    updated_at: String,
    url: String,
    html_url: String,
    badge_url: String,
}

pub fn workflow_body<B: ActionsBackend>(b: &B, repo: &RepoInfo, row: &WorkflowRow) -> WorkflowBody {
    let w = &row.workflow;
    let web = web_base(b.config());
    let nwo = nwo(repo);
    let filename = w.path.rsplit('/').next().unwrap_or(&w.path);
    let mut name = if w.name.is_empty() { w.path.clone() } else { gitvault_actions::workflow::url_safe_name(&w.name) };
    if name.is_empty() {
        name = ".gitvault".into();
    }
    let (badge_url, html_url) = if w.path.starts_with(DYNAMIC_BASE_PATH) {
        (format!("{web}/{nwo}/actions/workflows/{filename}/badge.svg"), format!("{web}/{nwo}/actions/workflows/{filename}"))
    } else {
        (format!("{web}/{nwo}/workflows/{name}/badge.svg"), format!("{web}/{nwo}/blob/{}/{}", repo.default_branch, w.path))
    };
    WorkflowBody {
        id: w.id,
        node_id: repo_scoped_node_id("W", repo.id, w.id),
        name: w.name.clone(),
        path: w.path.clone(),
        state: w.state.as_str(),
        created_at: time_ms(row.created_at),
        updated_at: time_ms(row.updated_at),
        url: format!("{}/repos/{nwo}/actions/workflows/{}", b.config().api_base, w.id),
        html_url,
        badge_url,
    }
}

/// `repo.workflows.non_required.find_from_id_or_filename` (workflows.rb:192-209).
pub async fn find_workflow<B: ActionsBackend>(b: &B, repo: &RepoInfo, param: &str) -> Result<WorkflowRow, ApiError> {
    let rows = b.store().workflows(repo.id.get()).await.map_err(storage)?;
    let by_id = param.parse::<u64>().ok();
    let path = full_path_from_filename(param);
    rows.into_iter()
        .filter(|r| !r.workflow.required())
        .find(|r| Some(r.workflow.id) == by_id || r.workflow.path == path || r.workflow.path == param)
        .ok_or_else(ApiError::not_found)
}

/// actions/list-repo-workflows (workflows.rb:9).
pub async fn list<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
    respond(b.config(), async {
        let (_, repo) = enter(&*b, &r, READ_ACTIONS).await?;
        let rows: Vec<WorkflowRow> =
            b.store().workflows(repo.id.get()).await.map_err(storage)?.into_iter().filter(|w| !w.workflow.required()).collect();
        let url = format!("{}/repositories/{}/actions/workflows", b.config().api_base, repo.id.get());
        let (page, link) = paginate(&rows, &r, url, 30, 100);
        #[derive(Serialize)]
        struct Body {
            total_count: usize,
            workflows: Vec<WorkflowBody>,
        }
        let body = Body { total_count: rows.len(), workflows: page.iter().map(|w| workflow_body(&*b, &repo, w)).collect() };
        Ok(with_link(json(200, &body), link))
    })
    .await
}

/// actions/get-workflow (workflows.rb:24).
pub async fn get_one<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
    respond(b.config(), async {
        let (_, repo) = enter(&*b, &r, READ_ACTIONS).await?;
        let w = find_workflow(&*b, &repo, r.p("workflow_id")).await?;
        Ok(json(200, &workflow_body(&*b, &repo, &w)))
    })
    .await
}

/// actions/enable-workflow (workflows.rb:119-141). Churn detection needs the
/// repository's activity, which is not available here; it is treated as not
/// churning.
pub async fn enable<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
    respond(b.config(), async {
        let (_, repo) = enter(&*b, &r, WRITE_ACTIONS).await?;
        let mut w = find_workflow(&*b, &repo, r.p("workflow_id")).await?;
        let now = b.now();
        enable_api(&mut w.workflow, false, now).map_err(domain)?;
        w.updated_at = now;
        b.store().save_workflow(w).await.map_err(storage)?;
        Ok(empty(204))
    })
    .await
}

/// actions/disable-workflow (workflows.rb:144-162).
pub async fn disable<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
    respond(b.config(), async {
        let (_, repo) = enter(&*b, &r, WRITE_ACTIONS).await?;
        let mut w = find_workflow(&*b, &repo, r.p("workflow_id")).await?;
        disable_api(&mut w.workflow).map_err(domain)?;
        w.updated_at = b.now();
        b.store().save_workflow(w).await.map_err(storage)?;
        Ok(empty(204))
    })
    .await
}

/// actions/create-workflow-dispatch (workflows.rb:56-116). Input processing
/// against the workflow's declared inputs (`process_inputs`) is the
/// dispatcher's job.
pub async fn dispatch<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
    respond(b.config(), async {
        let (p, repo) = enter(&*b, &r, WRITE_ACTIONS).await?;
        let w = find_workflow(&*b, &repo, r.p("workflow_id")).await?;
        if w.workflow.disabled() {
            return Err(ApiError::validation("Cannot trigger a 'workflow_dispatch' on a disabled workflow"));
        }
        let data = body::object(&r.body)?;
        let ref_input = body::req_str(&data, "ref")?.to_owned();
        let return_details = body::opt_bool(&data, "return_run_details")?.unwrap_or(false);
        let inputs = data.get("inputs").cloned().unwrap_or(Value::Null);
        let qualified = b
            .dispatcher()
            .resolve_ref(repo.id.get(), ref_input.clone())
            .await
            .ok_or_else(|| ApiError::validation(format!("No ref found for: {ref_input}")))?;
        let trigger = b.dispatcher().has_dispatch_trigger(repo.id.get(), w.workflow.path.clone(), qualified.clone()).await;
        let inputs_len = if inputs.is_null() { 0 } else { inputs.to_string().len() };
        check_dispatch(&w.workflow, trigger, inputs_len).map_err(domain)?;
        let actor = p.actor_id().ok_or_else(|| ApiError::new(401, "Requires authentication"))?;
        let run_id = b
            .dispatcher()
            .dispatch(repo.id.get(), actor, w.workflow.path.clone(), qualified, inputs)
            .await
            .map_err(|u| match u.status {
                422 => ApiError::validation(u.message.unwrap_or_else(|| "Workflow dispatch failed due to invalid request".into())),
                _ => ApiError::new(500, "Failed to run workflow dispatch"),
            })?;
        if !return_details {
            return Ok(empty(204));
        }
        #[derive(Serialize)]
        struct Body {
            workflow_run_id: u64,
            run_url: String,
            html_url: String,
        }
        let nwo = nwo(&repo);
        Ok(json(
            200,
            &Body {
                workflow_run_id: run_id,
                run_url: format!("{}/repos/{nwo}/actions/runs/{run_id}", b.config().api_base),
                html_url: format!("{}/{nwo}/actions/runs/{run_id}", web_base(b.config())),
            },
        ))
    })
    .await
}
