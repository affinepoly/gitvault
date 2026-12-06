//! Secret scanning endpoints (app/api/repository_secret_scanning.rb,
//! organization_secret_scanning.rb), JSON from
//! app/api/serializer/secret_scanning_alert_dependency.rb.

use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, RawQuery, State};
use axum::http::HeaderMap;
use axum::response::Response;
use serde::Serialize;

use gitvault_api::platform::clock::Clock;
use gitvault_api::response::ApiError;
use gitvault_api::shared::request::Authed;
use gitvault_core::auth::{CredentialKind, Principal};
use gitvault_security::enablement::{delegated_bypass_enabled, push_protection_enabled, secret_scanning_enabled};
use gitvault_security::ports::SecretDetector;
use gitvault_security::push_protection::BypassReason;
use gitvault_security::secret_scanning::{self as ss, Resolution, StateChangeRequest};
use gitvault_security::SecurityError;

use crate::access::Perm;
use crate::code_scanning::visible_org_repos;
use crate::common::*;
use crate::model::{SecretLocation, SecretRecord, SecurityRepo};
use crate::ports::{SecretScanningStore, SecurityAuthz};
use crate::SecurityBackend;

const UNAVAILABLE: &str = "Secret scanning unavailable. Please try again later.";

fn unavailable(e: SecurityError) -> ApiError {
    port_error(e, UNAVAILABLE)
}

// ------------------------------------------------------------ JSON

/// `REPOSITORY_BLOB` details (secret_scanning_alert_dependency.rb:383-394).
#[derive(Serialize)]
struct LocationDetails {
    path: String,
    start_line: u64,
    end_line: u64,
    start_column: u64,
    end_column: u64,
    blob_sha: String,
    blob_url: String,
    commit_sha: String,
    commit_url: String,
}

#[derive(Serialize)]
struct LocationBody {
    #[serde(rename = "type")]
    kind: &'static str,
    details: LocationDetails,
}

fn location_details<B: SecurityBackend>(b: &B, repo: &SecurityRepo, l: &SecretLocation) -> LocationDetails {
    let nwo = repo.full_name();
    LocationDetails {
        path: l.path.clone(),
        start_line: l.start_line,
        end_line: l.end_line,
        start_column: l.start_column,
        end_column: l.end_column,
        blob_sha: l.blob_sha.clone(),
        blob_url: api_url(b, &format!("/repos/{nwo}/git/blobs/{}", l.blob_sha)),
        commit_sha: l.commit_sha.clone(),
        commit_url: api_url(b, &format!("/repos/{nwo}/git/commits/{}", l.commit_sha)),
    }
}

/// `secret_scanning_alert_hash` (secret_scanning_alert_dependency.rb:63-107)
/// with `resolution_payload` (:155-174) and `bypass_payload` (:221-258).
#[derive(Serialize)]
struct AlertBody {
    number: u64,
    created_at: String,
    updated_at: String,
    url: String,
    html_url: String,
    locations_url: String,
    state: &'static str,
    secret_type: String,
    secret_type_display_name: String,
    provider: Option<String>,
    provider_slug: Option<String>,
    validity: String,
    multi_repo: bool,
    is_base64_encoded: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    secret: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    first_location_detected: Option<LocationDetails>,
    publicly_leaked: bool,
    resolution: Option<&'static str>,
    resolved_by: Option<UserBody>,
    resolved_at: Option<String>,
    resolution_comment: Option<String>,
    push_protection_bypassed: bool,
    push_protection_bypassed_by: Option<UserBody>,
    push_protection_bypassed_at: Option<String>,
    push_protection_bypass_request_reviewer: Option<UserBody>,
    push_protection_bypass_request_reviewer_comment: Option<String>,
    push_protection_bypass_request_comment: Option<String>,
    push_protection_bypass_request_html_url: Option<String>,
    assigned_to: Option<UserBody>,
    #[serde(skip_serializing_if = "Option::is_none")]
    repository: Option<RepoBody>,
}

async fn alert_body<B: SecurityBackend>(b: &B, repo: &SecurityRepo, r: &SecretRecord, hide_secret: bool) -> Result<AlertBody> {
    let a = &r.alert;
    let m = &r.meta;
    let nwo = repo.full_name();
    let reopened = a.reopened();
    let bypassed = m.bypassed_by.is_some();
    Ok(AlertBody {
        number: a.number,
        created_at: time(m.created_at),
        updated_at: time(m.updated_at),
        url: api_url(b, &format!("/repos/{nwo}/secret-scanning/alerts/{}", a.number)),
        html_url: html_url(b, &format!("/{nwo}/security/secret-scanning/{}", a.number)),
        locations_url: api_url(b, &format!("/repos/{nwo}/secret-scanning/alerts/{}/locations", a.number)),
        state: if a.resolved() { "resolved" } else { "open" },
        secret_type: a.token_type.clone(),
        secret_type_display_name: m.display_name.clone(),
        provider: m.provider.clone(),
        provider_slug: m.provider.as_ref().filter(|p| !p.is_empty()).map(|p| p.to_lowercase().replace(' ', "_")),
        validity: m.validity.clone(),
        multi_repo: m.multi_repo,
        is_base64_encoded: m.is_base64_encoded,
        secret: if hide_secret { None } else { m.secret.clone().filter(|s| !s.is_empty()) },
        first_location_detected: m.locations.first().map(|l| location_details(b, repo, l)),
        publicly_leaked: m.publicly_leaked,
        resolution: if reopened { None } else { a.resolution.map(Resolution::as_str) },
        resolved_by: if reopened { None } else { user_body(b, a.resolver).await? },
        resolved_at: if reopened { None } else { opt_time(m.resolved_at) },
        resolution_comment: a.resolution_comment.clone().filter(|c| !c.is_empty()),
        push_protection_bypassed: bypassed,
        push_protection_bypassed_by: if bypassed { user_body(b, m.bypassed_by).await? } else { None },
        push_protection_bypassed_at: if bypassed { opt_time(m.bypassed_at) } else { None },
        push_protection_bypass_request_reviewer: None,
        push_protection_bypass_request_reviewer_comment: None,
        push_protection_bypass_request_comment: None,
        push_protection_bypass_request_html_url: None,
        assigned_to: None,
        repository: None,
    })
}

// ------------------------------------------------------------ request steps

/// `validate_repository_access_for_alerts_apis` (secret_scanning_helpers.rb:20-23).
fn ensure_enabled(repo: &SecurityRepo) -> Result<()> {
    if secret_scanning_enabled(&repo.facts) {
        Ok(())
    } else {
        Err(ApiError::new(404, "Secret scanning is disabled on this repository."))
    }
}

/// `alert_number < 1` (repository_secret_scanning.rb:170-172).
fn alert_number(raw: &str) -> Result<u64> {
    let n = int_param(raw)?;
    if n < 1 {
        return Err(ApiError::new(400, "alert_number is not valid"));
    }
    Ok(n as u64)
}

async fn prelude<B: SecurityBackend>(
    b: &B,
    id: &str,
    auth: &Authed,
    headers: &HeaderMap,
    perm: Perm,
) -> Result<(SecurityRepo, RepoCaller)> {
    let p = authenticate(b, auth, headers)?;
    let repo = find_repo(b, id).await?;
    let c = repo_caller(b, p, &repo).await?;
    control_access(b, &c, &repo, perm)?;
    ensure_enabled(&repo)?;
    Ok((repo, c))
}

async fn records<B: SecurityBackend>(b: &B, repo: &SecurityRepo) -> Result<Vec<SecretRecord>> {
    let mut out = Vec::new();
    for alert in b.detector().alerts(repo.id).await.map_err(unavailable)? {
        let meta = b.secrets().meta(repo.id, alert.number).await.map_err(unavailable)?.unwrap_or_default();
        out.push(SecretRecord { alert, meta });
    }
    Ok(out)
}

async fn find_alert<B: SecurityBackend>(b: &B, repo: &SecurityRepo, number: u64) -> Result<SecretRecord> {
    records(b, repo)
        .await?
        .into_iter()
        .find(|r| r.alert.number == number)
        .ok_or_else(|| ApiError::new(404, format!("No alert found for alert id {number}")))
}

/// The list filters shared by the repository and organization lists.
fn filter_and_sort<T>(
    mut rows: Vec<T>,
    pairs: &[(String, String)],
    resolutions: &[Resolution],
    rec: impl Fn(&T) -> &SecretRecord,
) -> Result<Vec<T>> {
    let state = param(pairs, "state").map(ss::parse_state_filter).transpose().map_err(domain_error)?;
    let types: Option<Vec<&str>> =
        param(pairs, "secret_types").or(param(pairs, "secret_type")).map(|t| t.split(',').collect());
    rows.retain(|t| {
        let r = rec(t);
        state.is_none_or(|s| r.alert.state() == s)
            && (resolutions.is_empty() || r.alert.resolution.is_some_and(|x| resolutions.contains(&x)))
            && types.as_ref().is_none_or(|ts| ts.contains(&r.alert.token_type.as_str()))
    });
    let updated = param(pairs, "sort").is_some_and(|s| s == "updated");
    let asc = param(pairs, "direction").is_some_and(|d| d == "asc");
    rows.sort_by_key(|t| {
        let r = rec(t);
        (if updated { r.meta.updated_at } else { r.meta.created_at }, r.alert.number)
    });
    if !asc {
        rows.reverse();
    }
    Ok(rows)
}

fn hide_secret(pairs: &[(String, String)]) -> bool {
    param(pairs, "hide_secret") == Some("true")
}

// ------------------------------------------------------------ handlers

/// secret-scanning/list-alerts-for-repo (repository_secret_scanning.rb:12-154).
/// Page-number paging; validity, provider, assignee and cursor filters are
/// not ported.
pub async fn list<B: SecurityBackend>(
    State(b): State<Arc<B>>,
    Path(id): Path<String>,
    RawQuery(raw): RawQuery,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let r = async {
        let (repo, _) = prelude(&*b, &id, &auth, &headers, Perm::ReadSecretScanning).await?;
        let pairs = query_pairs(raw.as_deref());
        if let Some(s) = param(&pairs, "state") {
            ss::parse_state_filter(s).map_err(domain_error)?;
        }
        let resolutions = match param(&pairs, "resolution") {
            Some(r) => ss::parse_resolution_filter(r).map_err(domain_error)?,
            None => Vec::new(),
        };
        let rows = filter_and_sort(records(&*b, &repo).await?, &pairs, &resolutions, |r| r)?;
        let (page, link) =
            paginate(rows, &pairs, api_url(&*b, &format!("/repositories/{}/secret-scanning/alerts", repo.id)), raw.as_deref());
        let mut body = Vec::with_capacity(page.len());
        for r in &page {
            body.push(alert_body(&*b, &repo, r, hide_secret(&pairs)).await?);
        }
        Ok(with_link(ok_json(&body), link))
    }
    .await;
    finish(&*b, r)
}

/// secret-scanning/get-alert (repository_secret_scanning.rb:156-181).
pub async fn get_alert<B: SecurityBackend>(
    State(b): State<Arc<B>>,
    Path((id, number)): Path<(String, String)>,
    RawQuery(raw): RawQuery,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let r = async {
        let (repo, _) = prelude(&*b, &id, &auth, &headers, Perm::ReadSecretScanning).await?;
        let n = alert_number(&number)?;
        let pairs = query_pairs(raw.as_deref());
        let rec = find_alert(&*b, &repo, n).await?;
        Ok(ok_json(&alert_body(&*b, &repo, &rec, hide_secret(&pairs)).await?))
    }
    .await;
    finish(&*b, r)
}

/// secret-scanning/update-alert (repository_secret_scanning.rb:183-325).
/// Assignee and validity updates are not ported.
pub async fn update<B: SecurityBackend>(
    State(b): State<Arc<B>>,
    Path((id, number)): Path<(String, String)>,
    auth: Authed,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let r = async {
        let (repo, c) = prelude(&*b, &id, &auth, &headers, Perm::WriteSecretScanning).await?;
        let n = alert_number(&number)?;
        let data = parse_object(&body)?;
        let req = StateChangeRequest {
            state: opt_enum(&data, "state", &["open", "resolved"])?,
            resolution: opt_string(&data, "resolution")?,
            resolution_comment: opt_string(&data, "resolution_comment")?,
        };
        if req.state.as_deref().is_some_and(|s| !s.is_empty()) {
            if repo.delegated_secret_closures {
                let reviewer = b.authz().secret_closure_reviewer(c.user_id(), &repo).await.map_err(unavailable)?;
                if !reviewer {
                    return Err(ApiError::new(
                        403,
                        if matches!(c.principal, Principal::Installation { .. }) {
                            "The installation must be a valid reviewer to resolve alerts in this repository. You need the \"secret scanning alert dismissal requests\" permission to perform this action with an installation."
                        } else {
                            "User must be a valid reviewer to resolve alerts in this repository."
                        },
                    ));
                }
            }
            let rec = find_alert(&*b, &repo, n).await?;
            let resolution = ss::validate_state_change(&rec.alert, &req).map_err(domain_error)?;
            let comment = req
                .resolution_comment
                .as_deref()
                .filter(|c| !c.is_empty())
                .map(|c| c.replace("\r\n", "\n").replace('\r', "\n"));
            b.detector().resolve_alert(repo.id, n, resolution, c.user_id(), comment).await.map_err(|e| match e {
                SecurityError::NotFound => ApiError::new(404, format!("No alert found for alert id {n}")),
                SecurityError::Api(e) => ApiError::new(400, format!("Invalid Argument Error: {}", e.message)),
                SecurityError::InvalidReason(m) => ApiError::new(400, format!("Invalid Argument Error: {m}")),
                SecurityError::Unavailable => ApiError::new(503, UNAVAILABLE),
            })?;
            let now = b.clock().now_unix();
            let mut meta = rec.meta;
            meta.updated_at = now;
            meta.resolved_at = (resolution != Resolution::Reopened).then_some(now);
            b.secrets().put_meta(repo.id, n, meta).await.map_err(unavailable)?;
        }
        let updated = find_alert(&*b, &repo, n).await.map_err(|_| ApiError::new(500, "Couldn't get updated alert"))?;
        Ok(ok_json(&alert_body(&*b, &repo, &updated, false).await?))
    }
    .await;
    finish(&*b, r)
}

/// secret-scanning/list-locations-for-alert (repository_secret_scanning.rb:327-345).
pub async fn locations<B: SecurityBackend>(
    State(b): State<Arc<B>>,
    Path((id, number)): Path<(String, String)>,
    RawQuery(raw): RawQuery,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let r = async {
        let (repo, _) = prelude(&*b, &id, &auth, &headers, Perm::ReadSecretScanning).await?;
        let n = alert_number(&number)?;
        let pairs = query_pairs(raw.as_deref());
        let rec = find_alert(&*b, &repo, n).await?;
        let (page, link) = paginate(
            rec.meta.locations,
            &pairs,
            api_url(&*b, &format!("/repositories/{}/secret-scanning/alerts/{n}/locations", repo.id)),
            raw.as_deref(),
        );
        let body: Vec<LocationBody> =
            page.iter().map(|l| LocationBody { kind: "commit", details: location_details(&*b, &repo, l) }).collect();
        Ok(with_link(ok_json(&body), link))
    }
    .await;
    finish(&*b, r)
}

#[derive(Serialize)]
struct BypassBody {
    reason: &'static str,
    expire_at: String,
    token_type: String,
}

/// secret-scanning/create-push-protection-bypass
/// (repository_secret_scanning.rb:347-381, role at
/// config/access_control/roles.rb:5290-5306).
pub async fn bypass<B: SecurityBackend>(
    State(b): State<Arc<B>>,
    Path(id): Path<String>,
    auth: Authed,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let r = async {
        let p = authenticate(&*b, &auth, &headers)?;
        let repo = find_repo(&*b, &id).await?;
        // `allow_integrations: false`.
        if matches!(p, Principal::Installation { .. }) {
            return Err(ApiError::new(403, CredentialKind::App.forbidden_message()));
        }
        let c = repo_caller(&*b, p, &repo).await?;
        control_access(&*b, &c, &repo, Perm::BypassPushProtection)?;
        if !push_protection_enabled(&repo.facts, false) {
            return Err(ApiError::not_found());
        }
        if delegated_bypass_enabled(&repo.facts) {
            let reviewer = c.principal.grant().is_none()
                && b.authz().bypass_reviewer(c.user_id(), &repo).await.map_err(unavailable)?;
            if !reviewer {
                return Err(ApiError::not_found());
            }
        }
        let data = parse_object(&body)?;
        let reasons: Vec<&str> = BypassReason::ALL.iter().map(|r| r.as_str()).collect();
        let reason = opt_enum(&data, "reason", &reasons)?.ok_or_else(|| invalid_request("\"reason\" wasn't supplied."))?;
        let placeholder_id =
            opt_string(&data, "placeholder_id")?.ok_or_else(|| invalid_request("\"placeholder_id\" wasn't supplied."))?;
        let reason = BypassReason::parse(&reason).ok_or_else(|| invalid_request("\"reason\" is not valid."))?;
        let not_found = || ApiError::new(404, format!("No bypass found for placeholder id {placeholder_id}"));
        let failed = |_| ApiError::new(500, "Failed to bypass push protected secret. Please try again later.");
        let placeholder = b.secrets().placeholder(repo.id, &placeholder_id).await.map_err(failed)?.ok_or_else(not_found)?;
        if placeholder.actor != c.user_id() {
            return Err(ApiError::not_found());
        }
        b.detector()
            .allow_secret(repo.id, c.user_id(), &placeholder.token_signature, reason)
            .await
            .map_err(failed)?;
        b.secrets().remove_placeholder(repo.id, &placeholder_id).await.map_err(failed)?;
        Ok(ok_json(&BypassBody {
            reason: reason.as_str(),
            expire_at: time(placeholder.expire_at),
            token_type: placeholder.token_type,
        }))
    }
    .await;
    finish(&*b, r)
}

/// The organization list's resolution filter also accepts
/// `hidden_by_config` (organization_secret_scanning.rb:29-37).
fn org_resolution_filter(param: &str) -> Result<Vec<Resolution>> {
    param
        .split(',')
        .map(|r| {
            Resolution::parse(r)
                .filter(|r| Resolution::FILTERABLE.contains(r) || *r == Resolution::HiddenByConfig)
                .ok_or_else(|| {
                    ApiError::new(422, "resolution is invalid: it must be one of 'revoked', 'false_positive', 'used_in_tests', 'pattern_deleted', 'pattern_edited', 'hidden_by_config' or 'wont_fix'")
                })
        })
        .collect()
}

/// secret-scanning/list-alerts-for-org (organization_secret_scanning.rb).
pub async fn list_org<B: SecurityBackend>(
    State(b): State<Arc<B>>,
    Path(id): Path<String>,
    RawQuery(raw): RawQuery,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let r = async {
        let p = authenticate(&*b, &auth, &headers)?;
        let org = find_org(&*b, &id).await?;
        if !org.secret_scanning_available {
            return Err(ApiError::not_found());
        }
        org_control_access(&*b, &p, &org, Perm::ListOrgSecretScanning).await?;
        let pairs = query_pairs(raw.as_deref());
        if let Some(s) = param(&pairs, "state") {
            ss::parse_state_filter(s).map_err(domain_error)?;
        }
        let resolutions = match param(&pairs, "resolution") {
            Some(r) => org_resolution_filter(r)?,
            None => Vec::new(),
        };
        let repos = visible_org_repos(&*b, &p, org.id, Perm::ReadSecretScanning).await?;
        let mut rows: Vec<(&SecurityRepo, SecretRecord)> = Vec::new();
        for repo in repos.iter().filter(|r| secret_scanning_enabled(&r.facts)) {
            for rec in records(&*b, repo).await? {
                rows.push((repo, rec));
            }
        }
        let rows = filter_and_sort(rows, &pairs, &resolutions, |(_, r)| r)?;
        let (page, link) =
            paginate(rows, &pairs, api_url(&*b, &format!("/organizations/{}/secret-scanning/alerts", org.id)), raw.as_deref());
        let mut body = Vec::with_capacity(page.len());
        for (repo, rec) in &page {
            let mut a = alert_body(&*b, repo, rec, hide_secret(&pairs)).await?;
            a.repository = Some(repo_body(&*b, repo));
            body.push(a);
        }
        Ok(with_link(ok_json(&body), link))
    }
    .await;
    finish(&*b, r)
}

