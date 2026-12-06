//! The smart HTTP endpoints.
//!
//! Bodies stream: a fetch's response is git's stdout as it is produced, a
//! push's packfile goes from the socket into `index-pack`. Only the fetch
//! negotiation request (bounded by
//! [`GitHttpSettings::max_negotiation_bytes`](crate::GitHttpSettings)) is
//! read whole. Every fetch and push holds a concurrency slot
//! ([`GitGuards::slot`](crate::GitGuards::slot)) and has a deadline.

use std::io::Read;
use std::marker::PhantomData;
use std::sync::Arc;

use axum::body::{Body, Bytes};
use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::Router;
use serde::Deserialize;
use tokio::io::AsyncWriteExt;
use tokio::time::Instant;

use gitvault_core::auth::Principal;
use gitvault_core::error::GitError;
use gitvault_git_transport::transport::valid_protocol_header;
use gitvault_git_transport::{ReceiveRequest, Report, Service, UploadMode};

use crate::access::{self, Failure, GitAction};
use crate::body::{BodyReader, GitOutput};
use crate::gate::RepoGate;
use crate::push::PushReceiver;
use crate::{GitHttpBackend, GitRepo};

/// The git smart HTTP routes. Mount them on the git host: the paths are
/// `/{owner}/{repo}` at the root, as legacy serves them.
///
/// # Parameters:
/// - `backend`: the git host's backend.
///
/// # Returns
/// A router with its state applied.
pub fn routes<B: GitHttpBackend>(backend: Arc<B>) -> Router {
    Router::new()
        .route("/{owner}/{repo}/info/refs", get(SmartHttp::<B>::info_refs))
        .route("/{owner}/{repo}/git-upload-pack", post(SmartHttp::<B>::upload_pack))
        .route("/{owner}/{repo}/git-receive-pack", post(SmartHttp::<B>::receive_pack))
        .with_state(backend)
}

#[derive(Deserialize)]
struct InfoRefsQuery {
    service: Option<String>,
}

/// Plain-text and git responses.
struct Reply;

impl Reply {
    fn text(status: StatusCode, body: &str) -> Response {
        (status, [(header::CONTENT_TYPE, "text/plain; charset=utf-8")], format!("{body}\n")).into_response()
    }

    fn internal() -> Response {
        Self::text(StatusCode::INTERNAL_SERVER_ERROR, "Internal server error.")
    }

    fn git(content_type: String, body: Body) -> Response {
        let mut res = Response::new(body);
        let h = res.headers_mut();
        if let Ok(v) = HeaderValue::from_str(&content_type) {
            h.insert(header::CONTENT_TYPE, v);
        }
        h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache, max-age=0, must-revalidate"));
        res
    }

    fn git_error(e: GitError) -> Response {
        match e {
            // A repository row without a repository on disk.
            GitError::RepoNotFound => Failure::NotFound { anonymous: false }.into_response(),
            _ => Self::internal(),
        }
    }

    fn busy() -> Response {
        let mut res = Failure::Busy.into_response();
        res.headers_mut().insert(header::RETRY_AFTER, HeaderValue::from_static("30"));
        res
    }

    fn timed_out() -> Response {
        Self::text(StatusCode::REQUEST_TIMEOUT, "The git operation timed out.")
    }
}

/// The handlers, generic over the backend.
struct SmartHttp<B>(PhantomData<B>);

impl<B: GitHttpBackend> SmartHttp<B> {
    /// The `Git-Protocol` header, when git may see it.
    fn git_protocol(headers: &HeaderMap) -> Option<String> {
        headers
            .get("git-protocol")
            .and_then(|v| v.to_str().ok())
            .filter(|v| valid_protocol_header(v))
            .map(str::to_owned)
    }

    /// Authenticates the request and admits it to `owner/repo`.
    async fn authorize(
        b: &B,
        headers: &HeaderMap,
        owner: &str,
        repo: &str,
        action: GitAction,
    ) -> Result<(GitRepo, Principal), Response> {
        let creds = access::parse_credentials(headers);
        let principal = access::authenticate(b.authn(), &creds).map_err(IntoResponse::into_response)?;
        let repo = RepoGate::new(b).admit(&principal, owner, repo, action).await.map_err(IntoResponse::into_response)?;
        Ok((repo, principal))
    }

    fn check_content_type(headers: &HeaderMap, service: Service) -> Result<(), Response> {
        let want = format!("application/x-{}-request", service.name());
        let got = headers.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("");
        if got.split(';').next().is_some_and(|t| t.trim().eq_ignore_ascii_case(&want)) {
            Ok(())
        } else {
            Err(Reply::text(StatusCode::UNSUPPORTED_MEDIA_TYPE, &format!("Expected Content-Type {want}.")))
        }
    }

    fn encoding(headers: &HeaderMap) -> String {
        headers
            .get(header::CONTENT_ENCODING)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("identity")
            .trim()
            .to_ascii_lowercase()
    }

    /// The negotiation request, gunzipped when git compressed it, at most
    /// `limit` bytes before and after decompression.
    async fn negotiation_body(headers: &HeaderMap, body: Body, limit: usize) -> Result<Vec<u8>, Response> {
        let too_large = || Reply::text(StatusCode::PAYLOAD_TOO_LARGE, "Request body too large.");
        let encoding = Self::encoding(headers);
        if !matches!(encoding.as_str(), "identity" | "" | "gzip" | "x-gzip") {
            return Err(Reply::text(StatusCode::UNSUPPORTED_MEDIA_TYPE, "Unsupported Content-Encoding."));
        }
        let raw: Bytes = axum::body::to_bytes(body, limit).await.map_err(|_| too_large())?;
        if matches!(encoding.as_str(), "identity" | "") {
            return Ok(raw.to_vec());
        }
        let task = tokio::task::spawn_blocking(move || {
            let mut out = Vec::new();
            flate2::read::GzDecoder::new(&raw[..]).take(limit as u64 + 1).read_to_end(&mut out).map(|_| out)
        });
        match task.await {
            Ok(Ok(out)) if out.len() <= limit => Ok(out),
            Ok(Ok(_)) => Err(too_large()),
            Ok(Err(_)) => Err(Reply::text(StatusCode::BAD_REQUEST, "Invalid gzip request body.")),
            Err(_) => Err(Reply::internal()),
        }
    }

    async fn info_refs(
        State(b): State<Arc<B>>,
        Path((owner, repo)): Path<(String, String)>,
        Query(q): Query<InfoRefsQuery>,
        headers: HeaderMap,
    ) -> Response {
        // Only the smart protocol is served.
        let Some(service) = q.service.as_deref().and_then(Service::parse) else {
            return Reply::text(StatusCode::FORBIDDEN, "Smart HTTP protocol required. Please upgrade your git client.");
        };
        let action = match service {
            Service::UploadPack => GitAction::Read,
            Service::ReceivePack => GitAction::Write,
        };
        let (repo, _) = match Self::authorize(&b, &headers, &owner, &repo, action).await {
            Ok(x) => x,
            Err(r) => return r,
        };
        let protocol = Self::git_protocol(&headers);
        let advertised = b.transport().advertise(repo.info.id, service, protocol.as_deref());
        match tokio::time::timeout(b.settings().timeout, advertised).await {
            Ok(Ok(body)) => Reply::git(format!("application/x-{}-advertisement", service.name()), Body::from(body)),
            Ok(Err(e)) => Reply::git_error(e),
            Err(_) => Reply::timed_out(),
        }
    }

    async fn upload_pack(
        State(b): State<Arc<B>>,
        Path((owner, repo)): Path<(String, String)>,
        headers: HeaderMap,
        body: Body,
    ) -> Response {
        if let Err(r) = Self::check_content_type(&headers, Service::UploadPack) {
            return r;
        }
        let (repo, _) = match Self::authorize(&b, &headers, &owner, &repo, GitAction::Read).await {
            Ok(x) => x,
            Err(r) => return r,
        };
        let Some(slot) = b.guards().slot() else { return Reply::busy() };
        let settings = b.settings();
        let deadline = Instant::now() + settings.timeout;
        let request = match tokio::time::timeout_at(
            deadline,
            Self::negotiation_body(&headers, body, settings.max_negotiation_bytes),
        )
        .await
        {
            Ok(Ok(r)) => r,
            Ok(Err(r)) => return r,
            Err(_) => return Reply::timed_out(),
        };
        let protocol = Self::git_protocol(&headers);
        let mut child = match b.transport().upload_pack(repo.info.id, protocol.as_deref(), UploadMode::StatelessRpc).await {
            Ok(c) => c,
            Err(e) => return Reply::git_error(e),
        };
        let Some(mut stdin) = child.stdin.take() else { return Reply::internal() };
        // git may answer before reading everything; a broken pipe is fine.
        tokio::spawn(async move {
            let _ = stdin.write_all(&request).await;
        });
        Reply::git("application/x-git-upload-pack-result".into(), GitOutput::new(child, deadline, Some(slot)).into_body())
    }

    async fn receive_pack(
        State(b): State<Arc<B>>,
        Path((owner, repo)): Path<(String, String)>,
        headers: HeaderMap,
        body: Body,
    ) -> Response {
        if let Err(r) = Self::check_content_type(&headers, Service::ReceivePack) {
            return r;
        }
        // git never compresses a push; the packfile is already compressed.
        if !matches!(Self::encoding(&headers).as_str(), "identity" | "") {
            return Reply::text(StatusCode::UNSUPPORTED_MEDIA_TYPE, "Unsupported Content-Encoding.");
        }
        let (repo, principal) = match Self::authorize(&b, &headers, &owner, &repo, GitAction::Write).await {
            Ok(x) => x,
            Err(r) => return r,
        };
        let Some(slot) = b.guards().slot() else { return Reply::busy() };
        let settings = b.settings();
        let deadline = Instant::now() + settings.timeout;
        let head = ReceiveRequest::read_head(BodyReader::new(body), settings.max_command_bytes);
        let (req, pack) = match tokio::time::timeout_at(deadline, head).await {
            Ok(Ok(x)) => x,
            Ok(Err(e)) => return Reply::text(StatusCode::BAD_REQUEST, &e.to_string()),
            Err(_) => return Reply::timed_out(),
        };
        let (report_status, sideband) = (req.report_status(), req.sideband());
        if req.commands.is_empty() {
            return Reply::git("application/x-git-receive-pack-result".into(), Body::empty());
        }
        // The push finishes even if the client goes away (fundamental 05).
        let lock = b.guards().push_lock(repo.info.id);
        let backend = b.clone();
        let task = tokio::spawn(async move {
            let _slot = slot;
            let _guard = lock.lock().await;
            PushReceiver::new(&*backend, &repo, &principal).receive(req, pack, deadline).await
        });
        let report: Report = match task.await {
            Ok(r) => r,
            Err(_) => return Reply::internal(),
        };
        Reply::git("application/x-git-receive-pack-result".into(), Body::from(report.encode(report_status, sideband)))
    }
}
