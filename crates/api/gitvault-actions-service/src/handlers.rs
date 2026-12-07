//! The endpoint handlers.

use std::collections::BTreeMap;
use std::marker::PhantomData;
use std::sync::Arc;
use std::time::Duration;

use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post, put};
use axum::Router;
use gitvault_actions::runners::RunnerOwner;
use gitvault_actions_engine::crypto::Guid;
use gitvault_actions_engine::jobs::{Completion, StepUpdate};
use gitvault_actions_engine::model::{JobRecord, RunnerRecord};
use gitvault_actions_engine::runners::RegisterRequest;
use gitvault_actions_engine::store::EngineStore;
use gitvault_actions_engine::EngineError;
use serde_json::{json, Value};

use crate::form::FormBody;
use crate::ActionsService;

/// The longest JSON body accepted from a runner.
const MAX_JSON: usize = 4 * 1024 * 1024;
/// How long a message poll waits for work.
const POLL_SECS: u64 = 50;

/// The runner endpoints over an application `T`.
pub struct Service<T>(PhantomData<T>);

type Q = Query<BTreeMap<String, String>>;

impl<T: ActionsService> Service<T> {
    /// The router.
    ///
    /// # Returns
    /// Every runner endpoint, to be served for the paths
    /// [`crate::ServicePath::matches`] accepts.
    pub fn routes() -> Router<Arc<T>> {
        Router::new()
            .route("/api/v3/actions/runner-registration", post(Self::runner_registration))
            .route("/api/v3/actions/runners/register", post(Self::register))
            .route("/api/v3/repos/{owner}/{repo}/actions/runner-groups", get(Self::repo_groups))
            .route("/api/v3/orgs/{org}/actions/runner-groups", get(Self::org_groups))
            .route("/api/v3/repos/{owner}/{repo}/actions/runners", get(Self::repo_runners))
            .route("/api/v3/orgs/{org}/actions/runners", get(Self::org_runners))
            .route("/api/v3/repos/{owner}/{repo}/actions/runners/{id}", delete(Self::repo_delete))
            .route("/api/v3/orgs/{org}/actions/runners/{id}", delete(Self::org_delete))
            .route("/_services/actions/oauth2/token", post(Self::oauth_token))
            .route("/_services/actions/pipelines/_apis/connectionData", get(Self::connection_data))
            .route("/_services/actions/broker/session", post(Self::create_session).delete(Self::delete_session))
            .route("/_services/actions/broker/message", get(Self::message))
            .route("/_services/actions/broker/acknowledge", post(Self::acknowledge))
            .route("/_services/actions/run/acquirejob", post(Self::acquire))
            .route("/_services/actions/run/renewjob", post(Self::renew))
            .route("/_services/actions/run/completejob", post(Self::complete))
            .route("/_services/actions/results/twirp/{service}/{method}", post(Self::results))
            .route("/_services/actions/blobs/{*path}", put(Self::blob))
            .route("/_services/actions/oidc/token", get(Self::id_token))
            .route("/_services/token/.well-known/openid-configuration", get(Self::openid_configuration))
            .route("/_services/token/.well-known/jwks", get(Self::jwks))
    }

    // ------------------------------------------------------------ helpers

    fn json(status: u16, v: Value) -> Response {
        let mut r = (StatusCode::from_u16(status).unwrap_or(StatusCode::OK), v.to_string()).into_response();
        r.headers_mut().insert(header::CONTENT_TYPE, "application/json; charset=utf-8".parse().expect("static header"));
        if status == 401 {
            // The runner's service client fetches an access token only
            // after a bearer challenge.
            r.headers_mut().insert(header::WWW_AUTHENTICATE, "Bearer".parse().expect("static header"));
        }
        r
    }

    /// A REST-style error (registration endpoints).
    fn api_error(e: &EngineError) -> Response {
        Self::json(e.status(), json!({ "message": e.public_message() }))
    }

    fn broker_error(e: &EngineError) -> Response {
        let kind = match e {
            EngineError::NotFound => "RunnerSessionInvalid",
            EngineError::Unauthorized => "RunnerNotFound",
            _ => "",
        };
        Self::json(e.status(), json!({ "source": "actions-broker-listener", "errorKind": kind, "statusCode": e.status(), "errorMessage": e.public_message() }))
    }

    fn run_error(e: &EngineError) -> Response {
        Self::json(e.status(), json!({ "source": "actions-run-service", "statusCode": e.status(), "errorMessage": e.public_message() }))
    }

    fn twirp_error(e: &EngineError) -> Response {
        let code = match e.status() {
            401 => "unauthenticated",
            403 => "permission_denied",
            404 => "not_found",
            422 => "invalid_argument",
            _ => "internal",
        };
        Self::json(e.status(), json!({ "code": code, "msg": e.public_message() }))
    }

    fn bearer<'h>(headers: &'h HeaderMap, scheme: &str) -> Option<&'h str> {
        let v = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
        let (s, t) = v.split_once(' ')?;
        s.eq_ignore_ascii_case(scheme).then_some(t.trim())
    }

    fn body(bytes: &Bytes) -> Result<Value, EngineError> {
        if bytes.len() > MAX_JSON {
            return Err(EngineError::invalid("Body too large"));
        }
        // The runner may send a UTF-8 byte order mark.
        let b = bytes.strip_prefix(b"\xef\xbb\xbf".as_slice()).unwrap_or(bytes);
        serde_json::from_slice(b).map_err(|_| EngineError::invalid("Problems parsing JSON"))
    }

    fn s(v: &Value, k: &str) -> String {
        match v.get(k) {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Number(n)) => n.to_string(),
            _ => String::new(),
        }
    }

    async fn runner(state: &T, headers: &HeaderMap) -> Result<RunnerRecord, EngineError> {
        let token = Self::bearer(headers, "Bearer").ok_or(EngineError::Unauthorized)?;
        let e = state.engine();
        e.authenticate_runner(token, e.now()).await
    }

    /// The runner a run-service call acts for: the runner's own token, or
    /// the runtime token of the job the body names (the listener renews
    /// and the worker completes with the job's credentials).
    async fn job_runner(state: &T, headers: &HeaderMap, body: &Value) -> Result<RunnerRecord, EngineError> {
        if let Ok(r) = Self::runner(state, headers).await {
            return Ok(r);
        }
        let job = Self::job(state, headers).await?;
        let named = Guid::parse(&Self::s(body, "jobId")).ok_or(EngineError::Unauthorized)?;
        if job.external_id != named {
            return Err(EngineError::Unauthorized);
        }
        let id = job.runner.as_ref().map(|r| r.id).ok_or(EngineError::Unauthorized)?;
        state.engine().store().runner(id).await?.filter(|r| !r.retired).ok_or(EngineError::Unauthorized)
    }

    async fn job(state: &T, headers: &HeaderMap) -> Result<JobRecord, EngineError> {
        let token = Self::bearer(headers, "Bearer").ok_or(EngineError::Unauthorized)?;
        let e = state.engine();
        e.authenticate_job(token, e.now()).await
    }

    /// Checks a RemoteAuth token against the owner a path names.
    async fn remote(state: &T, headers: &HeaderMap, path_owner: Option<RunnerOwner>, removal: bool) -> Result<RunnerOwner, EngineError> {
        let token = Self::bearer(headers, "RemoteAuth").ok_or(EngineError::Unauthorized)?;
        let e = state.engine();
        // Registration and removal tokens are single-purpose.
        let (owner, _) = e.verify_runner_token(token, removal, e.now()).await?;
        match path_owner {
            Some(p) if p != owner => Err(EngineError::NotFound),
            _ => Ok(owner),
        }
    }

    /// The owner of a configuration URL (`https://host/<org>` or
    /// `https://host/<owner>/<repo>`).
    async fn owner_of_url(state: &T, url: &str) -> Option<RunnerOwner> {
        let rest = url.split_once("://").map(|(_, r)| r).unwrap_or(url);
        let path = rest.split_once('/').map(|(_, p)| p).unwrap_or("");
        let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
        match parts.as_slice() {
            [org] => state.resolve_owner((*org).to_owned(), None).await,
            [owner, repo] => state.resolve_owner((*owner).to_owned(), Some((*repo).to_owned())).await,
            _ => None,
        }
    }

    // ------------------------------------------------------- registration

    async fn runner_registration(State(state): State<Arc<T>>, headers: HeaderMap, body: Bytes) -> Response {
        let r = async {
            let b = Self::body(&body)?;
            let removal = Self::s(&b, "runner_event") == "remove";
            let url_owner = Self::owner_of_url(&state, &Self::s(&b, "url")).await.ok_or(EngineError::NotFound)?;
            Self::remote(&state, &headers, Some(url_owner), removal).await?;
            Ok::<_, EngineError>(json!({
                "url": state.engine().config().tenant_url(),
                "token_schema": "OAuthAccessToken",
                "token": "-",
                "use_v2_flow": true,
            }))
        }
        .await;
        match r {
            Ok(v) => Self::json(200, v),
            Err(e) => Self::api_error(&e),
        }
    }

    async fn groups(state: Arc<T>, headers: HeaderMap, owner: Option<RunnerOwner>) -> Response {
        let r = async {
            let owner = Self::remote(&state, &headers, Some(owner.ok_or(EngineError::NotFound)?), false).await?;
            let groups = state.engine().groups_of(owner).await?;
            let list: Vec<Value> =
                groups.iter().map(|g| json!({ "id": g.id, "name": g.name, "default": g.is_default(), "is_hosted": false })).collect();
            Ok::<_, EngineError>(json!({ "total_count": list.len(), "runner_groups": list }))
        }
        .await;
        match r {
            Ok(v) => Self::json(200, v),
            Err(e) => Self::api_error(&e),
        }
    }

    async fn repo_groups(State(state): State<Arc<T>>, Path((owner, repo)): Path<(String, String)>, headers: HeaderMap) -> Response {
        let o = state.resolve_owner(owner, Some(repo)).await;
        Self::groups(state, headers, o).await
    }

    async fn org_groups(State(state): State<Arc<T>>, Path(org): Path<String>, headers: HeaderMap) -> Response {
        let o = state.resolve_owner(org, None).await;
        Self::groups(state, headers, o).await
    }

    fn runner_json(state: &T, r: &RunnerRecord) -> Value {
        let c = state.engine().config();
        json!({
            "id": r.id,
            "name": r.name,
            "os": r.os,
            "runner_group_id": r.group_id,
            "version": r.version,
            "updates_disabled": r.disable_update,
            "ephemeral": r.ephemeral,
            "labels": r.labels.iter().map(|l| json!({ "id": l.id, "name": l.name, "type": if l.system { "system" } else { "custom" } })).collect::<Vec<_>>(),
            "authorization": {
                "authorization_url": c.authorization_url(),
                "server_url": c.broker_url(),
                "client_id": r.client_id.as_str(),
            },
        })
    }

    async fn runners(state: Arc<T>, headers: HeaderMap, owner: Option<RunnerOwner>, q: BTreeMap<String, String>) -> Response {
        let r = async {
            let owner = Self::remote(&state, &headers, Some(owner.ok_or(EngineError::NotFound)?), false).await?;
            let name = q.get("name").cloned().unwrap_or_default();
            let rows = state.engine().store().runners(owner).await?;
            let list: Vec<Value> = rows
                .iter()
                .filter(|r| !r.retired && (name.is_empty() || r.name.eq_ignore_ascii_case(&name)))
                .map(|r| Self::runner_json(&state, r))
                .collect();
            Ok::<_, EngineError>(json!({ "total_count": list.len(), "runners": list }))
        }
        .await;
        match r {
            Ok(v) => Self::json(200, v),
            Err(e) => Self::api_error(&e),
        }
    }

    async fn repo_runners(State(state): State<Arc<T>>, Path((owner, repo)): Path<(String, String)>, Query(q): Q, headers: HeaderMap) -> Response {
        let o = state.resolve_owner(owner, Some(repo)).await;
        Self::runners(state, headers, o, q).await
    }

    async fn org_runners(State(state): State<Arc<T>>, Path(org): Path<String>, Query(q): Q, headers: HeaderMap) -> Response {
        let o = state.resolve_owner(org, None).await;
        Self::runners(state, headers, o, q).await
    }

    async fn register(State(state): State<Arc<T>>, headers: HeaderMap, body: Bytes) -> Response {
        let r = async {
            let b = Self::body(&body)?;
            let url_owner = Self::owner_of_url(&state, &Self::s(&b, "url")).await.ok_or(EngineError::NotFound)?;
            let owner = Self::remote(&state, &headers, Some(url_owner), false).await?;
            let labels = b
                .get("labels")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|l| {
                            let name = l.get("name")?.as_str()?.to_owned();
                            let system = match l.get("type") {
                                Some(Value::Number(n)) => n.as_u64() == Some(0),
                                Some(Value::String(s)) => s.eq_ignore_ascii_case("system"),
                                _ => false,
                            };
                            Some((name, system))
                        })
                        .collect()
                })
                .unwrap_or_default();
            let req = RegisterRequest {
                name: Self::s(&b, "name"),
                group_id: b.get("group_id").and_then(Value::as_u64).filter(|g| *g > 0),
                labels,
                public_key: Self::s(&b, "public_key"),
                ephemeral: b.get("ephemeral").and_then(Value::as_bool).unwrap_or(false),
                disable_update: b.get("updates_disabled").and_then(Value::as_bool).unwrap_or(false),
                version: Self::s(&b, "version"),
                replace: b.get("replace").and_then(Value::as_bool).unwrap_or(false),
            };
            let runner = state.engine().register_runner(owner, req).await?;
            Ok::<_, EngineError>(Self::runner_json(&state, &runner))
        }
        .await;
        match r {
            Ok(v) => Self::json(200, v),
            Err(e) => Self::api_error(&e),
        }
    }

    async fn remove(state: Arc<T>, headers: HeaderMap, owner: Option<RunnerOwner>, id: String) -> Response {
        let r = async {
            let owner = Self::remote(&state, &headers, Some(owner.ok_or(EngineError::NotFound)?), true).await?;
            let id: u64 = id.parse().map_err(|_| EngineError::NotFound)?;
            if !state.engine().remove_runner(owner, id).await? {
                return Err(EngineError::NotFound);
            }
            Ok::<_, EngineError>(())
        }
        .await;
        match r {
            Ok(()) => StatusCode::NO_CONTENT.into_response(),
            Err(e) => Self::api_error(&e),
        }
    }

    async fn repo_delete(State(state): State<Arc<T>>, Path((owner, repo, id)): Path<(String, String, String)>, headers: HeaderMap) -> Response {
        let o = state.resolve_owner(owner, Some(repo)).await;
        Self::remove(state, headers, o, id).await
    }

    async fn org_delete(State(state): State<Arc<T>>, Path((org, id)): Path<(String, String)>, headers: HeaderMap) -> Response {
        let o = state.resolve_owner(org, None).await;
        Self::remove(state, headers, o, id).await
    }

    // ------------------------------------------------------------- OAuth

    async fn oauth_token(State(state): State<Arc<T>>, body: Bytes) -> Response {
        let Some(form) = FormBody::parse(&body) else {
            return Self::json(400, json!({ "error": "invalid_request" }));
        };
        if form.get("grant_type") != Some("client_credentials")
            || form.get("client_assertion_type") != Some("urn:ietf:params:oauth:client-assertion-type:jwt-bearer")
        {
            return Self::json(400, json!({ "error": "unsupported_grant_type" }));
        }
        match state.engine().oauth_token(form.get("client_assertion").unwrap_or_default()).await {
            Ok(t) => Self::json(200, json!({ "access_token": t.access_token, "token_type": "Bearer", "expires_in": t.expires_in })),
            Err(EngineError::Unauthorized) => Self::json(401, json!({ "error": "invalid_client" })),
            Err(e) => Self::json(e.status(), json!({ "error": "server_error" })),
        }
    }

    // ------------------------------------------------------------ broker

    async fn create_session(State(state): State<Arc<T>>, headers: HeaderMap, body: Bytes) -> Response {
        let r = async {
            let runner = Self::runner(&state, &headers).await?;
            let b = Self::body(&body)?;
            let owner_name = Self::s(&b, "ownerName");
            let s = state.engine().create_session(&runner, &owner_name).await?;
            Ok::<_, EngineError>(json!({
                "sessionId": s.id.as_str(),
                "ownerName": s.owner_name,
                "agent": { "id": runner.id, "name": runner.name, "version": runner.version, "osDescription": b.pointer("/agent/osDescription").cloned().unwrap_or(Value::Null) },
                "useFipsEncryption": false,
                "brokerSession": true,
            }))
        }
        .await;
        match r {
            Ok(v) => Self::json(200, v),
            Err(e) => Self::broker_error(&e),
        }
    }

    async fn connection_data(State(state): State<Arc<T>>, headers: HeaderMap) -> Response {
        match Self::runner(&state, &headers).await {
            Ok(runner) => Self::json(200, state.engine().connection_data(&runner)),
            Err(e) => Self::broker_error(&e),
        }
    }

    async fn delete_session(State(state): State<Arc<T>>, Query(q): Q, headers: HeaderMap) -> Response {
        let r = async {
            let runner = Self::runner(&state, &headers).await?;
            state.engine().delete_session(&runner, q.get("sessionId").map(String::as_str).unwrap_or_default()).await
        }
        .await;
        match r {
            Ok(()) => Self::json(200, json!({})),
            Err(e) => Self::broker_error(&e),
        }
    }

    async fn message(State(state): State<Arc<T>>, Query(q): Q, headers: HeaderMap) -> Response {
        let runner = match Self::runner(&state, &headers).await {
            Ok(r) => r,
            Err(e) => return Self::broker_error(&e),
        };
        let session = q.get("sessionId").cloned().unwrap_or_default();
        let e = state.engine();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(POLL_SECS);
        loop {
            match e.poll_message(state.host(), &runner, &session).await {
                Ok(Some(m)) => {
                    return Self::json(200, json!({ "messageId": m.message_id, "messageType": m.message_type, "body": m.body }));
                }
                Ok(None) => {}
                Err(err) => return Self::broker_error(&err),
            }
            let now = tokio::time::Instant::now();
            if now >= deadline {
                return StatusCode::ACCEPTED.into_response();
            }
            let wait = (deadline - now).min(Duration::from_secs(5));
            let _ = tokio::time::timeout(wait, e.wait_for_work()).await;
        }
    }

    async fn acknowledge(State(state): State<Arc<T>>, headers: HeaderMap) -> Response {
        match Self::runner(&state, &headers).await {
            Ok(_) => Self::json(200, json!({})),
            Err(e) => Self::broker_error(&e),
        }
    }

    // ------------------------------------------------------- run service

    async fn acquire(State(state): State<Arc<T>>, headers: HeaderMap, body: Bytes) -> Response {
        let r = async {
            let runner = Self::runner(&state, &headers).await?;
            let b = Self::body(&body)?;
            state.engine().acquire_job(state.host(), &runner, &Self::s(&b, "jobMessageId")).await
        }
        .await;
        match r {
            Ok(v) => Self::json(200, v),
            Err(e) => Self::run_error(&e),
        }
    }

    async fn renew(State(state): State<Arc<T>>, headers: HeaderMap, body: Bytes) -> Response {
        let r = async {
            let b = Self::body(&body)?;
            let runner = Self::job_runner(&state, &headers, &b).await?;
            let until = state.engine().renew_job(&runner, &Self::s(&b, "planId"), &Self::s(&b, "jobId")).await?;
            Ok::<_, EngineError>(json!({ "lockedUntil": gitvault_actions_engine::message::JobMessage::time(until) }))
        }
        .await;
        match r {
            Ok(v) => Self::json(200, v),
            Err(e) => Self::run_error(&e),
        }
    }

    /// The runner's `TaskResult` (a camelCase name or its number).
    fn task_result(v: Option<&Value>) -> String {
        match v {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Number(n)) => match n.as_u64() {
                Some(0) => "succeeded",
                Some(1) => "succeededWithIssues",
                Some(3) | Some(5) => "canceled",
                Some(4) => "skipped",
                _ => "failed",
            }
            .into(),
            _ => String::new(),
        }
    }

    /// A timeline record state (`pending`, `inProgress`, `completed` or 0–2).
    fn record_state(v: Option<&Value>) -> String {
        match v {
            Some(Value::String(s)) if s.eq_ignore_ascii_case("inProgress") => "in_progress".into(),
            Some(Value::String(s)) => s.to_ascii_lowercase(),
            Some(Value::Number(n)) => match n.as_u64() {
                Some(1) => "in_progress",
                Some(2) => "completed",
                _ => "pending",
            }
            .into(),
            _ => String::new(),
        }
    }

    fn time(v: Option<&Value>) -> Option<i64> {
        let s = v?.as_str()?;
        // `YYYY-MM-DDTHH:MM:SS[.fff][Z|+00:00]`
        let b = s.as_bytes();
        if b.len() < 19 {
            return None;
        }
        let n = |r: std::ops::Range<usize>| s.get(r)?.parse::<i64>().ok();
        let (y, m, d, hh, mm, ss) = (n(0..4)?, n(5..7)?, n(8..10)?, n(11..13)?, n(14..16)?, n(17..19)?);
        // Days from civil (Howard Hinnant's algorithm).
        let y = if m <= 2 { y - 1 } else { y };
        let era = y.div_euclid(400);
        let yoe = y - era * 400;
        let mp = (m + 9) % 12;
        let doy = (153 * mp + 2) / 5 + d - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        let days = era * 146_097 + doe - 719_468;
        Some(days * 86_400 + hh * 3_600 + mm * 60 + ss)
    }

    async fn complete(State(state): State<Arc<T>>, headers: HeaderMap, body: Bytes) -> Response {
        let r = async {
            let b = Self::body(&body)?;
            let runner = Self::job_runner(&state, &headers, &b).await?;
            let outputs = b
                .get("outputs")
                .and_then(Value::as_object)
                .map(|o| {
                    o.iter()
                        .filter(|(_, v)| !v.get("isSecret").and_then(Value::as_bool).unwrap_or(false))
                        .filter_map(|(k, v)| Some((k.clone(), v.get("value")?.as_str()?.to_owned())))
                        .collect()
                })
                .unwrap_or_default();
            let steps = b
                .get("stepResults")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .map(|s| StepUpdate {
                            external_id: Self::s(s, "external_id"),
                            number: s.get("number").and_then(Value::as_u64).unwrap_or(0) as u32,
                            name: Self::s(s, "name"),
                            status: Self::record_state(s.get("status")),
                            conclusion: Self::task_result(s.get("conclusion")),
                            started_at: Self::time(s.get("started_at")),
                            completed_at: Self::time(s.get("completed_at")),
                        })
                        .collect()
                })
                .unwrap_or_default();
            let c = Completion {
                plan_id: Self::s(&b, "planId"),
                job_id: Self::s(&b, "jobId"),
                conclusion: Self::task_result(b.get("conclusion")),
                outputs,
                steps,
            };
            state.engine().complete_job(state.host(), &runner, c).await
        }
        .await;
        match r {
            Ok(()) => Self::json(200, json!({})),
            Err(e) => Self::run_error(&e),
        }
    }

    // --------------------------------------------------- results service

    async fn results(State(state): State<Arc<T>>, Path((service, method)): Path<(String, String)>, headers: HeaderMap, body: Bytes) -> Response {
        let r = async {
            let job = Self::job(&state, &headers).await?;
            let b = Self::body(&body)?;
            // The ids in the body must be the job's own.
            let job_ext = Self::s(&b, "workflow_job_run_backend_id");
            if !job_ext.is_empty() && !job_ext.eq_ignore_ascii_case(job.external_id.as_str()) {
                return Err(EngineError::NotFound);
            }
            let e = state.engine();
            match (service.as_str(), method.as_str()) {
                ("results.services.receiver.Receiver", "GetStepLogsSignedBlobURL") => {
                    let step = Self::s(&b, "step_backend_id");
                    Ok(e.blob_answer(&e.log_upload_url(&job, Some(&step)), "logs_url"))
                }
                ("results.services.receiver.Receiver", "GetJobLogsSignedBlobURL") => Ok(e.blob_answer(&e.log_upload_url(&job, None), "logs_url")),
                ("results.services.receiver.Receiver", "GetStepSummarySignedBlobURL") => {
                    let step = format!("{}-summary", Self::s(&b, "step_backend_id"));
                    Ok(e.blob_answer(&e.log_upload_url(&job, Some(&step)), "summary_url"))
                }
                ("results.services.receiver.Receiver", "GetJobDiagLogsSignedBlobURL") => {
                    Ok(e.blob_answer(&e.log_upload_url(&job, Some("0000-diag")), "diag_logs_url"))
                }
                ("results.services.receiver.Receiver", "CreateStepLogsMetadata" | "CreateJobLogsMetadata" | "CreateStepSummaryMetadata") => {
                    Ok(json!({ "ok": true }))
                }
                ("github.actions.results.api.v1.WorkflowStepUpdateService", "WorkflowStepsUpdate") => {
                    let steps: Vec<StepUpdate> = b
                        .get("steps")
                        .and_then(Value::as_array)
                        .map(|a| {
                            a.iter()
                                .map(|s| StepUpdate {
                                    external_id: Self::s(s, "external_id"),
                                    number: s.get("number").and_then(Value::as_u64).unwrap_or(0) as u32,
                                    name: Self::s(s, "name"),
                                    status: Self::s(s, "status"),
                                    conclusion: Self::s(s, "conclusion"),
                                    started_at: Self::time(s.get("started_at")),
                                    completed_at: Self::time(s.get("completed_at")),
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    e.update_steps(&job, &steps).await?;
                    Ok(json!({ "ok": true }))
                }
                _ => Err(EngineError::NotFound),
            }
        }
        .await;
        match r {
            Ok(v) => Self::json(200, v),
            Err(e) => Self::twirp_error(&e),
        }
    }

    async fn blob(State(state): State<Arc<T>>, Path(path): Path<String>, Query(q): Q, headers: HeaderMap, body: Bytes) -> Response {
        let expires = q.get("se").and_then(|s| s.parse::<i64>().ok()).unwrap_or(0);
        let sig = q.get("sig").cloned().unwrap_or_default();
        let append = q.get("comp").is_some_and(|c| c == "appendblock");
        let create_append =
            headers.get("x-ms-blob-type").and_then(|v| v.to_str().ok()).is_some_and(|t| t.eq_ignore_ascii_case("AppendBlob"));
        // Creating an append blob starts it empty; a block blob is the whole file.
        let (data, append) = if create_append && !append { (Vec::new(), false) } else { (body.to_vec(), append) };
        match state.engine().write_log(&path, expires, &sig, data, append).await {
            Ok(()) => StatusCode::CREATED.into_response(),
            Err(EngineError::Unauthorized) => StatusCode::FORBIDDEN.into_response(),
            Err(e) => StatusCode::from_u16(e.status()).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR).into_response(),
        }
    }

    // --------------------------------------------------------------- OIDC

    async fn id_token(State(state): State<Arc<T>>, Query(q): Q, headers: HeaderMap) -> Response {
        let r = async {
            let job = Self::job(&state, &headers).await?;
            state.engine().id_token(state.host(), &job, q.get("audience").map(String::as_str)).await
        }
        .await;
        match r {
            Ok(t) => Self::json(200, json!({ "value": t })),
            Err(e) => Self::api_error(&e),
        }
    }

    async fn openid_configuration(State(state): State<Arc<T>>) -> Response {
        Self::json(200, state.engine().openid_configuration())
    }

    async fn jwks(State(state): State<Arc<T>>) -> Response {
        match state.engine().jwks().await {
            Ok(v) => Self::json(200, v),
            Err(e) => Self::api_error(&e),
        }
    }
}
