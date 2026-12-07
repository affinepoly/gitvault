//! Request steps shared by the handlers: authentication, access, the pull
//! request lookup, body parsing and the legacy error bodies.

use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use serde::Serialize;
use serde_json::{Map, Value};

use gitvault_api::response::{json_response, ApiError};
use gitvault_api::shared::request::{allowed, find_repo, principal, Authed};
use gitvault_api::ApiConfig;
use gitvault_core::auth::{Action, Principal};
use gitvault_core::error::{ServiceError, StorageError};
use gitvault_core::ports::{RefStore, RepoInfo};
use gitvault_core::refs::{Oid, RefName};
use gitvault_issues::ids::IssueNumber;
use gitvault_pulls::model::PullRequest;
use gitvault_pulls::ports::PullStore;

use crate::{PullQueries, PullsBackend};

pub(crate) type Result<T> = std::result::Result<T, ApiError>;

pub(crate) async fn respond(cfg: &ApiConfig, work: impl std::future::Future<Output = Result<Response>>) -> Response {
    match work.await {
        Ok(res) => res,
        Err(e) => e.render(cfg),
    }
}

pub(crate) fn internal<E: Into<ServiceError>>(e: E) -> ApiError {
    ApiError::from_service(&e.into())
}

pub(crate) fn storage(e: StorageError) -> ApiError {
    internal(e)
}

/// What a `control_access` call needs beyond reading the repository.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Need {
    /// Read access (`:list_pull_requests`, `:get_pull_request`, ...).
    Read,
    /// A signed-in reader (`:create_pull_request`,
    /// `:create_pull_request_comment`). A token or installation also needs
    /// a write grant: core has no pull-request action to narrow by, so this
    /// fails closed.
    SignedIn,
    /// Push access (`:merge_pull_request`, `:dismiss_pull_request_review`).
    Write,
    /// The pull request author or push access (`:update_pull_request`,
    /// `:request_pull_request_review`).
    AuthorOrWrite(u64),
}

/// `control_access`: an unreadable repository is a 404 (legacy
/// `find_repo!` / fundamental 07 decision 9); a denied write is 401 for an
/// anonymous caller, 403 with the credential's message for a token or app
/// whose grant lacks it, and 404 otherwise.
pub(crate) fn check<B: PullsBackend>(b: &B, p: &Principal, repo: &RepoInfo, need: Need) -> Result<()> {
    if !allowed(b, p, Action::ReadRefs, repo.id) {
        return Err(ApiError::not_found());
    }
    let needs_write = match need {
        Need::Read => return Ok(()),
        Need::SignedIn => p.grant().is_some(),
        Need::Write => true,
        Need::AuthorOrWrite(author) => p.user_id() != Some(author),
    };
    if *p == Principal::Anonymous {
        return Err(ApiError::status(401));
    }
    if needs_write && !allowed(b, p, Action::WriteRef, repo.id) {
        return Err(match p.grant() {
            Some(g) => ApiError::new(403, g.kind().forbidden_message()),
            None => ApiError::not_found(),
        });
    }
    Ok(())
}

pub(crate) fn authenticate<B: PullsBackend>(b: &B, auth: &Authed, headers: &HeaderMap) -> Result<Principal> {
    principal(auth, b.authn(), headers)
}

/// `int_id_param!(key: :pull_number)`: anything but digits is a 404.
pub(crate) fn parse_number(s: &str) -> Result<IssueNumber> {
    if s.is_empty() || !s.bytes().all(|c| c.is_ascii_digit()) {
        return Err(ApiError::not_found());
    }
    s.parse::<u64>().map(IssueNumber).map_err(|_| ApiError::not_found())
}

pub(crate) async fn tip<B: PullsBackend>(b: &B, repo: gitvault_core::ids::RepoId, short: &str) -> Result<Option<Oid>> {
    let Ok(name) = RefName::new(&format!("refs/heads/{short}")) else {
        return Ok(None);
    };
    b.refs().current(repo, &name).await.map_err(internal)
}


/// `find_repo_and_pull_request` (pulls.rb:1130): repository, then pull
/// request, each a 404 when missing. An open pull request is synchronized
/// with its branches on read: when the head or base tip moved, the stored
/// shas follow and mergeability is reset (legacy does this on push).
pub(crate) async fn find_pull<B: PullsBackend>(
    b: &B,
    p: &Principal,
    id: &str,
    number: &str,
    need: Need,
) -> Result<(RepoInfo, PullRequest)> {
    let repo = find_repo(b, id).await?;
    if !allowed(b, p, Action::ReadRefs, repo.id) {
        return Err(ApiError::not_found());
    }
    let number = parse_number(number)?;
    let mut pull = b.pulls().get(repo.id, number).await.map_err(storage)?.ok_or_else(ApiError::not_found)?;
    let need = match need {
        Need::AuthorOrWrite(_) => Need::AuthorOrWrite(pull.author.0),
        n => n,
    };
    check(b, p, &repo, need)?;
    if pull.is_open() {
        let head_repo = pull.head.repo.unwrap_or(pull.repo);
        let base_repo = pull.base.repo.unwrap_or(pull.repo);
        let head = tip(b, head_repo, pull.head.ref_short()).await?;
        let base = tip(b, base_repo, pull.base.ref_short()).await?;
        let mut changed = false;
        if let Some(h) = head.filter(|h| *h != pull.head.sha) {
            pull.head.sha = h;
            changed = true;
        }
        if let Some(h) = base.filter(|h| *h != pull.base.sha) {
            pull.base.sha = h;
            changed = true;
        }
        if changed {
            // Written over a fresh read, so a close or merge that landed
            // since `pull` was read is not undone by this snapshot.
            let mut cur = b.pulls().get(repo.id, number).await.map_err(storage)?.ok_or_else(ApiError::not_found)?;
            if cur.is_open() {
                cur.head.sha = pull.head.sha.clone();
                cur.base.sha = pull.base.sha.clone();
                cur.mergeable = None;
                cur.merge_commit_sha = None;
                b.pulls().update(&cur).await.map_err(storage)?;
            }
            pull = cur;
        }
    }
    Ok((repo, pull))
}

/// `ensure_repo_writable!` (archived, then locked).
pub(crate) fn ensure_repo_writable(repo: &RepoInfo) -> Result<()> {
    if repo.archived {
        return Err(ApiError::new(403, "Repository was archived so is read-only."));
    }
    if repo.locked {
        return Err(ApiError::new(403, "Repository has been locked."));
    }
    Ok(())
}

// ------------------------------------------------------------- bodies

pub(crate) fn invalid_request(detail: &str) -> ApiError {
    ApiError::validation(format!("Invalid request.\n\n{detail}"))
}

/// A JSON object body; an empty body is `{}`.
pub(crate) fn parse_object(body: &[u8]) -> Result<Map<String, Value>> {
    if body.iter().all(u8::is_ascii_whitespace) {
        return Ok(Map::new());
    }
    let value: Value = serde_json::from_slice(body).map_err(|_| ApiError::new(400, "Problems parsing JSON"))?;
    match value {
        Value::Object(m) => Ok(m),
        _ => Err(invalid_request("Request body must be a JSON object.")),
    }
}

/// Optional string; `null` is absent.
pub(crate) fn opt_string(data: &Map<String, Value>, key: &str) -> Result<Option<String>> {
    match data.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(_) => Err(invalid_request(&format!("\"{key}\" must be a string."))),
    }
}

/// Optional list of strings.
pub(crate) fn opt_strings(data: &Map<String, Value>, key: &str) -> Result<Option<Vec<String>>> {
    match data.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Array(a)) => a
            .iter()
            .map(|v| v.as_str().map(str::to_owned))
            .collect::<Option<Vec<_>>>()
            .map(Some)
            .ok_or_else(|| invalid_request(&format!("\"{key}\" must be an array of strings."))),
        Some(_) => Err(invalid_request(&format!("\"{key}\" must be an array of strings."))),
    }
}

/// Ruby truthiness of a JSON value (`!!data["draft"]`).
pub(crate) fn truthy(v: Option<&Value>) -> bool {
    !matches!(v, None | Some(Value::Null) | Some(Value::Bool(false)))
}

// ------------------------------------------------------------- errors

/// One `errors` entry: `api_error(resource, field, code, message:)`
/// (`app/api/app/error_dependency.rb:37`, keys in that order) or a model
/// error from `Api::Serializer.validation_errors` (resource, code, field,
/// message).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub(crate) enum ErrorEntry {
    Api {
        #[serde(skip_serializing_if = "Option::is_none")]
        message: Option<String>,
        resource: &'static str,
        field: &'static str,
        code: &'static str,
    },
    Model {
        resource: &'static str,
        code: &'static str,
        #[serde(skip_serializing_if = "Option::is_none")]
        field: Option<&'static str>,
        #[serde(skip_serializing_if = "Option::is_none")]
        message: Option<String>,
    },
    Text(String),
}

impl ErrorEntry {
    pub fn api(field: &'static str, code: &'static str) -> Self {
        Self::Api { message: None, resource: "PullRequest", field, code }
    }

    /// `validation_errors` for one ActiveModel error.
    pub fn model(resource: &'static str, e: &gitvault_pulls::FieldError) -> Self {
        let code = match e.message.as_str() {
            "has already been taken" => Some("already_exists"),
            "is invalid" => Some("invalid"),
            "can't be blank" => Some("missing_field"),
            _ => None,
        };
        match code {
            Some(code) => Self::Model { resource, code, field: Some(e.attribute), message: None },
            None if e.attribute == "base" => {
                Self::Model { resource, code: "custom", field: None, message: Some(e.message.clone()) }
            }
            None => Self::Model {
                resource,
                code: "custom",
                field: Some(e.attribute),
                message: Some(format!("{} {}", e.attribute, e.message)),
            },
        }
    }
}

#[derive(Serialize)]
struct ErrorsBody<'a> {
    message: &'a str,
    errors: &'a [ErrorEntry],
    documentation_url: String,
    status: &'a str,
}

/// `deliver_error 422, message:, errors:`: message, errors,
/// documentation_url, status.
pub(crate) fn errors_response(cfg: &ApiConfig, message: &str, errors: &[ErrorEntry]) -> Response {
    json_response(
        StatusCode::UNPROCESSABLE_ENTITY,
        &ErrorsBody { message, errors, documentation_url: format!("{}/rest", cfg.docs_base), status: "422" },
    )
}
