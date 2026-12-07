//! SARIF uploads (app/api/repository_code_scanning_upload.rb), upload
//! status (repository_code_scanning.rb:402-443) and default setup
//! (repository_code_scanning_default_setup.rb).
//!
//! An upload is checked and queued here; the engine's worker processes it.
//! Nothing in the document is fetched or opened: URIs and paths are text.

use std::sync::Arc;

use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use serde_json::{json, Map, Value};

use gitvault_api::platform::clock::Clock;
use gitvault_api::response::{json_response, ApiError};
use gitvault_api::shared::request::Authed;
use gitvault_code_scanning::model::UploadStatus;
use gitvault_code_scanning::payload::Rejection;
use gitvault_code_scanning::ports::{CodeScanningEnv, CodeScanningStore};
use gitvault_code_scanning::upload::{SarifId, SarifUploads, UploadError, UploadRequest};
use gitvault_core::outbox::UnixMillis;

use crate::access::Perm;
use crate::code_scanning::{CodeScanningRequest, Unavailable, FORBID_WRITE};
use crate::common::*;
use crate::SecurityBackend;

const FORBID_READ_SARIF: &str = "You are not authorized to read the requested SARIF data.";
const FORBID_READ_SETUP: &str = "You are not authorized to read code scanning default setup.";
const FORBID_UPDATE_SETUP: &str = "You are not authorized to update Code scanning default setup.";
/// The commit pattern of `code-scanning-analysis-commit-sha.yaml`, as the
/// OpenAPI validator prints it.
const COMMIT_PATTERN: &str = "/^([0-9a-fA-F]{40}(?:[0-9a-fA-F]{24})?)$/";
/// The ref pattern of `code-scanning-ref-full.yaml`.
const REF_PATTERN: &str = "/^refs\\/(heads|tags|pull)\\/.*$/";

/// The upload request body, checked against the legacy OpenAPI schema
/// (upload-sarif.yaml: three required strings, a boolean, no other keys).
pub(crate) struct UploadBody;

impl UploadBody {
    const KEYS: [&'static str; 7] = ["commit_sha", "ref", "sarif", "checkout_uri", "started_at", "tool_name", "validate"];

    /// Reads the body, stopping at `max` bytes.
    ///
    /// # Parameters:
    /// - `body`: the request body.
    /// - `max`: the largest body read.
    ///
    /// # Returns
    /// The bytes.
    ///
    /// # Errors
    /// The SARIF size rejection when the body is larger (the document is
    /// what makes it large).
    async fn read(body: Body, max: usize) -> std::result::Result<axum::body::Bytes, Rejection> {
        axum::body::to_bytes(body, max).await.map_err(|_| Rejection::gzip_too_large())
    }

    /// Validates the fields.
    ///
    /// # Parameters:
    /// - `data`: the JSON object.
    ///
    /// # Returns
    /// The request.
    ///
    /// # Errors
    /// 422 `Invalid request.` with the first schema violation.
    fn parse(data: &Map<String, Value>) -> Result<UploadRequest> {
        let extra: Vec<String> =
            data.keys().filter(|k| !Self::KEYS.contains(&k.as_str())).map(|k| format!("{k:?}")).collect();
        match extra.len() {
            0 => {}
            1 => return Err(invalid_request(&format!("Invalid input: {} is not a permitted key.", extra[0]))),
            _ => return Err(invalid_request(&format!("Invalid input: {} are not permitted keys.", extra.join(", ")))),
        }
        let missing: Vec<&str> = ["commit_sha", "ref", "sarif"].into_iter().filter(|k| !data.contains_key(*k)).collect();
        if !missing.is_empty() {
            let s = if missing.len() == 1 { "" } else { "s" };
            return Err(invalid_request(&format!("Invalid input: object is missing required key{s}: {}.", missing.join(", "))));
        }
        let string = |k: &str| -> Result<Option<String>> {
            match data.get(k) {
                None => Ok(None),
                Some(Value::String(s)) => Ok(Some(s.clone())),
                Some(v) => Err(invalid_request(&format!("Invalid property /{k}: `{}` is not of type `string`.", Self::inspect(v)))),
            }
        };
        let commit_sha = string("commit_sha")?.unwrap_or_default();
        let ref_name = string("ref")?.unwrap_or_default();
        let sarif = string("sarif")?.unwrap_or_default();
        let checkout_uri = string("checkout_uri")?;
        let started_at = string("started_at")?;
        let tool_name = string("tool_name")?;
        let validate = match data.get("validate") {
            None => false,
            Some(Value::Bool(v)) => *v,
            Some(v) => {
                return Err(invalid_request(&format!("Invalid property /validate: `{}` is not of type `boolean`.", Self::inspect(v))))
            }
        };
        let hex_len = commit_sha.len();
        if !((hex_len == 40 || hex_len == 64) && commit_sha.bytes().all(|b| b.is_ascii_hexdigit())) {
            return Err(invalid_request(&format!("Invalid property /commit_sha: {commit_sha} does not match `{COMMIT_PATTERN}`.")));
        }
        if !(ref_name.starts_with("refs/heads/") || ref_name.starts_with("refs/tags/") || ref_name.starts_with("refs/pull/")) {
            return Err(invalid_request(&format!("Invalid property /ref: {ref_name} does not match `{REF_PATTERN}`.")));
        }
        Ok(UploadRequest { commit_sha, ref_name, sarif, checkout_uri, started_at, tool_name, validate })
    }

    /// Ruby's `inspect` of a JSON value, near enough for error messages.
    fn inspect(v: &Value) -> String {
        match v {
            Value::Null => "nil".into(),
            other => other.to_string(),
        }
    }

    /// `ensure_commit_oid_format!` (code_scanning_helpers.rb:100-106): the
    /// repositories here use SHA-1.
    fn ensure_commit_format(commit: &str) -> Result<()> {
        if commit.len() != 40 {
            return Err(ApiError::validation(
                "Invalid request.\n\nInvalid property /commit_sha: commit identifier does not match repository hash algorithm.",
            ));
        }
        Ok(())
    }
}

/// `deliver_error_from_response!` (repository_code_scanning_upload.rb:75-83):
/// a refused document is `{"msg": ...}`, 413 when too large, else 400.
struct SarifRejection;

impl SarifRejection {
    fn render(r: Rejection) -> Response {
        let status = StatusCode::from_u16(r.status).unwrap_or(StatusCode::BAD_REQUEST);
        json_response(status, &json!({ "msg": r.message }))
    }
}

/// `code_scanning_receipt_hash`.
#[derive(Serialize)]
struct ReceiptBody {
    id: String,
    url: String,
}

/// `code_scanning_status_hash`.
#[derive(Serialize)]
struct StatusBody {
    processing_status: &'static str,
    errors: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    analyses_url: Option<String>,
}

/// code-scanning/upload-sarif.
pub async fn upload<B: SecurityBackend>(
    State(b): State<Arc<B>>,
    Path(id): Path<String>,
    auth: Authed,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let r = async {
        let (repo, c) = CodeScanningRequest::open(&*b, &id, &auth, &headers).await?;
        let env = b.code_scanning();
        // Base64 is 4/3 of the gzip; leave room for the other fields.
        let max_body = (env.limits().max_gzip_bytes as usize).saturating_mul(4) / 3 + 64 * 1024;
        let bytes = match UploadBody::read(body, max_body).await {
            Ok(bytes) => bytes,
            Err(rejection) => return Ok(SarifRejection::render(rejection)),
        };
        let data = parse_object(&bytes)?;
        let request = UploadBody::parse(&data)?;
        drop(data);
        drop(bytes);
        UploadBody::ensure_commit_format(&request.commit_sha)?;
        control_access_forbid(&*b, &c, &repo, Perm::WriteCodeScanning, FORBID_WRITE)?;
        if repo.archived {
            return Err(ApiError::new(403, "Repository was archived so is read-only."));
        }
        let now = UnixMillis(b.clock().now_unix().saturating_mul(1000));
        let sarif_id = SarifId::generate();
        let accepted = SarifUploads { env }.accept(repo.id, c.user_id(), sarif_id, request, now).await;
        let upload = match accepted {
            Ok(u) => u,
            Err(UploadError::Api { status, message }) => return Err(ApiError::new(status, message)),
            Err(UploadError::Sarif(r)) => return Ok(SarifRejection::render(r)),
            Err(UploadError::Storage(e)) => return Err(Unavailable::from_storage(e)),
        };
        let receipt = ReceiptBody {
            url: api_url(&*b, &format!("/repos/{}/code-scanning/sarifs/{}", repo.full_name(), upload.sarif_id)),
            id: upload.sarif_id,
        };
        Ok(json_response(StatusCode::ACCEPTED, &receipt))
    }
    .await;
    finish(&*b, r)
}

/// code-scanning/get-sarif.
pub async fn upload_status<B: SecurityBackend>(
    State(b): State<Arc<B>>,
    Path((id, sarif_id)): Path<(String, String)>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let r = async {
        let (repo, c) = CodeScanningRequest::open(&*b, &id, &auth, &headers).await?;
        let upload =
            b.code_scanning().store().upload(repo.id, &sarif_id).await.map_err(Unavailable::from_storage)?;
        control_access_forbid(&*b, &c, &repo, Perm::ReadCodeScanning, FORBID_READ_SARIF)?;
        let upload = upload.ok_or_else(|| ApiError::new(404, "Upload not found."))?;
        let body = StatusBody {
            processing_status: upload.status.as_str(),
            errors: (!upload.errors.is_empty()).then(|| upload.errors.clone()),
            analyses_url: (upload.status == UploadStatus::Complete).then(|| {
                api_url(&*b, &format!("/repos/{}/code-scanning/analyses?sarif_id={}", repo.full_name(), upload.sarif_id))
            }),
        };
        Ok(ok_json(&body))
    }
    .await;
    finish(&*b, r)
}

/// `code_scanning_default_setup_hash` of the configuration a repository
/// without default setup reports.
#[derive(Serialize)]
struct DefaultSetupBody {
    state: &'static str,
    languages: Vec<String>,
    query_suite: &'static str,
    threat_model: &'static str,
    updated_at: Option<String>,
    schedule: Option<String>,
    runner_type: &'static str,
    runner_label: Option<String>,
}

/// code-scanning/get-default-setup. Default setup runs CodeQL in Actions,
/// which this server does not do: every repository reports
/// `not-configured` and results arrive as SARIF uploads.
pub async fn default_setup<B: SecurityBackend>(
    State(b): State<Arc<B>>,
    Path(id): Path<String>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let r = async {
        let (repo, c) = CodeScanningRequest::open(&*b, &id, &auth, &headers).await?;
        control_access_forbid(&*b, &c, &repo, Perm::ViewRepoSecurityProducts, FORBID_READ_SETUP)?;
        Ok(ok_json(&DefaultSetupBody {
            state: "not-configured",
            languages: Vec::new(),
            query_suite: "default",
            threat_model: "remote",
            updated_at: None,
            schedule: None,
            runner_type: "standard",
            runner_label: None,
        }))
    }
    .await;
    finish(&*b, r)
}

/// code-scanning/update-default-setup: disabling succeeds (it is never
/// enabled); enabling is refused with 422, as legacy refuses a change the
/// service cannot make.
pub async fn update_default_setup<B: SecurityBackend>(
    State(b): State<Arc<B>>,
    Path(id): Path<String>,
    auth: Authed,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    let r = async {
        let (repo, c) = CodeScanningRequest::open(&*b, &id, &auth, &headers).await?;
        control_access_forbid(&*b, &c, &repo, Perm::ManageRepoSecurityProducts, FORBID_UPDATE_SETUP)?;
        if repo.archived {
            return Err(ApiError::new(403, "Repository was archived so is read-only."));
        }
        let data = parse_object(&body)?;
        if data.is_empty() {
            return Err(ApiError::new(422, "Invalid PATCH request with empty body."));
        }
        let state = opt_enum(&data, "state", &["configured", "not-configured"])?;
        if state.as_deref() == Some("not-configured") {
            return Ok(StatusCode::OK.into_response());
        }
        if state.as_deref() != Some("configured") {
            return Err(ApiError::new(422, "Repository is currently not configured for default setup."));
        }
        Err(ApiError::new(
            422,
            "Default setup is not available on this server. Upload code scanning results as SARIF instead.",
        ))
    }
    .await;
    finish(&*b, r)
}
