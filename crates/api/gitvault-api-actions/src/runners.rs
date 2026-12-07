//! Repository self-hosted runners (`app/api/repository_runners.rb`, labels
//! via `app/api/app/actions_runner_labels_helper.rb`). JSON from
//! `app/api/serializer/actions_runners_dependency.rb`.

use std::sync::Arc;

use axum::extract::State;
use axum::response::Response;
use serde::Serialize;

use gitvault_actions::ports::{RunnerService, Upstream};
use gitvault_actions::runners::{check_repo_token_issuance, sanitize_labels, LabelType, RepoRunnerSettings, Runner, RunnerOwner, RunnerTokenKind};
use gitvault_actions::service;
use gitvault_actions::ActionsError;
use gitvault_api::response::ApiError;
use gitvault_core::ports::RepoInfo;

use crate::access::{domain, empty, enter, error_with_errors, json, paginate, respond, time_ms, with_link, Req, READ_RUNNERS, WRITE_RUNNERS};
use crate::body;
use crate::scope::RepoScope;
use crate::ActionsBackend;

/// `handle_runner_errors`: the runner service's status and message.
pub(crate) fn upstream(u: Upstream) -> ApiError {
    match u.status {
        404 => ApiError::not_found(),
        s if (400..600).contains(&s) => ApiError::new(s, u.message.unwrap_or_else(|| gitvault_api::response::default_message(s).into())),
        _ => ApiError::status(500),
    }
}

/// `actions_runner_label_hash` (actions_runners_dependency.rb:258-264), with
/// `actions_runner_label_remove_id` off.
#[derive(Serialize, Clone)]
struct LabelBody {
    id: u64,
    name: String,
    #[serde(rename = "type")]
    label_type: &'static str,
}

/// `actions_runner_hash` (actions_runners_dependency.rb:74-111) with every
/// flag at its default.
#[derive(Serialize, Clone)]
pub(crate) struct RunnerBody {
    id: u64,
    name: String,
    os: String,
    status: &'static str,
    busy: bool,
    labels: Vec<LabelBody>,
}

fn labels(r: &Runner) -> Vec<LabelBody> {
    r.labels.iter().map(|l| LabelBody { id: 0, name: l.name.clone(), label_type: l.label_type.as_str() }).collect()
}

pub(crate) fn runner_body(disabled_by_owner: bool, r: &Runner) -> RunnerBody {
    RunnerBody {
        id: r.id,
        name: r.name.clone(),
        os: r.os.clone(),
        status: r.status(disabled_by_owner).as_str(),
        busy: r.current_parallelism != 0,
        labels: labels(r),
    }
}

pub(crate) fn labels_response(r: &Runner) -> Response {
    #[derive(Serialize)]
    struct Body {
        total_count: usize,
        labels: Vec<LabelBody>,
    }
    let labels = labels(r);
    json(200, &Body { total_count: labels.len(), labels })
}

fn owner(repo: &RepoInfo) -> RunnerOwner {
    RunnerOwner::Repository(repo.id.get())
}

async fn find_runner<B: ActionsBackend>(b: &B, repo: &RepoInfo, id: &str) -> Result<Runner, ApiError> {
    let id = id.parse::<u64>().map_err(|_| ApiError::not_found())?;
    b.runners().get_runner(owner(repo), id).await.map_err(upstream)?.ok_or_else(ApiError::not_found)
}

/// actions/list-self-hosted-runners-for-repo (repository_runners.rb:90-119).
/// `name` filters by exact runner name.
pub async fn list<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
    respond(b.config(), async {
        let (_, repo) = enter(&*b, &r, READ_RUNNERS).await?;
        let mut all = b.runners().list_runners(owner(&repo)).await.map_err(upstream)?;
        if let Some(name) = r.q("name").filter(|n| !n.is_empty()) {
            all.retain(|x| x.name == name);
        }
        let off = RepoScope::runners_disabled_by_owner(&*b, &repo).await?;
        let url = format!("{}/repositories/{}/actions/runners", b.config().api_base, repo.id.get());
        let (page, link) = paginate(&all, &r, url, 30, 100);
        #[derive(Serialize)]
        struct Body {
            total_count: usize,
            runners: Vec<RunnerBody>,
        }
        let body = Body { total_count: all.len(), runners: page.iter().map(|x| runner_body(off, x)).collect() };
        Ok(with_link(json(200, &body), link))
    })
    .await
}

/// actions/get-self-hosted-runner-for-repo (repository_runners.rb:195).
pub async fn get_one<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
    respond(b.config(), async {
        let (_, repo) = enter(&*b, &r, READ_RUNNERS).await?;
        let x = find_runner(&*b, &repo, r.p("runner_id")).await?;
        Ok(json(200, &runner_body(RepoScope::runners_disabled_by_owner(&*b, &repo).await?, &x)))
    })
    .await
}

/// actions/delete-self-hosted-runner-from-repo (repository_runners.rb:222).
pub async fn delete<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
    respond(b.config(), async {
        let (_, repo) = enter(&*b, &r, WRITE_RUNNERS).await?;
        let id = r.p("runner_id").parse::<u64>().map_err(|_| ApiError::not_found())?;
        b.runners().delete_runner(owner(&repo), id).await.map_err(upstream)?;
        Ok(empty(204))
    })
    .await
}

async fn token<B: ActionsBackend>(b: &B, r: &Req, kind: RunnerTokenKind) -> Result<Response, ApiError> {
    let (p, repo) = enter(b, r, WRITE_RUNNERS).await?;
    if kind == RunnerTokenKind::Registration {
        // repository_runners.rb:17-22: `deliver_error! 403, message: "Forbidden", errors: ...`.
        let settings = RepoRunnerSettings {
            repo_runners_enabled: true,
            disabled_by_owner: RepoScope::runners_disabled_by_owner(b, &repo).await?,
            using_remote_auth_token: false,
        };
        if let Err(e) = check_repo_token_issuance(settings) {
            return match e {
                ActionsError::Forbidden(m) => Ok(error_with_errors(b.config(), 403, "Forbidden", &m)),
                e => Err(domain(e)),
            };
        }
    }
    let user = p.actor_id().ok_or_else(|| ApiError::new(401, "Requires authentication"))?;
    let t = service::issue_runner_token(b.signer(), owner(&repo), user, kind, b.now()).await.map_err(domain)?;
    #[derive(Serialize)]
    struct Body {
        token: String,
        expires_at: String,
    }
    Ok(json(201, &Body { token: t.token, expires_at: time_ms(t.expires_at) }))
}

/// actions/create-registration-token-for-repo (repository_runners.rb:16-50).
pub async fn registration_token<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
    respond(b.config(), token(&*b, &r, RunnerTokenKind::Registration)).await
}

/// actions/create-remove-token-for-repo (repository_runners.rb:122-143).
pub async fn remove_token<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
    respond(b.config(), token(&*b, &r, RunnerTokenKind::Removal)).await
}

/// actions/list-labels-for-self-hosted-runner-for-repo (repository_runners.rb:248).
pub async fn list_labels<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
    respond(b.config(), async {
        let (_, repo) = enter(&*b, &r, READ_RUNNERS).await?;
        Ok(labels_response(&find_runner(&*b, &repo, r.p("runner_id")).await?))
    })
    .await
}

pub(crate) fn custom_ids(x: &Runner) -> Vec<u64> {
    x.labels.iter().filter(|l| l.label_type == LabelType::Custom).map(|l| l.id).collect()
}

/// actions/add-custom-labels-to-self-hosted-runner-for-repo (repository_runners.rb:266;
/// actions_runner_labels_helper.rb:21-44).
pub async fn add_labels<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
    respond(b.config(), async {
        let (_, repo) = enter(&*b, &r, WRITE_RUNNERS).await?;
        let x = find_runner(&*b, &repo, r.p("runner_id")).await?;
        let names = sanitize_labels(&body::req_str_list(&body::object(&r.body)?, "labels")?);
        let x = b.runners().update_labels(owner(&repo), x.id, names, Vec::new()).await.map_err(upstream)?;
        Ok(labels_response(&x))
    })
    .await
}

/// actions/set-custom-labels-for-self-hosted-runner-for-repo (repository_runners.rb:284;
/// actions_runner_labels_helper.rb:46-69).
pub async fn set_labels<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
    respond(b.config(), async {
        let (_, repo) = enter(&*b, &r, WRITE_RUNNERS).await?;
        let x = find_runner(&*b, &repo, r.p("runner_id")).await?;
        let names = sanitize_labels(&body::req_str_list(&body::object(&r.body)?, "labels")?);
        let x = b.runners().update_labels(owner(&repo), x.id, names, custom_ids(&x)).await.map_err(upstream)?;
        Ok(labels_response(&x))
    })
    .await
}

/// actions/remove-all-custom-labels-from-self-hosted-runner-for-repo
/// (repository_runners.rb:302; actions_runner_labels_helper.rb:71-90).
pub async fn remove_all_labels<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
    respond(b.config(), async {
        let (_, repo) = enter(&*b, &r, WRITE_RUNNERS).await?;
        let x = find_runner(&*b, &repo, r.p("runner_id")).await?;
        let x = b.runners().update_labels(owner(&repo), x.id, Vec::new(), custom_ids(&x)).await.map_err(upstream)?;
        Ok(labels_response(&x))
    })
    .await
}

/// actions/remove-custom-label-from-self-hosted-runner-for-repo
/// (repository_runners.rb:320; actions_runner_labels_helper.rb:92-112).
pub async fn remove_label<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
    respond(b.config(), async {
        let (_, repo) = enter(&*b, &r, WRITE_RUNNERS).await?;
        let x = find_runner(&*b, &repo, r.p("runner_id")).await?;
        let id = x.label_to_remove(r.p("name").trim()).map_err(domain)?;
        let x = b.runners().update_labels(owner(&repo), x.id, Vec::new(), vec![id]).await.map_err(upstream)?;
        Ok(labels_response(&x))
    })
    .await
}
