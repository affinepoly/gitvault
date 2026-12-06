//! Code scanning endpoints (app/api/repository_code_scanning.rb,
//! organization_code_scanning.rb), JSON from
//! app/api/serializer/code_scanning_dependency.rb.

use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, RawQuery, State};
use axum::http::HeaderMap;
use axum::response::Response;
use serde::Serialize;
use serde_json::Value;

use gitvault_api::response::ApiError;
use gitvault_api::shared::request::Authed;
use gitvault_api::platform::clock::Clock;
use gitvault_core::auth::Principal;
use gitvault_security::code_scanning::{self as cs, CodeScanningAlertState, DismissAction};
use gitvault_security::ports::CodeScanningEngine;

use crate::access::Perm;
use crate::common::*;
use crate::model::{AlertInstance, Analysis, CodeScanningRecord, SecurityRepo};
use crate::ports::{CodeScanningStore, SecurityAuthz, SecurityDirectory};
use crate::SecurityBackend;

/// `MAX_ALERT_NUMBER` / `MAX_PAGE` (code_scanning_helpers.rb:10,
/// repository_code_scanning.rb:11).
pub const MAX_ALERT_NUMBER: i64 = 4_294_967_295;
pub const MAX_PAGE: u64 = 4_294_967_295;

const UNAVAILABLE: &str = "Code scanning unavailable. Please try again later.";
const FORBID_READ: &str = "You are not authorized to read code scanning alerts.";
const FORBID_WRITE: &str = "You are not authorized to write code scanning alerts.";
/// code_scanning_helpers.rb:7-9
const ADVANCED_SECURITY_DISABLED: &str = "Advanced Security must be enabled for this repository to use code scanning.";
const CODE_SECURITY_DISABLED: &str = "Code Security must be enabled for this repository to use code scanning.";
const REPOSITORY_DISABLED: &str =
    "Code scanning is not enabled for this repository. Please enable code scanning in the repository settings.";

fn unavailable(e: gitvault_security::SecurityError) -> ApiError {
    port_error(e, UNAVAILABLE)
}

// ------------------------------------------------------------ JSON

#[derive(Serialize)]
struct RuleBody {
    id: String,
    severity: String,
    description: String,
    name: String,
    tags: Vec<String>,
    full_description: String,
    help: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    help_uri: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    security_severity_level: Option<String>,
}

#[derive(Serialize)]
struct ToolBody {
    name: String,
    guid: Option<String>,
    version: Option<String>,
}

#[derive(Serialize)]
struct MessageBody {
    text: String,
}

#[derive(Serialize)]
struct LocationBody {
    path: String,
    start_line: u64,
    end_line: u64,
    start_column: u64,
    end_column: u64,
}

/// `code_scanning_alert_instance_hash` (code_scanning_dependency.rb:301-333).
#[derive(Serialize)]
struct InstanceBody {
    #[serde(rename = "ref")]
    ref_name: String,
    analysis_key: String,
    environment: String,
    category: String,
    state: &'static str,
    commit_sha: String,
    message: MessageBody,
    location: LocationBody,
    classifications: Vec<String>,
}

fn instance_body(i: &AlertInstance, dismissed: bool) -> InstanceBody {
    InstanceBody {
        ref_name: i.ref_name.clone(),
        analysis_key: i.analysis_key.clone(),
        environment: i.environment.clone(),
        category: i.category.clone(),
        state: if dismissed {
            "dismissed"
        } else if i.fixed {
            "fixed"
        } else {
            "open"
        },
        commit_sha: i.commit_sha.clone(),
        message: MessageBody { text: i.message.clone() },
        location: LocationBody {
            path: i.path.clone(),
            start_line: i.start_line,
            end_line: i.end_line,
            start_column: i.start_column,
            end_column: i.end_column,
        },
        classifications: i.classifications.clone(),
    }
}

/// `code_scanning_alert_base_hash` (code_scanning_dependency.rb:335-394).
#[derive(Serialize)]
struct AlertBody {
    number: u64,
    created_at: String,
    updated_at: String,
    url: String,
    html_url: String,
    state: Option<&'static str>,
    fixed_at: Option<String>,
    dismissed_by: Option<UserBody>,
    dismissed_at: Option<String>,
    dismissed_reason: Option<&'static str>,
    dismissed_comment: Option<String>,
    rule: RuleBody,
    tool: ToolBody,
    most_recent_instance: Option<InstanceBody>,
    instances_url: String,
    dismissal_approved_by: Option<UserBody>,
    assignees: Vec<UserBody>,
    #[serde(skip_serializing_if = "Option::is_none")]
    repository: Option<RepoBody>,
}

async fn alert_body<B: SecurityBackend>(b: &B, repo: &SecurityRepo, r: &CodeScanningRecord) -> Result<AlertBody> {
    let a = &r.alert;
    let m = &r.meta;
    let base = format!("/repos/{}/code-scanning/alerts/{}", repo.full_name(), a.number);
    let dismissed = a.state == CodeScanningAlertState::Dismissed;
    let fixed = a.state == CodeScanningAlertState::Fixed;
    let mut assignees = Vec::new();
    for id in &m.assignees {
        if let Some(u) = user_body(b, Some(*id)).await? {
            assignees.push(u);
        }
    }
    Ok(AlertBody {
        number: a.number,
        created_at: time(m.created_at),
        updated_at: time(m.updated_at),
        url: api_url(b, &base),
        html_url: html_url(b, &format!("/{}/security/code-scanning/{}", repo.full_name(), a.number)),
        state: Some(a.state.as_str()),
        fixed_at: if fixed { opt_time(m.fixed_at) } else { None },
        dismissed_by: if dismissed { user_body(b, a.dismissed_by).await? } else { None },
        dismissed_at: if dismissed { opt_time(m.dismissed_at) } else { None },
        dismissed_reason: if dismissed { a.dismissed_reason.map(|r| r.api_str()) } else { None },
        dismissed_comment: if dismissed { a.dismissed_comment.clone().filter(|c| !c.is_empty()) } else { None },
        rule: RuleBody {
            id: a.rule_id.clone(),
            severity: a.severity.map_or("none", |s| s.as_str()).to_owned(),
            description: m.rule_description.clone(),
            name: m.rule_name.clone(),
            tags: m.rule_tags.clone(),
            full_description: m.rule_full_description.clone(),
            help: m.rule_help.clone(),
            help_uri: m.rule_help_uri.clone().filter(|u| !u.is_empty()),
            security_severity_level: a.security_severity.map(|s| s.as_str().to_owned()),
        },
        tool: ToolBody { name: a.tool.clone(), guid: m.tool_guid.clone(), version: m.tool_version.clone() },
        most_recent_instance: m.instances.first().map(|i| instance_body(i, dismissed)),
        instances_url: api_url(b, &format!("{base}/instances")),
        dismissal_approved_by: user_body(b, m.dismissal_approved_by).await?,
        assignees,
        repository: None,
    })
}

/// `code_scanning_alert_hash` (code_scanning_dependency.rb:22-42): off the
/// default branch, an alert that is not dismissed has no state.
async fn single_alert_body<B: SecurityBackend>(b: &B, repo: &SecurityRepo, r: &CodeScanningRecord) -> Result<AlertBody> {
    let mut body = alert_body(b, repo, r).await?;
    let on_default = r.meta.instances.first().map(|i| Some(&i.ref_name) == repo.default_ref.as_ref()).unwrap_or(false);
    if body.state != Some("dismissed") && !on_default {
        body.state = None;
        body.fixed_at = None;
    }
    Ok(body)
}

/// `code_scanning_analysis_hash` (code_scanning_dependency.rb:141-167).
#[derive(Serialize)]
struct AnalysisBody {
    #[serde(rename = "ref")]
    ref_name: String,
    commit_sha: String,
    analysis_key: String,
    environment: String,
    category: String,
    error: String,
    created_at: String,
    results_count: u64,
    rules_count: u64,
    id: u64,
    url: String,
    sarif_id: String,
    tool: ToolBody,
    deletable: bool,
    warning: String,
}

fn analysis_body<B: SecurityBackend>(b: &B, repo: &SecurityRepo, a: &Analysis) -> AnalysisBody {
    AnalysisBody {
        ref_name: a.ref_name.clone(),
        commit_sha: a.commit_sha.clone(),
        analysis_key: a.analysis_key.clone(),
        environment: a.environment.clone(),
        category: a.category.clone(),
        error: a.error.clone(),
        created_at: time(a.created_at),
        results_count: a.results_count,
        rules_count: a.rules_count,
        id: a.id,
        url: api_url(b, &format!("/repos/{}/code-scanning/analyses/{}", repo.full_name(), a.id)),
        sarif_id: a.sarif_id.clone(),
        tool: ToolBody { name: a.tool_name.clone(), guid: a.tool_guid.clone(), version: a.tool_version.clone() },
        deletable: a.deletable,
        warning: a.warning.clone(),
    }
}

// ------------------------------------------------------------ request steps

/// `ensure_code_scanning_enabled!` (code_scanning_helpers.rb:48-63).
fn ensure_enabled(repo: &SecurityRepo) -> Result<()> {
    let s = &repo.code_scanning;
    if s.disabled_by_advanced_security {
        return Err(ApiError::new(403, ADVANCED_SECURITY_DISABLED));
    }
    if s.disabled_by_code_security {
        return Err(ApiError::new(403, CODE_SECURITY_DISABLED));
    }
    if !s.usable {
        return Err(ApiError::new(403, REPOSITORY_DISABLED));
    }
    Ok(())
}

/// `ensure_valid_alert_number!` (code_scanning_helpers.rb:132-135).
fn alert_number(raw: &str) -> Result<u64> {
    let n = int_param(raw)?;
    if n < 1 {
        return Err(ApiError::new(400, "alert_number must be greater than zero"));
    }
    if n > MAX_ALERT_NUMBER {
        return Err(ApiError::new(400, format!("alert_number must be less than {}", MAX_ALERT_NUMBER + 1)));
    }
    Ok(n as u64)
}

/// find_repo!, read check, code scanning enabled, then an optional alert
/// number, then the ability with its forbid message.
async fn prelude<B: SecurityBackend>(
    b: &B,
    id: &str,
    auth: &Authed,
    headers: &HeaderMap,
    number: Option<&str>,
    perm: Perm,
    forbid: &str,
) -> Result<(SecurityRepo, RepoCaller, Option<u64>)> {
    let p = authenticate(b, auth, headers)?;
    let repo = find_repo(b, id).await?;
    let c = repo_caller(b, p, &repo).await?;
    ensure_read_repo(b, &c, &repo)?;
    ensure_enabled(&repo)?;
    let n = number.map(alert_number).transpose()?;
    control_access_forbid(b, &c, &repo, perm, forbid)?;
    Ok((repo, c, n))
}

async fn find_alert<B: SecurityBackend>(b: &B, repo: &SecurityRepo, number: u64) -> Result<CodeScanningRecord> {
    let alert = b
        .engine()
        .alerts(repo.id)
        .await
        .map_err(unavailable)?
        .into_iter()
        .find(|a| a.number == number)
        .ok_or_else(|| ApiError::new(404, format!("No alert found for alert number {number}")))?;
    let meta = b.code_scanning().meta(repo.id, number).await.map_err(unavailable)?.unwrap_or_default();
    Ok(CodeScanningRecord { alert, meta })
}

async fn records<B: SecurityBackend>(b: &B, repo: &SecurityRepo) -> Result<Vec<CodeScanningRecord>> {
    let mut out = Vec::new();
    for alert in b.engine().alerts(repo.id).await.map_err(unavailable)? {
        let meta = b.code_scanning().meta(repo.id, alert.number).await.map_err(unavailable)?.unwrap_or_default();
        out.push(CodeScanningRecord { alert, meta });
    }
    Ok(out)
}

/// `ensure_non_conflicting_tool_params!` and
/// `ensure_non_conflicting_cursor_params!` (code_scanning_helpers.rb:66-83).
fn ensure_params(pairs: &[(String, String)], cursors: bool) -> Result<()> {
    let present = |k: &str| param(pairs, k).is_some_and(|v| !v.trim().is_empty());
    let has = |k: &str| pairs.iter().any(|(pk, _)| pk == k);
    if cursors {
        if has("after") && has("before") {
            return Err(ApiError::new(400, "Please do not provide both 'before' and 'after' parameters."));
        }
        if has("page") && (has("after") || has("before")) {
            return Err(ApiError::new(
                400,
                "Please do not provide both 'page' and cursor parameters ('before' or 'after').",
            ));
        }
    }
    if present("tool_name") && present("tool_guid") {
        return Err(ApiError::new(400, "Please do not provide both 'tool_name' and 'tool_guid' parameters."));
    }
    Ok(())
}

/// `fully_qualified_ref_param` (repository_code_scanning.rb:464-486).
fn ref_names(pairs: &[(String, String)]) -> Vec<String> {
    if let Some(r) = param(pairs, "ref").filter(|r| !r.is_empty()) {
        return vec![if r.starts_with("refs/") { r.to_owned() } else { format!("refs/heads/{r}") }];
    }
    if let Some(pr) = param(pairs, "pr").filter(|r| !r.is_empty()) {
        return vec![format!("refs/pull/{pr}/merge")];
    }
    Vec::new()
}

/// `to_alert_state_filter`: unknown states mean all (turboscan.rb:1125-1139).
fn state_filter(s: Option<&str>) -> Option<CodeScanningAlertState> {
    match s {
        Some("open") => Some(CodeScanningAlertState::Open),
        Some("dismissed") => Some(CodeScanningAlertState::Dismissed),
        Some("fixed") => Some(CodeScanningAlertState::Fixed),
        _ => None,
    }
}

/// `to_severity`: rule severities and security severity levels; anything
/// else is no filter (turboscan.rb:1168-1174).
fn severity_matches(r: &CodeScanningRecord, sev: Option<&str>) -> bool {
    let Some(sev) = sev.map(str::to_lowercase) else { return true };
    let known = ["critical", "high", "medium", "low", "warning", "note", "error"];
    if !known.contains(&sev.as_str()) {
        return true;
    }
    r.alert.severity.is_some_and(|s| s.as_str() == sev) || r.alert.security_severity.is_some_and(|s| s.as_str() == sev)
}

fn filter_and_sort<T>(mut rows: Vec<T>, pairs: &[(String, String)], rec: impl Fn(&T) -> &CodeScanningRecord) -> Vec<T> {
    let state = state_filter(param(pairs, "state"));
    let tool = param(pairs, "tool_name").filter(|t| !t.is_empty());
    let guid = param(pairs, "tool_guid").filter(|t| !t.is_empty());
    let sev = param(pairs, "severity");
    rows.retain(|t| {
        let r = rec(t);
        state.is_none_or(|s| r.alert.state == s)
            && tool.is_none_or(|t| r.alert.tool == t)
            && guid.is_none_or(|g| r.meta.tool_guid.as_deref() == Some(g))
            && severity_matches(r, sev)
    });
    let updated = param(pairs, "sort").is_some_and(|s| s.eq_ignore_ascii_case("updated"));
    let asc = param(pairs, "direction").is_some_and(|d| d.eq_ignore_ascii_case("asc"));
    rows.sort_by_key(|t| {
        let r = rec(t);
        (if updated { r.meta.updated_at } else { r.meta.created_at }, r.alert.number)
    });
    if !asc {
        rows.reverse();
    }
    rows
}

// ------------------------------------------------------------ handlers

/// code-scanning/list-alerts-for-repo (repository_code_scanning.rb:93-165).
pub async fn list<B: SecurityBackend>(
    State(b): State<Arc<B>>,
    Path(id): Path<String>,
    RawQuery(raw): RawQuery,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let r = async {
        let (repo, _, _) = prelude(&*b, &id, &auth, &headers, None, Perm::ReadCodeScanning, FORBID_READ).await?;
        let pairs = query_pairs(raw.as_deref());
        ensure_params(&pairs, true)?;
        if param_is_array(&pairs, "ref") {
            return Err(ApiError::new(400, "Only one `ref` parameter is allowed."));
        }
        let mut refs = ref_names(&pairs);
        if refs.is_empty() {
            let Some(default) = repo.default_ref.clone() else {
                return Err(ApiError::new(404, "no default branch found"));
            };
            refs = vec![default];
        }
        if !repo.code_scanning.analysis_exists {
            return Err(ApiError::new(404, "no analysis found"));
        }
        let page = param(&pairs, "page").and_then(|p| p.trim().parse::<u64>().ok()).unwrap_or(1);
        if page > MAX_PAGE {
            return Err(ApiError::new(400, "Requested page exceeds maximum allowed range."));
        }
        let mut rows = records(&*b, &repo).await?;
        rows.retain(|r| r.meta.instances.iter().any(|i| refs.contains(&i.ref_name)));
        let rows = filter_and_sort(rows, &pairs, |r| r);
        let (page, link) = paginate(rows, &pairs, api_url(&*b, &format!("/repositories/{}/code-scanning/alerts", repo.id)), raw.as_deref());
        let mut body = Vec::with_capacity(page.len());
        for r in &page {
            body.push(alert_body(&*b, &repo, r).await?);
        }
        Ok(with_link(ok_json(&body), link))
    }
    .await;
    finish(&*b, r)
}

/// code-scanning/get-alert (repository_code_scanning.rb:167-210). Linked
/// pull requests are not ported.
pub async fn get_alert<B: SecurityBackend>(
    State(b): State<Arc<B>>,
    Path((id, number)): Path<(String, String)>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let r = async {
        let (repo, _, n) =
            prelude(&*b, &id, &auth, &headers, Some(&number), Perm::ReadCodeScanning, FORBID_READ).await?;
        let rec = find_alert(&*b, &repo, n.unwrap_or_default()).await?;
        Ok(ok_json(&single_alert_body(&*b, &repo, &rec).await?))
    }
    .await;
    finish(&*b, r)
}

/// code-scanning/update-alert (repository_code_scanning.rb:13-91, 511-598).
/// Assignees are not ported.
pub async fn update<B: SecurityBackend>(
    State(b): State<Arc<B>>,
    Path((id, number)): Path<(String, String)>,
    auth: Authed,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let r = async {
        let (repo, c, n) =
            prelude(&*b, &id, &auth, &headers, Some(&number), Perm::WriteCodeScanning, FORBID_WRITE).await?;
        let n = n.unwrap_or_default();
        if repo.archived {
            return Err(ApiError::new(403, "Repository was archived so is read-only."));
        }
        let data = parse_object(&body)?;
        let state = opt_enum(&data, "state", &["open", "dismissed"])?;
        let reason = opt_string(&data, "dismissed_reason")?;
        let comment = opt_string(&data, "dismissed_comment")?;
        let create_request = match data.get("create_request") {
            None | Some(Value::Null) => false,
            Some(Value::Bool(v)) => *v,
            Some(_) => return Err(invalid_request("\"create_request\" must be a boolean.")),
        };
        let mut rec = find_alert(&*b, &repo, n).await?;
        if data.contains_key("state") {
            let now = b.clock().now_unix();
            let actor = c.user_id();
            if state.as_deref() == Some("dismissed") {
                let action = cs::validate_dismiss(
                    rec.alert.state,
                    reason.as_deref(),
                    comment.as_deref(),
                    repo.code_scanning.delegated_dismissal,
                    create_request,
                )
                .map_err(domain_error)?;
                match action {
                    DismissAction::Close { reason, comment } => {
                        rec.alert = b.engine().close_alert(repo.id, n, reason, actor, comment).await.map_err(unavailable)?;
                        rec.meta.dismissed_at = Some(now);
                        rec.meta.updated_at = now;
                        b.code_scanning().put_meta(repo.id, n, rec.meta.clone()).await.map_err(unavailable)?;
                    }
                    DismissAction::CreateRequest { reason, comment } => {
                        b.code_scanning().request_dismissal(repo.id, n, actor, reason, comment).await.map_err(|e| match e {
                            gitvault_security::SecurityError::Api(e) => domain_error(e),
                            _ => ApiError::new(400, "There was an issue creating the request. Please try again."),
                        })?;
                    }
                }
            } else {
                let pending = b.code_scanning().pending_request(repo.id, n).await.map_err(unavailable)?;
                cs::validate_reopen(rec.alert.state, reason.as_deref(), comment.as_deref(), pending).map_err(domain_error)?;
                rec.alert = b.engine().open_alert(repo.id, n, actor).await.map_err(unavailable)?;
                rec.meta.dismissed_at = None;
                rec.meta.updated_at = now;
                b.code_scanning().put_meta(repo.id, n, rec.meta.clone()).await.map_err(unavailable)?;
            }
        }
        Ok(ok_json(&single_alert_body(&*b, &repo, &rec).await?))
    }
    .await;
    finish(&*b, r)
}

/// code-scanning/list-alert-instances (repository_code_scanning.rb:212-244).
pub async fn instances<B: SecurityBackend>(
    State(b): State<Arc<B>>,
    Path((id, number)): Path<(String, String)>,
    RawQuery(raw): RawQuery,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let r = async {
        let (repo, _, n) =
            prelude(&*b, &id, &auth, &headers, Some(&number), Perm::ReadCodeScanning, FORBID_READ).await?;
        let pairs = query_pairs(raw.as_deref());
        if param_is_array(&pairs, "ref") {
            return Err(ApiError::new(400, "Only one `ref` parameter is allowed."));
        }
        let refs = ref_names(&pairs);
        let rec = find_alert(&*b, &repo, n.unwrap_or_default())
            .await
            .map_err(|e| if e.status.as_u16() == 404 { ApiError::new(404, "No alert found") } else { e })?;
        let rows: Vec<&AlertInstance> =
            rec.meta.instances.iter().filter(|i| refs.is_empty() || refs.contains(&i.ref_name)).collect();
        let (page, link) = paginate(
            rows,
            &pairs,
            api_url(&*b, &format!("/repositories/{}/code-scanning/alerts/{}/instances", repo.id, rec.alert.number)),
            raw.as_deref(),
        );
        // Instances do not expose the logical alert's resolution
        // (code_scanning_dependency.rb:49-52).
        let body: Vec<InstanceBody> = page.into_iter().map(|i| instance_body(i, false)).collect();
        Ok(with_link(ok_json(&body), link))
    }
    .await;
    finish(&*b, r)
}

/// code-scanning/list-recent-analyses (repository_code_scanning.rb:351-400).
pub async fn analyses<B: SecurityBackend>(
    State(b): State<Arc<B>>,
    Path(id): Path<String>,
    RawQuery(raw): RawQuery,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let r = async {
        let (repo, _, _) = prelude(&*b, &id, &auth, &headers, None, Perm::ReadCodeScanning, FORBID_READ).await?;
        let pairs = query_pairs(raw.as_deref());
        if param_is_array(&pairs, "ref") {
            return Err(ApiError::new(400, "Only one `ref` parameter is allowed."));
        }
        ensure_params(&pairs, false)?;
        let all = b.code_scanning().analyses(repo.id).await.map_err(unavailable)?;
        if all.is_empty() {
            return Err(ApiError::new(404, "no analysis found"));
        }
        let refs = ref_names(&pairs);
        let tool = param(&pairs, "tool_name").filter(|t| !t.is_empty());
        let guid = param(&pairs, "tool_guid").filter(|t| !t.is_empty());
        let sarif = param(&pairs, "sarif_id").filter(|t| !t.is_empty());
        let mut rows: Vec<Analysis> = all
            .into_iter()
            .filter(|a| {
                (refs.is_empty() || refs.contains(&a.ref_name))
                    && tool.is_none_or(|t| a.tool_name == t)
                    && guid.is_none_or(|g| a.tool_guid.as_deref() == Some(g))
                    && sarif.is_none_or(|s| a.sarif_id == s)
            })
            .collect();
        // Always by creation time (turboscan.rb:1150-1153).
        rows.sort_by_key(|a| (a.created_at, a.id));
        if !param(&pairs, "direction").is_some_and(|d| d.eq_ignore_ascii_case("asc")) {
            rows.reverse();
        }
        let (page, link) =
            paginate(rows, &pairs, api_url(&*b, &format!("/repositories/{}/code-scanning/analyses", repo.id)), raw.as_deref());
        let body: Vec<AnalysisBody> = page.iter().map(|a| analysis_body(&*b, &repo, a)).collect();
        Ok(with_link(ok_json(&body), link))
    }
    .await;
    finish(&*b, r)
}

/// code-scanning/get-analysis (repository_code_scanning.rb:248-299), JSON
/// form only (no SARIF media type).
pub async fn analysis<B: SecurityBackend>(
    State(b): State<Arc<B>>,
    Path((id, analysis)): Path<(String, String)>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let r = async {
        let (repo, _, _) = prelude(&*b, &id, &auth, &headers, None, Perm::ReadCodeScanning, FORBID_READ).await?;
        let aid = int_param(&analysis)?;
        if aid < 1 {
            return Err(ApiError::new(400, "analysis_id must be greater than zero"));
        }
        let a = b
            .code_scanning()
            .analyses(repo.id)
            .await
            .map_err(unavailable)?
            .into_iter()
            .find(|a| a.id == aid as u64)
            .ok_or_else(|| ApiError::new(404, format!("No analysis found for analysis ID {aid}")))?;
        Ok(ok_json(&analysis_body(&*b, &repo, &a)))
    }
    .await;
    finish(&*b, r)
}

/// code-scanning/list-alerts-for-org (organization_code_scanning.rb:9-96).
/// Page-number paging only; the engine's cursors are not ported.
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
        if !org.code_scanning_api_enabled {
            return Err(ApiError::not_found());
        }
        org_control_access(&*b, &p, &org, Perm::ListOrgCodeScanning).await?;
        let repos = visible_org_repos(&*b, &p, org.id, Perm::ReadCodeScanning).await?;
        let pairs = query_pairs(raw.as_deref());
        ensure_params(&pairs, true)?;
        let mut rows: Vec<(&SecurityRepo, CodeScanningRecord)> = Vec::new();
        for repo in &repos {
            if !repo.code_scanning.usable {
                continue;
            }
            for rec in records(&*b, repo).await? {
                rows.push((repo, rec));
            }
        }
        let ordered = filter_and_sort(rows, &pairs, |(_, r)| r);
        let (page, link) =
            paginate(ordered, &pairs, api_url(&*b, &format!("/organizations/{}/code-scanning/alerts", org.id)), raw.as_deref());
        let mut body = Vec::with_capacity(page.len());
        for (repo, rec) in &page {
            let mut a = alert_body(&*b, repo, rec).await?;
            a.repository = Some(repo_body(&*b, repo));
            body.push(a);
        }
        Ok(with_link(ok_json(&body), link))
    }
    .await;
    finish(&*b, r)
}

/// The organization's repositories a narrowing credential reaches
/// (`programmatic_actor_grant.repository_ids`); none is a 404
/// (organization_code_scanning.rb:28-37).
pub(crate) async fn visible_org_repos<B: SecurityBackend>(
    b: &B,
    p: &Principal,
    org: u64,
    perm: Perm,
) -> Result<Vec<SecurityRepo>> {
    let repos = b.directory().org_repos(org).await.map_err(|e| port_error(e, "Service unavailable"))?;
    let Some(g) = p.grant() else { return Ok(repos) };
    let reached: Vec<_> =
        repos.into_iter().filter(|r| b.authz().credential_permits(g, perm, Some(&r.repo_facts()))).collect();
    if reached.is_empty() {
        return Err(ApiError::not_found());
    }
    Ok(reached)
}
