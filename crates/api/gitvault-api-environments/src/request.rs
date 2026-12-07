//! Request steps every endpoint shares: the request parts, `find_repo!`
//! with `control_access`, the environment lookup, pagination and error
//! rendering.

use std::collections::HashMap;

use axum::body::Bytes;
use axum::extract::{FromRequest, FromRequestParts, Path, Query, Request};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Serialize;

use gitvault_api::platform::pagination::{LinkCollection, Paginator};
use gitvault_api::response::{json_response, ApiError};
use gitvault_api::shared::request::{parse_repo_id, principal, Authed};
use gitvault_api::ApiConfig;
use gitvault_core::auth::{Action, Authorizer, Decision, Principal};
use gitvault_core::ports::{RepoDirectory, RepoInfo};
use gitvault_core::StorageError;
use gitvault_environments::{Environment, EnvironmentStore};

use crate::EnvironmentsBackend;

/// The largest request body read.
const MAX_BODY: usize = 1 << 20;

/// `control_access`'s default `forbid_message`
/// (`app/platform/authorization.rb:1896-1898`).
const FORBID_MESSAGE: &str = "Must have admin rights to Repository.";

/// Everything a handler reads from the request.
pub struct Req {
    path: HashMap<String, String>,
    query: HashMap<String, String>,
    raw_query: Option<String>,
    auth: Authed,
    headers: HeaderMap,
    pub body: Bytes,
}

impl<S: Send + Sync> FromRequest<S> for Req {
    type Rejection = Response;

    async fn from_request(req: Request, state: &S) -> Result<Self, Response> {
        let (mut parts, body) = req.into_parts();
        let Path(path) = Path::<HashMap<String, String>>::from_request_parts(&mut parts, state)
            .await
            .map_err(IntoResponse::into_response)?;
        let raw_query = parts.uri.query().map(str::to_owned);
        let Query(query) = Query::<HashMap<String, String>>::from_request_parts(&mut parts, state).await.unwrap_or_default();
        let auth = Authed::from_request_parts(&mut parts, state).await.unwrap_or_default();
        let headers = parts.headers.clone();
        let body = axum::body::to_bytes(body, MAX_BODY).await.map_err(|_| StatusCode::PAYLOAD_TOO_LARGE.into_response())?;
        Ok(Self { path, query, raw_query, auth, headers, body })
    }
}

impl Req {
    /// A path parameter.
    ///
    /// # Parameters:
    /// - `k`: its name.
    ///
    /// # Returns
    /// The decoded value, or `""`.
    pub fn p(&self, k: &str) -> &str {
        self.path.get(k).map(String::as_str).unwrap_or("")
    }

    /// The caller, then `find_repo!` and `control_access action, forbid:
    /// repo.public?`. A repository the caller cannot see is 404; a denied
    /// action is 403 with the credential's message when it has one, 403
    /// with the forbid message on a public repository, else 404.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `action`: the action `control_access` checks.
    ///
    /// # Returns
    /// The caller and the repository.
    ///
    /// # Errors
    /// Bad credentials (401), unknown or hidden repository (404), denial.
    pub async fn enter<B: EnvironmentsBackend>(&self, b: &B, action: Action) -> Result<(Principal, RepoInfo), ApiError> {
        let p = principal(&self.auth, b.authn(), &self.headers)?;
        let repo = b.directory().get(parse_repo_id(self.p("id"))?).await.ok_or_else(ApiError::not_found)?;
        if b.authz().decide(&p, Action::ReadMetadata, repo.id) != Decision::Allow {
            return Err(ApiError::not_found());
        }
        if b.authz().decide(&p, action, repo.id) != Decision::Allow {
            if let Some(message) = b.authz().credential_denial(&p, repo.id) {
                return Err(ApiError::new(403, message));
            }
            if b.repo_public(repo.id) {
                return Err(ApiError::new(403, FORBID_MESSAGE));
            }
            return Err(ApiError::not_found());
        }
        Ok((p, repo))
    }

    /// `repo.environments.find_by(name: params[:environment])`.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `repo`: the repository.
    ///
    /// # Returns
    /// The environment.
    ///
    /// # Errors
    /// 404 when there is none; 500 when the store fails.
    pub async fn environment<B: EnvironmentsBackend>(&self, b: &B, repo: &RepoInfo) -> Result<Environment, ApiError> {
        b.store().find(repo.id.get(), self.p("environment").to_owned()).await.map_err(Fail::storage)?.ok_or_else(ApiError::not_found)
    }

    /// `paginate_rel` over a list (30 per page, at most 100) with its
    /// `Link` header.
    ///
    /// # Parameters:
    /// - `items`: the whole list.
    /// - `url`: the page URL without its query.
    ///
    /// # Returns
    /// The page and the header.
    pub fn paginate<T: Clone>(&self, items: &[T], url: String) -> (Vec<T>, Option<HeaderValue>) {
        let get = |k: &str| self.query.get(k).map(String::as_str);
        let mut pager = Paginator::with_limits(get("page"), get("per_page"), 30, 100);
        pager.collection_size = Some(items.len() as u64);
        let page = items.iter().skip(pager.offset() as usize).take(pager.per_page as usize).cloned().collect();
        let mut links = LinkCollection::new(url, self.raw_query.as_deref());
        pager.add_links(&mut links, false);
        (page, links.to_header())
    }
}

/// A handler failure: a plain error, or `deliver_error!` with an
/// `errors` list (`{message, errors: [{resource, field, code}],
/// documentation_url, status}`).
pub enum Fail {
    Api(ApiError),
    Errors { status: u16, message: String, errors: Vec<(&'static str, &'static str, &'static str)> },
}

impl From<ApiError> for Fail {
    fn from(e: ApiError) -> Self {
        Fail::Api(e)
    }
}

impl Fail {
    /// A store failure: 500, details logged by the store.
    ///
    /// # Parameters:
    /// - `_e`: the failure.
    ///
    /// # Returns
    /// The error.
    pub fn storage(_e: StorageError) -> ApiError {
        ApiError::status(500)
    }

    /// Renders the failure.
    ///
    /// # Parameters:
    /// - `cfg`: for the documentation URL.
    ///
    /// # Returns
    /// The response.
    pub fn render(&self, cfg: &ApiConfig) -> Response {
        match self {
            Fail::Api(e) => e.render(cfg),
            Fail::Errors { status, message, errors } => {
                #[derive(Serialize)]
                struct Item {
                    resource: &'static str,
                    field: &'static str,
                    code: &'static str,
                }
                #[derive(Serialize)]
                struct Body<'a> {
                    message: &'a str,
                    errors: Vec<Item>,
                    documentation_url: String,
                    status: String,
                }
                let errors = errors.iter().map(|&(resource, field, code)| Item { resource, field, code }).collect();
                Reply::json(
                    *status,
                    &Body { message, errors, documentation_url: format!("{}/rest", cfg.docs_base), status: status.to_string() },
                )
            }
        }
    }
}

/// Response helpers.
pub struct Reply;

impl Reply {
    /// A JSON response.
    ///
    /// # Parameters:
    /// - `status`: the status code.
    /// - `body`: the body.
    ///
    /// # Returns
    /// The response.
    pub fn json<T: Serialize>(status: u16, body: &T) -> Response {
        json_response(StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR), body)
    }

    /// An empty response.
    ///
    /// # Parameters:
    /// - `status`: the status code.
    ///
    /// # Returns
    /// The response.
    pub fn empty(status: u16) -> Response {
        StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR).into_response()
    }

    /// Adds a `Link` header.
    ///
    /// # Parameters:
    /// - `res`: the response.
    /// - `link`: the header, if any.
    ///
    /// # Returns
    /// The response.
    pub fn with_link(mut res: Response, link: Option<HeaderValue>) -> Response {
        if let Some(v) = link {
            res.headers_mut().insert(header::LINK, v);
        }
        res
    }

    /// Renders a handler's result.
    ///
    /// # Parameters:
    /// - `cfg`: for error bodies.
    /// - `r`: the result.
    ///
    /// # Returns
    /// The response.
    pub fn of(cfg: &ApiConfig, r: Result<Response, Fail>) -> Response {
        match r {
            Ok(res) => res,
            Err(f) => f.render(cfg),
        }
    }
}
