//! The smart HTTP endpoints.

use std::io::Read;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::Router;
use serde::Deserialize;

use gitvault_core::auth::Principal;
use gitvault_core::error::GitError;
use gitvault_git_transport::transport::valid_protocol_header;
use gitvault_git_transport::{ReceiveRequest, Report, Service};

use crate::access::{self, Failure, GitAction};
use crate::push::{self, RepoLocks};
use crate::{GitHttpBackend, GitRepo};

struct AppState<B> {
    backend: Arc<B>,
    locks: RepoLocks,
}

/// The git smart HTTP routes. Mount them on the git host: the paths are
/// `/{owner}/{repo}` at the root, as legacy serves them.
pub fn routes<B: GitHttpBackend>(backend: Arc<B>) -> Router {
    let limit = backend.settings().max_request_bytes;
    let state = Arc::new(AppState { backend, locks: RepoLocks::default() });
    Router::new()
        .route("/{owner}/{repo}/info/refs", get(info_refs::<B>))
        .route("/{owner}/{repo}/git-upload-pack", post(upload_pack::<B>))
        .route("/{owner}/{repo}/git-receive-pack", post(receive_pack::<B>))
        .layer(DefaultBodyLimit::max(limit))
        .with_state(state)
}

#[derive(Deserialize)]
struct InfoRefsQuery {
    service: Option<String>,
}

fn text(status: StatusCode, body: &str) -> Response {
    (status, [(header::CONTENT_TYPE, "text/plain; charset=utf-8")], format!("{body}\n")).into_response()
}

fn internal() -> Response {
    text(StatusCode::INTERNAL_SERVER_ERROR, "Internal server error.")
}

fn git_response(content_type: String, body: Vec<u8>) -> Response {
    (
        StatusCode::OK,
        [(header::CONTENT_TYPE, content_type), (header::CACHE_CONTROL, "no-cache, max-age=0, must-revalidate".into())],
        body,
    )
        .into_response()
}

/// The `Git-Protocol` header, when git may see it.
fn git_protocol(headers: &HeaderMap) -> Option<String> {
    headers
        .get("git-protocol")
        .and_then(|v| v.to_str().ok())
        .filter(|v| valid_protocol_header(v))
        .map(str::to_owned)
}

/// Authenticates and runs the gitauth check for `owner/repo`.
async fn authorize<B: GitHttpBackend>(
    b: &B,
    headers: &HeaderMap,
    owner: &str,
    repo: &str,
    action: GitAction,
) -> Result<(GitRepo, Principal), Response> {
    let creds = access::parse_credentials(headers);
    let principal = access::authenticate(b.authn(), &creds).map_err(IntoResponse::into_response)?;
    let name = repo.strip_suffix(".git").unwrap_or(repo);
    let found = b.resolve(owner, name).await;
    let web = &b.settings().web_base;
    match access::check(b.authz(), &principal, found.as_ref(), action, None, web) {
        Ok(()) => {}
        // Only this message names the member; look the login up for it.
        Err(Failure::AccessDeniedToUser { .. }) => {
            let login = match principal.actor_id() {
                Some(id) => b.login(id).await,
                None => None,
            };
            let err = access::check(b.authz(), &principal, found.as_ref(), action, login.as_deref(), web);
            return Err(err.err().map_or_else(internal, IntoResponse::into_response));
        }
        Err(f) => return Err(f.into_response()),
    }
    match found {
        Some(repo) => Ok((repo, principal)),
        None => Err(internal()),
    }
}

fn git_error(e: GitError) -> Response {
    match e {
        // A repository row without a repository on disk.
        GitError::RepoNotFound => Failure::NotFound { anonymous: false }.into_response(),
        _ => internal(),
    }
}

async fn info_refs<B: GitHttpBackend>(
    State(s): State<Arc<AppState<B>>>,
    Path((owner, repo)): Path<(String, String)>,
    Query(q): Query<InfoRefsQuery>,
    headers: HeaderMap,
) -> Response {
    // Only the smart protocol is served.
    let Some(service) = q.service.as_deref().and_then(Service::parse) else {
        return text(StatusCode::FORBIDDEN, "Smart HTTP protocol required. Please upgrade your git client.");
    };
    let action = match service {
        Service::UploadPack => GitAction::Read,
        Service::ReceivePack => GitAction::Write,
    };
    let b = &*s.backend;
    let (repo, _) = match authorize(b, &headers, &owner, &repo, action).await {
        Ok(x) => x,
        Err(r) => return r,
    };
    let protocol = git_protocol(&headers);
    match b.transport().advertise(repo.info.id, service, protocol.as_deref()).await {
        Ok(body) => git_response(format!("application/x-{}-advertisement", service.name()), body),
        Err(e) => git_error(e),
    }
}

fn check_content_type(headers: &HeaderMap, service: Service) -> Result<(), Response> {
    let want = format!("application/x-{}-request", service.name());
    let got = headers.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("");
    if got.split(';').next().is_some_and(|t| t.trim().eq_ignore_ascii_case(&want)) {
        Ok(())
    } else {
        Err(text(StatusCode::UNSUPPORTED_MEDIA_TYPE, &format!("Expected Content-Type {want}.")))
    }
}

/// The request body, gunzipped when git compressed it, at most `limit` bytes.
async fn decode_body(headers: &HeaderMap, body: Bytes, limit: usize) -> Result<Vec<u8>, Response> {
    let encoding = headers.get(header::CONTENT_ENCODING).and_then(|v| v.to_str().ok()).unwrap_or("identity");
    match encoding.trim().to_ascii_lowercase().as_str() {
        "identity" | "" => Ok(body.to_vec()),
        "gzip" | "x-gzip" => {
            let task = tokio::task::spawn_blocking(move || {
                let mut out = Vec::new();
                flate2::read::GzDecoder::new(&body[..]).take(limit as u64 + 1).read_to_end(&mut out).map(|_| out)
            });
            match task.await {
                Ok(Ok(out)) if out.len() <= limit => Ok(out),
                Ok(Ok(_)) => Err(text(StatusCode::PAYLOAD_TOO_LARGE, "Request body too large.")),
                Ok(Err(_)) => Err(text(StatusCode::BAD_REQUEST, "Invalid gzip request body.")),
                Err(_) => Err(internal()),
            }
        }
        _ => Err(text(StatusCode::UNSUPPORTED_MEDIA_TYPE, "Unsupported Content-Encoding.")),
    }
}

async fn upload_pack<B: GitHttpBackend>(
    State(s): State<Arc<AppState<B>>>,
    Path((owner, repo)): Path<(String, String)>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if let Err(r) = check_content_type(&headers, Service::UploadPack) {
        return r;
    }
    let b = &*s.backend;
    let (repo, _) = match authorize(b, &headers, &owner, &repo, GitAction::Read).await {
        Ok(x) => x,
        Err(r) => return r,
    };
    let request = match decode_body(&headers, body, b.settings().max_request_bytes).await {
        Ok(r) => r,
        Err(r) => return r,
    };
    let protocol = git_protocol(&headers);
    match b.transport().upload_pack(repo.info.id, request, protocol.as_deref()).await {
        Ok(out) => git_response("application/x-git-upload-pack-result".into(), out),
        Err(e) => git_error(e),
    }
}

async fn receive_pack<B: GitHttpBackend>(
    State(s): State<Arc<AppState<B>>>,
    Path((owner, repo)): Path<(String, String)>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if let Err(r) = check_content_type(&headers, Service::ReceivePack) {
        return r;
    }
    let (repo, principal) = match authorize(&*s.backend, &headers, &owner, &repo, GitAction::Write).await {
        Ok(x) => x,
        Err(r) => return r,
    };
    let body = match decode_body(&headers, body, s.backend.settings().max_request_bytes).await {
        Ok(r) => r,
        Err(r) => return r,
    };
    let req = match ReceiveRequest::parse(body) {
        Ok(r) => r,
        Err(e) => return text(StatusCode::BAD_REQUEST, &e.to_string()),
    };
    let (report_status, sideband) = (req.report_status(), req.sideband());
    if req.commands.is_empty() {
        return git_response("application/x-git-receive-pack-result".into(), Vec::new());
    }
    // The push finishes even if the client goes away (fundamental 05).
    let lock = s.locks.get(repo.info.id);
    let backend = s.backend.clone();
    let task = tokio::spawn(async move {
        let _guard = lock.lock().await;
        push::receive(&*backend, &repo, &principal, req).await
    });
    let report: Report = match task.await {
        Ok(r) => r,
        Err(_) => return internal(),
    };
    git_response("application/x-git-receive-pack-result".into(), report.encode(report_status, sideband))
}
