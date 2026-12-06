//! Request steps and error bodies shared by the handlers.

use std::collections::HashMap;
use std::future::Future;

use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use serde_json::{Map, Value};

use gitvault_api::encode::legacy_encode;
use gitvault_api::platform::pagination::{LinkCollection, Paginator};
use gitvault_api::response::{json_response, ApiError};
use gitvault_api::shared::request::{allowed, find_repo, principal, Authed};
use gitvault_api::ApiConfig;
use gitvault_checks::{ChecksError, Invalid};
use gitvault_core::auth::{Action, Principal};
use gitvault_core::ports::RepoInfo;
use gitvault_core::Oid;
use gitvault_git::compare::CompareReader;

use crate::ChecksBackend;

/// An error response: a plain `ApiError`, or one with an `errors` array
/// (`deliver_error status, errors:`; `app/api/app/error_dependency.rb:62-85`).
#[derive(Debug)]
pub enum Fail {
    Api(ApiError),
    /// `errors` is JSON text, so object keys keep their legacy order.
    Errors { status: u16, message: String, errors: String },
}

impl From<ApiError> for Fail {
    fn from(e: ApiError) -> Self {
        Fail::Api(e)
    }
}

pub type Result<T> = std::result::Result<T, Fail>;

impl Fail {
    pub fn status(code: u16, message: impl Into<String>) -> Self {
        Fail::Api(ApiError::new(code, message))
    }

    pub fn not_found() -> Self {
        Fail::Api(ApiError::not_found())
    }

    fn render(&self, cfg: &ApiConfig) -> Response {
        match self {
            Fail::Api(e) => e.render(cfg),
            Fail::Errors { status, message, errors } => {
                let text = format!(
                    "{{\"message\":{},\"errors\":{errors},\"documentation_url\":{},\"status\":\"{status}\"}}",
                    Value::from(message.as_str()),
                    Value::from(format!("{}/rest", cfg.docs_base)),
                );
                let mut res = (StatusCode::from_u16(*status).expect("valid status"), text).into_response();
                res.headers_mut()
                    .insert(header::CONTENT_TYPE, HeaderValue::from_static("application/json; charset=utf-8"));
                res
            }
        }
    }
}

pub async fn respond(cfg: &ApiConfig, work: impl Future<Output = Result<Response>>) -> Response {
    match work.await {
        Ok(r) => r,
        Err(e) => e.render(cfg),
    }
}

/// `Api::Serializer.validation_errors` (`app/api/serializer.rb:250-286`).
pub fn validation_errors(resource: &str, errs: &[Invalid]) -> String {
    let list: Vec<FieldError> = errs
        .iter()
        .map(|e| {
            let code = match e.message.as_str() {
                "has already been taken" => Some("already_exists"),
                "is invalid" => Some("invalid"),
                "can't be blank" => Some("missing_field"),
                _ => None,
            };
            let resource = resource.to_owned();
            match code {
                Some(code) => FieldError { resource, code, field: Some(e.field), message: None },
                None if e.field == "base" => {
                    FieldError { resource, code: "custom", field: None, message: Some(e.message.clone()) }
                }
                None => FieldError {
                    resource,
                    code: "custom",
                    field: Some(e.field),
                    message: Some(format!("{} {}", e.field, e.message)),
                },
            }
        })
        .collect();
    serde_json::to_string(&list).expect("serializes")
}

#[derive(Serialize)]
struct FieldError {
    resource: String,
    code: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    field: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    message: Option<String>,
}

pub fn invalid(resource: &str, errs: &[Invalid]) -> Fail {
    Fail::Errors { status: 422, message: "Validation Failed".into(), errors: validation_errors(resource, errs) }
}

/// The domain error, for the cases a handler does not translate itself.
pub fn domain(resource: &str, e: ChecksError) -> Fail {
    match e {
        ChecksError::Invalid(errs) => invalid(resource, &errs),
        ChecksError::NotFound => Fail::not_found(),
        ChecksError::Storage(_) => Fail::Api(ApiError::status(500)),
        other => Fail::Api(ApiError::status(match other.kind() {
            gitvault_core::ErrorKind::Client => 422,
            gitvault_core::ErrorKind::Conflict => 409,
            gitvault_core::ErrorKind::NotFound => 404,
            gitvault_core::ErrorKind::Retryable => 503,
            gitvault_core::ErrorKind::Internal => 500,
        })),
    }
}

pub fn internal<E>(_: E) -> Fail {
    Fail::Api(ApiError::status(500))
}

// ------------------------------------------------------------- bodies

/// Parses a JSON object body. An empty body is `{}`, as Rack reads it.
pub fn parse_object(body: &[u8]) -> Result<Map<String, Value>> {
    if body.iter().all(u8::is_ascii_whitespace) {
        return Ok(Map::new());
    }
    let value: Value = serde_json::from_slice(body).map_err(|_| Fail::status(400, "Problems parsing JSON"))?;
    match value {
        Value::Object(m) => Ok(m),
        _ => Err(invalid_request("Request body must be a JSON object.")),
    }
}

/// `receive_with_schema` failures: 422 "Invalid request.\n\n<detail>".
pub fn invalid_request(detail: &str) -> Fail {
    Fail::status(422, format!("Invalid request.\n\n{detail}"))
}

/// Optional string field; `null` counts as absent.
pub fn opt_string(data: &Map<String, Value>, key: &str) -> Result<Option<String>> {
    match data.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(_) => Err(invalid_request(&format!("For '{key}', {} is not a string.", data[key]))),
    }
}

pub fn opt_bool(data: &Map<String, Value>, key: &str) -> Result<Option<bool>> {
    match data.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(*b)),
        Some(v) => Err(invalid_request(&format!("For '{key}', {v} is not a boolean."))),
    }
}

pub fn required_string(data: &Map<String, Value>, key: &str) -> Result<String> {
    opt_string(data, key)?.ok_or_else(|| invalid_request(&format!("\"{key}\" wasn't supplied.")))
}

// ------------------------------------------------------------- access

/// Who made the request.
pub fn caller<B: ChecksBackend>(b: &B, auth: &Authed, headers: &HeaderMap) -> Result<Principal> {
    Ok(principal(auth, b.authn(), headers)?)
}

/// The user the request acts as (`current_user`); the bot for installations.
pub fn actor_id(p: &Principal) -> Option<u64> {
    match p {
        Principal::Anonymous => None,
        Principal::Actor { id, .. } => Some(*id),
        Principal::Installation { bot_id, .. } => Some(*bot_id),
    }
}

/// `current_integration.id`.
pub fn app_id<B: ChecksBackend>(b: &B, p: &Principal) -> Option<u64> {
    match p {
        Principal::Installation { installation_id, .. } => b.installation_app_id(*installation_id),
        _ => None,
    }
}

/// `find_repo!` then `control_access verb, forbid:`. A denied caller gets 404,
/// or 403 with `forbid` (`app/platform/authorization.rb:1896-1900`,
/// 420-432).
pub async fn repo_access<B: ChecksBackend>(
    b: &B,
    p: &Principal,
    id: &str,
    action: Action,
    forbid: Option<&str>,
) -> Result<RepoInfo> {
    let repo = find_repo(b, id).await?;
    check_access(b, p, &repo, action, forbid)?;
    Ok(repo)
}

pub fn check_access<B: ChecksBackend>(
    b: &B,
    p: &Principal,
    repo: &RepoInfo,
    action: Action,
    forbid: Option<&str>,
) -> Result<()> {
    // Legacy checks only the verb's roles; each action carries the user
    // layer's read or write level, and the credential's own permission
    // (`ReadStatuses`, `WriteChecks`, ...), so no `ReadRefs` (contents)
    // precondition.
    if allowed(b, p, action, repo.id) {
        return Ok(());
    }
    Err(match forbid {
        Some(m) => Fail::status(403, m),
        None => Fail::not_found(),
    })
}

/// `forbid: repo.public?` with the default message.
pub fn public_forbid<B: ChecksBackend>(b: &B, repo: &RepoInfo) -> Option<&'static str> {
    b.is_public(repo.id).then_some(FORBID_DEFAULT)
}

/// `access_grant`'s default forbidden message (authorization.rb:1897).
pub const FORBID_DEFAULT: &str = "Must have admin rights to Repository.";

/// `can_access_repo?` (check_runs.rb:483-486, check_suites.rb:244-247).
pub fn can_access_repo<B: ChecksBackend>(b: &B, p: &Principal, repo: &RepoInfo) -> bool {
    b.is_public(repo.id) || allowed(b, p, Action::ReadRefs, repo.id)
}

// ------------------------------------------------------------- commits

/// `repo.ref_to_sha(ref)`; `None` when it does not resolve.
pub async fn ref_to_sha<B: ChecksBackend>(b: &B, repo: &RepoInfo, rev: &str) -> Result<Option<Oid>> {
    if rev.is_empty() || !gitvault_git::compare::valid_rev(rev) {
        return Ok(None);
    }
    b.commits().resolve_commit(repo.id, rev).await.map_err(internal)
}

/// `find_commit!` (`app/api/app/finders_dependency.rb:111-128`).
pub async fn find_commit<B: ChecksBackend>(b: &B, repo: &RepoInfo, rev: Option<&str>) -> Result<Oid> {
    let missing = || Fail::status(422, format!("No commit found for SHA: {}", rev.unwrap_or("")));
    match rev {
        Some(r) => ref_to_sha(b, repo, r).await?.ok_or_else(missing),
        None => Err(missing()),
    }
}

// ------------------------------------------------------------- urls

pub fn repo_path(repo: &RepoInfo) -> String {
    legacy_encode(&format!("{}/{}", repo.owner_login, repo.name))
}

pub fn repo_api<B: ChecksBackend>(b: &B, repo: &RepoInfo) -> String {
    format!("{}/repos/{}", b.config().api_base, repo_path(repo))
}

pub fn time(secs: u64) -> String {
    gitvault_api::shared::time::xmlschema(secs as i64)
}

pub fn parse_id(raw: &str) -> Result<u64> {
    if raw.bytes().all(|c| c.is_ascii_digit()) {
        raw.parse().map_err(|_| Fail::not_found())
    } else {
        Err(Fail::not_found())
    }
}

// ------------------------------------------------------------- pagination

/// `paginate_rel`: one page of `rows` and the `Link` header for `path`
/// (under the API base).
pub fn page<T: Clone>(
    cfg: &ApiConfig,
    rows: &[T],
    query: &HashMap<String, String>,
    raw: Option<&str>,
    path: &str,
) -> (Vec<T>, Option<axum::http::HeaderValue>) {
    let mut pager = Paginator::new(query.get("page").map(String::as_str), query.get("per_page").map(String::as_str));
    pager.collection_size = Some(rows.len() as u64);
    let items = rows.iter().skip(pager.offset() as usize).take(pager.per_page as usize).cloned().collect();
    let mut links = LinkCollection::new(format!("{}{path}", cfg.api_base), raw);
    pager.add_links(&mut links, false);
    (items, links.to_header())
}

pub fn with_link(mut res: Response, link: Option<axum::http::HeaderValue>) -> Response {
    if let Some(v) = link {
        res.headers_mut().insert(header::LINK, v);
    }
    res
}

pub fn ok<T: Serialize>(status: u16, body: &T) -> Response {
    json_response(StatusCode::from_u16(status).expect("valid status"), body)
}

pub fn empty(status: u16) -> Response {
    let mut r = Response::new(axum::body::Body::empty());
    *r.status_mut() = StatusCode::from_u16(status).expect("valid status");
    r
}
