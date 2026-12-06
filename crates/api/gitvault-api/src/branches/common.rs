//! Steps shared by the branch, compare and release handlers. They mirror the
//! private helpers of `refs.rs` (authentication, 404 masking, writability,
//! the write service) so these modules do not depend on that file.

use axum::http::{header, HeaderMap, StatusCode};
use axum::response::Response;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use serde::Serialize;
use serde_json::Value;

use gitvault_core::auth::{Action, Authenticator, Authorizer, Decision, Principal};
use gitvault_core::ids::RepoId;
use gitvault_core::ports::{RepoDirectory, RepoInfo};
use gitvault_core::service::UpdateRefService;

use crate::encode::legacy_encode;
use crate::platform::clock::iso_date;
use crate::response::{json_response, ApiError};
use crate::{ApiConfig, Backend};

pub(crate) type Result<T> = std::result::Result<T, ApiError>;

pub(crate) const ZERO_OID: &str = "0000000000000000000000000000000000000000";

pub(crate) async fn respond(
    cfg: &ApiConfig,
    work: impl std::future::Future<Output = Result<Response>>,
) -> Response {
    match work.await {
        Ok(res) => res,
        Err(e) => e.render(cfg),
    }
}

pub(crate) fn with_doc(mut e: ApiError, path: &'static str) -> ApiError {
    e.documentation_path = Some(path);
    e
}

/// `Authorization: token <t>` or `Authorization: Bearer <t>`.
pub(crate) fn authenticate<B: Backend>(b: &B, headers: &HeaderMap) -> Result<Principal> {
    let bad = || ApiError::new(401, "Bad credentials");
    let credential = match headers.get(header::AUTHORIZATION) {
        None => None,
        Some(v) => {
            let v = v.to_str().map_err(|_| bad())?;
            let (scheme, token) = v.split_once(' ').ok_or_else(bad)?;
            if !scheme.eq_ignore_ascii_case("token") && !scheme.eq_ignore_ascii_case("bearer") {
                return Err(bad());
            }
            Some(token.trim().to_owned())
        }
    };
    b.authn()
        .authenticate(credential.as_deref())
        .map_err(|e| ApiError::from_auth(&e))
}

/// `find_repo!`: an unknown id is a 404.
pub(crate) async fn find_repo<B: Backend>(b: &B, id: &str) -> Result<RepoInfo> {
    let repo_id = id
        .parse::<u64>()
        .ok()
        .and_then(RepoId::new)
        .ok_or_else(ApiError::not_found)?;
    b.directory()
        .get(repo_id)
        .await
        .ok_or_else(ApiError::not_found)
}

pub(crate) fn allowed<B: Backend>(b: &B, p: &Principal, action: Action, repo: RepoId) -> bool {
    b.authz().decide(p, action, repo) == Decision::Allow
}

/// `control_access`: a repository the caller cannot read, or a denied
/// action, is a 404 (fundamental 07, decision 9).
pub(crate) fn control_access<B: Backend>(
    b: &B,
    p: &Principal,
    repo: &RepoInfo,
    action: Action,
) -> Result<()> {
    if !allowed(b, p, Action::ReadRefs, repo.id) {
        return Err(ApiError::not_found());
    }
    if action != Action::ReadRefs && !allowed(b, p, action, repo.id) {
        return Err(ApiError::not_found());
    }
    Ok(())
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

#[allow(clippy::type_complexity)]
pub(crate) fn service<B: Backend>(
    b: &B,
) -> UpdateRefService<'_, B::Refs, B::Tx, B::Reconcile, B::Authz, B::Protections, B::Hooks, B::Rulesets> {
    UpdateRefService {
        refs: b.refs(),
        tx: b.tx(),
        reconcile: b.reconcile(),
        authz: b.authz(),
        protections: b.protections(),
        hooks: b.hooks(),
        rulesets: b.rulesets(),
        status_checks: &gitvault_core::memory::FailClosedStatusChecks,
    }
}

pub(crate) fn internal<E: Into<gitvault_core::error::ServiceError>>(e: E) -> ApiError {
    ApiError::from_service(&e.into())
}

/// `owner/name`, legacy-encoded, for API URLs.
pub(crate) fn repo_path(repo: &RepoInfo) -> String {
    legacy_encode(&format!("{}/{}", repo.owner_login, repo.name))
}

/// `GitVault.url`: the API base with a leading `api.` host label removed.
pub(crate) fn web_base(cfg: &ApiConfig) -> String {
    let api = &cfg.api_base;
    match api.split_once("://") {
        Some((scheme, rest)) => format!("{scheme}://{}", rest.strip_prefix("api.").unwrap_or(rest)),
        None => api.clone(),
    }
}

/// `Time#xmlschema` in UTC.
pub(crate) fn time(secs: i64) -> String {
    let s = secs.max(0) as u64;
    let rem = s % 86_400;
    format!(
        "{}T{:02}:{:02}:{:02}Z",
        iso_date(s),
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

fn msgpack_uint(buf: &mut Vec<u8>, n: u64) {
    match n {
        0..=0x7f => buf.push(n as u8),
        0x80..=0xff => buf.extend_from_slice(&[0xcc, n as u8]),
        0x100..=0xffff => {
            buf.push(0xcd);
            buf.extend_from_slice(&(n as u16).to_be_bytes());
        }
        0x1_0000..=0xffff_ffff => {
            buf.push(0xce);
            buf.extend_from_slice(&(n as u32).to_be_bytes());
        }
        _ => {
            buf.push(0xcf);
            buf.extend_from_slice(&n.to_be_bytes());
        }
    }
}

/// Node id of a commit: template `[0, repo_id, oid]` with prefix `C`
/// (`app/platform/objects/commit.rb`), encoded as in `encode::ref_node_id`.
pub(crate) fn commit_node_id(repo: RepoId, oid: &str) -> String {
    let mut buf = vec![0x93, 0x00];
    msgpack_uint(&mut buf, repo.get());
    buf.extend_from_slice(&[0xd9, oid.len() as u8]);
    buf.extend_from_slice(oid.as_bytes());
    format!("C_{}", URL_SAFE_NO_PAD.encode(buf))
}

/// Node id of a release: template `[0, repo_id, release_id]` with prefix `RE`
/// (`app/platform/objects/release.rb:10`).
pub(crate) fn release_node_id(repo: RepoId, id: u64) -> String {
    let mut buf = vec![0x93, 0x00];
    msgpack_uint(&mut buf, repo.get());
    msgpack_uint(&mut buf, id);
    format!("RE_{}", URL_SAFE_NO_PAD.encode(buf))
}

// ------------------------------------------------------------- request bodies

pub(crate) fn invalid_request(detail: &str) -> ApiError {
    ApiError::validation(format!("Invalid request.\n\n{detail}"))
}

/// Parses a JSON object body. An empty body is `{}`, as Rack reads it.
pub(crate) fn parse_object(body: &[u8]) -> Result<serde_json::Map<String, Value>> {
    if body.iter().all(u8::is_ascii_whitespace) {
        return Ok(serde_json::Map::new());
    }
    let value: Value =
        serde_json::from_slice(body).map_err(|_| ApiError::new(400, "Problems parsing JSON"))?;
    match value {
        Value::Object(m) => Ok(m),
        _ => Err(invalid_request("Request body must be a JSON object.")),
    }
}

/// Optional string field; `null` counts as absent.
pub(crate) fn opt_string(data: &serde_json::Map<String, Value>, key: &str) -> Result<Option<String>> {
    match data.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(_) => Err(invalid_request(&format!("\"{key}\" must be a string."))),
    }
}

// ------------------------------------------------------------- model errors

/// One entry of `Api::Serializer.validation_errors` (`app/api/serializer.rb:250`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FieldError {
    pub resource: &'static str,
    pub code: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub field: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

impl FieldError {
    /// Maps an ActiveModel error the way `validation_errors` does:
    /// `ERROR_MAP` messages become codes, `base` errors keep their message,
    /// other fields get `"<field> <message>"`.
    pub fn new(resource: &'static str, field: &'static str, message: &str) -> Self {
        let code = match message {
            "has already been taken" => Some("already_exists"),
            "is invalid" => Some("invalid"),
            "can't be blank" => Some("missing_field"),
            _ => None,
        };
        match code {
            Some(code) => Self { resource, code, field: Some(field), message: None },
            None if field == "base" => {
                Self { resource, code: "custom", field: None, message: Some(message.to_owned()) }
            }
            None => Self {
                resource,
                code: "custom",
                field: Some(field),
                message: Some(format!("{field} {message}")),
            },
        }
    }
}

#[derive(Serialize)]
struct ErrorsBody<'a> {
    message: &'a str,
    errors: &'a [FieldError],
    documentation_url: String,
    status: &'a str,
}

/// `deliver_error 422, errors: model.errors` (`app/api/app/error_dependency.rb:62`):
/// message, errors, documentation_url, status.
pub(crate) fn validation_failed(cfg: &ApiConfig, errors: &[FieldError], doc: &str) -> Response {
    json_response(
        StatusCode::UNPROCESSABLE_ENTITY,
        &ErrorsBody {
            message: "Validation Failed",
            errors,
            documentation_url: format!("{}{}", cfg.docs_base, doc),
            status: "422",
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_is_xmlschema() {
        assert_eq!(time(1_700_000_000), "2023-11-14T22:13:20Z");
    }

    #[test]
    fn field_errors_follow_validation_errors() {
        let e = FieldError::new("Release", "tag_name", "has already been taken");
        assert_eq!((e.code, e.field, e.message), ("already_exists", Some("tag_name"), None));
        let e = FieldError::new("Release", "base", "Repository is empty.");
        assert_eq!((e.code, e.field, e.message.as_deref()), ("custom", None, Some("Repository is empty.")));
        let e = FieldError::new("Release", "tag_name", "is not well-formed");
        assert_eq!(e.message.as_deref(), Some("tag_name is not well-formed"));
    }
}
