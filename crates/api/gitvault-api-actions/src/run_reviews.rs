//! Deployment reviews of a run (`app/api/deployment_requests.rb`,
//! `GET .../approvals` in `app/api/workflow_runs.rb:672-707`) and job log
//! downloads (`app/api/jobs.rb`, actions/download-job-logs-for-workflow-run).
//!
//! Differences from legacy:
//! - the job log is served as `200 text/plain` directly; legacy answers a
//!   302 to a short-lived signed URL of the results service;
//! - `POST .../pending_deployments` answers the reviewed environments
//!   (`simple_environment_hash` each), not deployment objects: runs create
//!   no deployment rows here.

use std::sync::Arc;

use axum::extract::State;
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use serde_json::Value;

use gitvault_api::response::ApiError;
use gitvault_api::shared::node_id::repo_scoped_node_id;
use gitvault_core::ports::RepoInfo;

use crate::access::{domain, enter, json, nwo, respond, storage, time, web_base, Req, READ_ACTIONS};
use crate::body::{self, Json};
use crate::ports::{ActionsStore, EnvironmentRef, ReviewRequest, ReviewerRef};
use crate::ActionsBackend;

/// `simple_environment_hash` (environments_dependency.rb:54-68).
#[derive(Serialize)]
struct EnvironmentBody {
    id: u64,
    node_id: String,
    name: String,
    url: String,
    html_url: String,
    created_at: String,
    updated_at: String,
    can_admins_bypass: bool,
}

/// `graphql_simple_deployment_reviewer_hash`.
#[derive(Serialize)]
struct ReviewerBody {
    #[serde(rename = "type")]
    kind: &'static str,
    reviewer: Value,
}

/// `graphql_deployment_request_hash`.
#[derive(Serialize)]
struct PendingBody {
    environment: EnvironmentBody,
    wait_timer: u32,
    wait_timer_started_at: Option<String>,
    current_user_can_approve: bool,
    reviewers: Vec<ReviewerBody>,
}

/// `gate_approval_log_hash`.
#[derive(Serialize)]
struct ReviewBody {
    user: Value,
    state: String,
    comment: String,
    environments: Vec<EnvironmentBody>,
}

/// The deployment review and job log endpoints.
pub struct RunReviewsApi;

impl RunReviewsApi {
    fn environment<B: ActionsBackend>(b: &B, repo: &RepoInfo, e: &EnvironmentRef) -> EnvironmentBody {
        let nwo = nwo(repo);
        let encoded: String = e
            .name
            .bytes()
            .map(|c| if c.is_ascii_alphanumeric() || b"-_.~".contains(&c) { (c as char).to_string() } else { format!("%{c:02X}") })
            .collect();
        EnvironmentBody {
            id: e.id,
            node_id: repo_scoped_node_id("EN", repo.id, e.id),
            name: e.name.clone(),
            url: format!("{}/repos/{nwo}/environments/{encoded}", b.config().api_base),
            html_url: format!("{}/{nwo}/deployments/activity_log?environments_filter={encoded}", web_base(b.config())),
            created_at: time(e.created_at),
            updated_at: time(e.updated_at),
            can_admins_bypass: e.can_admins_bypass,
        }
    }

    fn run_id(r: &Req) -> Result<u64, ApiError> {
        r.p("run_id").parse::<u64>().map_err(|_| ApiError::not_found())
    }

    /// actions/get-pending-deployments-for-run (deployment_requests.rb:21-52).
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The pending deployments.
    pub async fn pending<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        respond(b.config(), async {
            let (p, repo) = enter(&*b, &r, READ_ACTIONS).await?;
            let run = Self::run_id(&r)?;
            let rows = b.store().pending_deployments(repo.id.get(), run, p.actor_id()).await.map_err(storage)?;
            let body: Vec<PendingBody> = rows
                .iter()
                .map(|d| PendingBody {
                    environment: Self::environment(&*b, &repo, &d.environment),
                    wait_timer: d.wait_timer,
                    wait_timer_started_at: d.wait_timer_started_at.map(time),
                    current_user_can_approve: d.current_user_can_approve,
                    reviewers: d
                        .reviewers
                        .iter()
                        .map(|x| match x {
                            ReviewerRef::User(id) => ReviewerBody { kind: "User", reviewer: b.user_json(*id) },
                            ReviewerRef::Team(id) => ReviewerBody { kind: "Team", reviewer: b.team_json(*id) },
                        })
                        .collect(),
                })
                .collect();
            Ok(json(200, &body))
        })
        .await
    }

    /// actions/review-pending-deployments-for-run (deployment_requests.rb:55-86):
    /// `environment_ids`, `state` (`approved` or `rejected`) and `comment`
    /// are required. Only a required reviewer of every named environment
    /// may review.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The reviewed environments.
    pub async fn review<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        respond(b.config(), async {
            let (p, repo) = enter(&*b, &r, READ_ACTIONS).await?;
            let user = p.actor_id().ok_or_else(|| ApiError::new(401, "Requires authentication"))?;
            let run = Self::run_id(&r)?;
            let data = body::object(&r.body)?;
            let environment_ids = Json::req_ids(&data, "environment_ids")?;
            let approve = match body::req_str(&data, "state")? {
                "approved" => true,
                "rejected" => false,
                _ => return Err(ApiError::validation("state must be one of: approved, rejected")),
            };
            let comment = body::req_str(&data, "comment")?.to_owned();
            let review = ReviewRequest { environment_ids, approve, comment };
            let envs = b.store().review_deployments(repo.id.get(), run, user, review).await.map_err(domain)?;
            let body: Vec<EnvironmentBody> = envs.iter().map(|e| Self::environment(&*b, &repo, e)).collect();
            Ok(json(200, &body))
        })
        .await
    }

    /// actions/get-reviews-for-run (workflow_runs.rb:672-707).
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The reviews.
    pub async fn approvals<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        respond(b.config(), async {
            let (_, repo) = enter(&*b, &r, READ_ACTIONS).await?;
            let run = Self::run_id(&r)?;
            let rows = b.store().deployment_reviews(repo.id.get(), run).await.map_err(storage)?;
            let body: Vec<ReviewBody> = rows
                .iter()
                .map(|x| ReviewBody {
                    user: b.user_json(x.user_id),
                    state: x.state.clone(),
                    comment: x.comment.clone(),
                    environments: x.environments.iter().map(|e| Self::environment(&*b, &repo, e)).collect(),
                })
                .collect();
            Ok(json(200, &body))
        })
        .await
    }

    /// actions/download-job-logs-for-workflow-run (jobs.rb:111): the log as
    /// `text/plain` (see the module docs). `:read_actions_downloads` is
    /// never public, so the caller must be signed in.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The log, or a 404.
    pub async fn job_logs<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        respond(b.config(), async {
            let (p, repo) = enter(&*b, &r, READ_ACTIONS).await?;
            if p.actor_id().is_none() {
                return Err(ApiError::not_found());
            }
            let id = r.p("job_id").parse::<u64>().map_err(|_| ApiError::not_found())?;
            let log = b.store().job_log(repo.id.get(), id).await.map_err(storage)?.ok_or_else(ApiError::not_found)?;
            let mut res = (StatusCode::OK, log).into_response();
            res.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static("text/plain; charset=utf-8"));
            Ok(res)
        })
        .await
    }
}
