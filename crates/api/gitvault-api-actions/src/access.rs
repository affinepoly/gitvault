//! Request steps shared by every endpoint: the request parts, the caller,
//! `find_repo!` + `control_access`, error rendering and pagination.

use std::collections::HashMap;
use std::future::Future;

use axum::body::Bytes;
use axum::extract::{FromRequest, FromRequestParts, Path, Request};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Serialize;

use gitvault_actions::ActionsError;
use gitvault_api::platform::pagination::{LinkCollection, Paginator};
use gitvault_api::response::{json_response, ApiError};
use gitvault_api::shared::request::{parse_repo_id, principal, Authed};
use gitvault_api::ApiConfig;
use gitvault_core::auth::{Action, Authorizer, Decision, Principal};
use gitvault_core::ports::{RepoDirectory, RepoInfo};
use gitvault_core::StorageError;

use crate::ActionsBackend;

/// Everything a handler reads from the request.
pub struct Req {
    pub path: HashMap<String, String>,
    pub query: HashMap<String, String>,
    pub raw_query: Option<String>,
    pub auth: Authed,
    pub headers: HeaderMap,
    pub body: Bytes,
}

impl Req {
    pub fn p(&self, k: &str) -> &str {
        self.path.get(k).map(String::as_str).unwrap_or("")
    }
    pub fn q(&self, k: &str) -> Option<&str> {
        self.query.get(k).map(String::as_str)
    }
}

impl<S: Send + Sync> FromRequest<S> for Req {
    type Rejection = Response;

    async fn from_request(req: Request, state: &S) -> Result<Self, Response> {
        let (mut parts, body) = req.into_parts();
        let Path(path) = Path::<HashMap<String, String>>::from_request_parts(&mut parts, state)
            .await
            .map_err(IntoResponse::into_response)?;
        let raw_query = parts.uri.query().map(str::to_owned);
        let query = raw_query
            .as_deref()
            .map(|q| {
                q.split('&')
                    .filter(|s| !s.is_empty())
                    .map(|pair| {
                        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
                        (decode(k), decode(v))
                    })
                    .collect()
            })
            .unwrap_or_default();
        let auth = Authed::from_request_parts(&mut parts, state).await.unwrap_or_default();
        let headers = parts.headers.clone();
        let body = axum::body::to_bytes(body, 1 << 20).await.map_err(|_| StatusCode::PAYLOAD_TOO_LARGE.into_response())?;
        Ok(Self { path, query, raw_query, auth, headers, body })
    }
}

fn decode(s: &str) -> String {
    let s = s.replace('+', " ");
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Which `control_access` verb an endpoint uses, as a core `Action`, and the
/// `forbid_message` (default `"Must have admin rights to Repository."`,
/// app/platform/authorization.rb:1896-1898).
#[derive(Clone, Copy)]
pub struct Need {
    pub action: Action,
    pub forbid_message: &'static str,
}

pub const DEFAULT_FORBID: &str = "Must have admin rights to Repository.";

/// `:read_actions` / `:write_actions` (workflows.rb, workflow_runs.rb, jobs.rb,
/// artifacts.rb, actions_cache.rb; `actions_reader` / `actions_writer`,
/// roles.rb:3575-3632): users by contents, granular actors `actions`; reads
/// are open on a public repository.
pub const READ_ACTIONS: Need = Need { action: Action::ReadActions, forbid_message: DEFAULT_FORBID };
pub const WRITE_ACTIONS: Need = Need { action: Action::WriteActions, forbid_message: DEFAULT_FORBID };
/// actions/delete-artifact: `:write_actions` with its own `forbid_message`
/// (artifacts.rb:227-230).
pub const DELETE_ARTIFACT: Need =
    Need { action: Action::WriteActions, forbid_message: "You must have push access to this repository." };
/// `:read/write_actions_secrets_repo` (actions_secrets.rb; `repo_actions_secrets_reader`
/// / `_writer`, roles.rb:4016-4042; actions_ci_cd_errors.rb:16-17): never
/// public; users need write; classic tokens `repo`; granular `secrets`.
pub const READ_SECRETS: Need = Need {
    action: Action::ReadSecrets,
    forbid_message: "You must have repository read permissions or have the repository secrets fine-grained permission.",
};
pub const WRITE_SECRETS: Need = Need {
    action: Action::WriteSecrets,
    forbid_message: "You must have repository write permissions or have the repository secrets fine-grained permission.",
};
/// `:read/write_actions_variables_repo` (`repo_actions_variables_reader` /
/// `_writer`, roles.rb:4274-4300; actions_ci_cd_errors.rb:18-19): as the
/// secrets, with granular `actions_variables`.
pub const READ_VARIABLES: Need = Need {
    action: Action::ReadVariables,
    forbid_message: "You must have repository read permissions or have the repository variables fine-grained permission.",
};
pub const WRITE_VARIABLES: Need = Need {
    action: Action::WriteVariables,
    forbid_message: "You must have repository write permissions or have the repository variables fine-grained permission.",
};
/// `:read/write_environment_secrets` and `_variables`
/// (`environment_secrets_reader` / `_writer`, `environment_variables_reader`
/// / `_writer`, roles.rb:3958-3984, 4246-4272): never public; users need
/// write; classic tokens `repo`; granular `environments`. No
/// `forbid_message`, so the default.
pub const READ_ENVIRONMENT_CREDENTIALS: Need = Need { action: Action::ReadEnvironments, forbid_message: DEFAULT_FORBID };
pub const WRITE_ENVIRONMENT_CREDENTIALS: Need = Need { action: Action::WriteEnvironments, forbid_message: DEFAULT_FORBID };
/// `:read/write_actions_runners_repo` (`repo_actions_runner_reader` /
/// `_writer`, roles.rb:670-700; actions_ci_cd_errors.rb:14-15): never
/// public; users need admin; classic tokens `oauth_allows_access?`; granular
/// actors `administration: read` / `write`.
pub const READ_RUNNERS: Need = Need {
    action: Action::ReadAdministration,
    forbid_message: "You must have repository read permissions or have the repository runners fine-grained permission.",
};
pub const WRITE_RUNNERS: Need = Need {
    action: Action::EditRepo,
    forbid_message: "You must have repository write permissions or have the repository runners fine-grained permission.",
};
/// `:read/write_actions_settings_repo` (`repo_actions_settings_reader` /
/// `_writer`, roles.rb:3784-3814; actions_ci_cd_errors.rb:20-21): as the
/// runners.
pub const READ_SETTINGS: Need = Need {
    action: Action::ReadAdministration,
    forbid_message: "You must have repository read permissions or have the repository Actions policies fine-grained permission.",
};
pub const WRITE_SETTINGS: Need = Need {
    action: Action::EditRepo,
    forbid_message: "You must have repository write permissions or have the repository Actions policies fine-grained permission.",
};

fn allowed<B: ActionsBackend>(b: &B, p: &Principal, a: Action, repo: &RepoInfo) -> bool {
    b.authz().decide(p, a, repo.id) == Decision::Allow
}

/// The caller, then `find_repo!` and `control_access`. A repository the
/// caller cannot see (`ReadMetadata`) is a 404. A denied action is a 403
/// with the credential's message when the credential layer sets one (the
/// granular authorizer's message wins over `forbid_message`,
/// authorization.rb:1896-1899); else a 403 with the forbid message on a
/// public repository (`forbid: repo.public?`); otherwise a 404
/// (fundamental 07, decision 9).
pub async fn enter<B: ActionsBackend>(b: &B, r: &Req, need: Need) -> Result<(Principal, RepoInfo), ApiError> {
    let p = principal(&r.auth, b.authn(), &r.headers)?;
    let repo_id = parse_repo_id(r.p("id"))?;
    let repo = b.directory().get(repo_id).await.ok_or_else(ApiError::not_found)?;
    if !allowed(b, &p, Action::ReadMetadata, &repo) {
        return Err(ApiError::not_found());
    }
    if !allowed(b, &p, need.action, &repo) {
        if let Some(message) = b.authz().credential_denial(&p, repo.id) {
            return Err(ApiError::new(403, message));
        }
        if b.repo_public(repo.id) {
            return Err(ApiError::new(403, need.forbid_message));
        }
        return Err(ApiError::not_found());
    }
    Ok((p, repo))
}

/// Renders the handler's result.
pub async fn respond(cfg: &ApiConfig, f: impl Future<Output = Result<Response, ApiError>>) -> Response {
    match f.await {
        Ok(r) => r,
        Err(e) => e.render(cfg),
    }
}

/// `ActionsError` to the legacy status and message.
pub fn domain(e: ActionsError) -> ApiError {
    let status = match &e {
        ActionsError::Invalid(_) => 422,
        ActionsError::Forbidden(_) | ActionsError::Rerun { .. } => 403,
        ActionsError::StateConflict(_) => 409,
        ActionsError::NotFound => 404,
        ActionsError::Unavailable(_) => 503,
        ActionsError::Upstream { .. } | ActionsError::Storage(_) => 500,
    };
    ApiError::new(status, e.message())
}

pub fn storage(_: StorageError) -> ApiError {
    ApiError::status(500)
}

pub fn empty(status: u16) -> Response {
    StatusCode::from_u16(status).expect("status").into_response()
}

pub fn json<T: Serialize>(status: u16, body: &T) -> Response {
    json_response(StatusCode::from_u16(status).expect("status"), body)
}

/// `deliver_error! status, message:, errors: "..."`: a message plus an
/// `errors` string, in the legacy field order.
pub fn error_with_errors(cfg: &ApiConfig, status: u16, message: &str, errors: &str) -> Response {
    #[derive(Serialize)]
    struct Body<'a> {
        message: &'a str,
        errors: &'a str,
        documentation_url: String,
        status: String,
    }
    json(
        status,
        &Body {
            message,
            errors,
            documentation_url: format!("{}/rest", cfg.docs_base),
            status: status.to_string(),
        },
    )
}

/// `paginate_rel` over an in-memory list: the page and a `Link` header.
pub fn paginate<T: Clone>(
    items: &[T],
    r: &Req,
    url: String,
    default_per_page: u64,
    max_per_page: u64,
) -> (Vec<T>, Option<axum::http::HeaderValue>) {
    let mut pager = Paginator::with_limits(r.q("page"), r.q("per_page"), default_per_page, max_per_page);
    pager.collection_size = Some(items.len() as u64);
    let page = items.iter().skip(pager.offset() as usize).take(pager.per_page as usize).cloned().collect();
    let mut links = LinkCollection::new(url, r.raw_query.as_deref());
    pager.add_links(&mut links, false);
    (page, links.to_header())
}

pub fn with_link(mut res: Response, link: Option<axum::http::HeaderValue>) -> Response {
    if let Some(v) = link {
        res.headers_mut().insert(header::LINK, v);
    }
    res
}

/// `time(t)` in serializers: `Time#xmlschema`.
pub fn time(t: i64) -> String {
    gitvault_api::shared::time::xmlschema(t)
}

/// ActiveSupport `Time#as_json` (`xmlschema(3)`), used where a raw time is
/// delivered (`workflow.created_at`, registration token `expires_at`).
pub fn time_ms(t: i64) -> String {
    let s = time(t);
    format!("{}.000Z", &s[..s.len() - 1])
}

/// `owner/name`, for URLs.
pub fn nwo(repo: &RepoInfo) -> String {
    format!("{}/{}", repo.owner_login, repo.name)
}

pub fn web_base(cfg: &ApiConfig) -> String {
    gitvault_api::shared::web_base_from_api(&cfg.api_base)
}
