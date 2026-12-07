//! Code scanning endpoints (app/api/repository_code_scanning.rb,
//! organization_code_scanning.rb), JSON from
//! app/api/serializer/code_scanning_dependency.rb, over the
//! `gitvault-code-scanning` engine. Uploads are in [`crate::code_scanning_sarifs`].
//!
//! Rule help, descriptions and messages come from uploaded SARIF: they are
//! returned as the raw strings they were uploaded as and never rendered.

use std::sync::Arc;

use axum::body::{Body, Bytes};
use axum::extract::{Path, RawQuery, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use serde_json::Value;

use gitvault_api::platform::clock::Clock;
use gitvault_api::response::ApiError;
use gitvault_api::shared::request::Authed;
use gitvault_code_scanning::archive::SarifArchive;
use gitvault_code_scanning::deletion::{AnalysisDeletion, AnalysisSets, DeleteError};
use gitvault_code_scanning::model::{Alert, AlertState, Analysis, DismissalRequest, Dismissal, Instance};
use gitvault_code_scanning::ports::{CodeScanningEnv, CodeScanningStore};
use gitvault_core::auth::Principal;
use gitvault_core::StorageError;
use gitvault_security::code_scanning::{self as cs, CodeScanningAlertState, DismissAction};

use crate::access::Perm;
use crate::common::*;
use crate::model::SecurityRepo;
use crate::ports::{SecurityAuthz, SecurityDirectory};
use crate::SecurityBackend;

/// `MAX_ALERT_NUMBER` / `MAX_PAGE` (code_scanning_helpers.rb:10,
/// repository_code_scanning.rb:11).
pub const MAX_ALERT_NUMBER: i64 = 4_294_967_295;
pub const MAX_PAGE: u64 = 4_294_967_295;

pub(crate) const UNAVAILABLE: &str = "Code scanning unavailable. Please try again later.";
const FORBID_READ: &str = "You are not authorized to read code scanning alerts.";
pub(crate) const FORBID_WRITE: &str = "You are not authorized to write code scanning alerts.";
const FORBID_DELETE: &str = "You are not authorized to delete analyses";
/// code_scanning_helpers.rb:7-9
const ADVANCED_SECURITY_DISABLED: &str = "Advanced Security must be enabled for this repository to use code scanning.";
const CODE_SECURITY_DISABLED: &str = "Code Security must be enabled for this repository to use code scanning.";
const REPOSITORY_DISABLED: &str =
    "Code scanning is not enabled for this repository. Please enable code scanning in the repository settings.";
/// The SARIF media type of `code-scanning/get-analysis`.
pub const SARIF_MEDIA_TYPE: &str = "application/sarif+json";

/// Engine storage failures: the area's 503.
pub(crate) struct Unavailable;

impl Unavailable {
    /// The 503 for a storage failure.
    ///
    /// # Parameters:
    /// - `_e`: the failure (logged by the adapter, never shown).
    ///
    /// # Returns
    /// `Code scanning unavailable. Please try again later.`
    pub(crate) fn from_storage(_e: StorageError) -> ApiError {
        ApiError::new(503, UNAVAILABLE)
    }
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

/// `code_scanning_analysis_deleted_hash` (code_scanning_dependency.rb:405-420).
#[derive(Serialize)]
struct DeletedBody {
    next_analysis_url: Option<String>,
    confirm_delete_url: Option<String>,
}

/// Serializes engine records.
pub(crate) struct CodeScanningJson<'a, B> {
    /// The backend (URLs, users).
    pub b: &'a B,
    /// The repository.
    pub repo: &'a SecurityRepo,
}

impl<B: SecurityBackend> CodeScanningJson<'_, B> {
    fn instance(i: &Instance, dismissed: bool) -> InstanceBody {
        InstanceBody {
            ref_name: i.set.ref_name.clone(),
            analysis_key: i.set.analysis_key.clone(),
            environment: i.set.environment.clone(),
            category: i.set.category.clone(),
            state: if dismissed { "dismissed" } else { i.state.api_str() },
            commit_sha: i.commit_sha.clone(),
            message: MessageBody { text: i.message.clone() },
            location: LocationBody {
                path: i.location.path.clone(),
                start_line: i.location.start_line,
                end_line: i.location.end_line,
                start_column: i.location.start_column,
                end_column: i.location.end_column,
            },
            classifications: i.classifications.clone(),
        }
    }

    /// The alert as seen on `ref_name` (its state, fix time and most recent
    /// instance there).
    async fn alert(&self, a: &Alert, ref_name: Option<&str>) -> Result<AlertBody> {
        let (b, repo) = (self.b, self.repo);
        let base = format!("/repos/{}/code-scanning/alerts/{}", repo.full_name(), a.number);
        let state = ref_name.and_then(|r| a.state_on(r));
        let dismissal = a.dismissal.as_ref();
        let mut assignees = Vec::new();
        for id in &a.assignees {
            if let Some(u) = user_body(b, Some(*id)).await? {
                assignees.push(u);
            }
        }
        Ok(AlertBody {
            number: a.number,
            created_at: time(a.created_at),
            updated_at: time(a.updated_at),
            url: api_url(b, &base),
            html_url: html_url(b, &format!("/{}/security/code-scanning/{}", repo.full_name(), a.number)),
            state: state.map(AlertState::as_str),
            fixed_at: ref_name.and_then(|r| opt_time(a.fixed_at_on(r))),
            dismissed_by: user_body(b, dismissal.map(|d| d.by)).await?,
            dismissed_at: opt_time(dismissal.map(|d| d.at)),
            dismissed_reason: dismissal.map(|d| d.reason.api_str()),
            dismissed_comment: dismissal.and_then(|d| d.comment.clone()).filter(|c| !c.is_empty()),
            rule: RuleBody {
                id: a.key.rule_id.clone(),
                severity: a.rule.severity.map_or("none", |s| s.as_str()).to_owned(),
                description: a.rule.description.clone(),
                name: a.rule.name.clone(),
                tags: a.rule.tags.clone(),
                full_description: a.rule.full_description.clone(),
                help: a.rule.help.clone(),
                help_uri: a.rule.help_uri.clone().filter(|u| !u.is_empty()),
                security_severity_level: a.rule.security_severity.map(|s| s.as_str().to_owned()),
            },
            tool: ToolBody { name: a.tool.name.clone(), guid: a.tool.guid.clone(), version: a.tool.version.clone() },
            most_recent_instance: a.most_recent_instance(ref_name).map(|i| Self::instance(i, dismissal.is_some())),
            instances_url: api_url(b, &format!("{base}/instances")),
            dismissal_approved_by: user_body(b, dismissal.and_then(|d| d.approved_by)).await?,
            assignees,
            repository: None,
        })
    }

    /// `code_scanning_alert_hash` (code_scanning_dependency.rb:22-42): the
    /// state on the default branch; off it an undismissed alert has none.
    async fn single_alert(&self, a: &Alert) -> Result<AlertBody> {
        self.alert(a, self.repo.default_ref.as_deref()).await
    }

    fn analysis(&self, a: &Analysis, deletable: bool) -> AnalysisBody {
        AnalysisBody {
            ref_name: a.set.ref_name.clone(),
            commit_sha: a.commit_sha.clone(),
            analysis_key: a.set.analysis_key.clone(),
            environment: a.set.environment.clone(),
            category: a.set.category.clone(),
            error: a.error.clone(),
            created_at: time(a.created_at),
            results_count: a.results_count,
            rules_count: a.rules_count,
            id: a.id,
            url: api_url(self.b, &format!("/repos/{}/code-scanning/analyses/{}", self.repo.full_name(), a.id)),
            sarif_id: a.sarif_id.clone(),
            tool: ToolBody { name: a.tool.name.clone(), guid: a.tool.guid.clone(), version: a.tool.version.clone() },
            deletable,
            warning: a.warning.clone(),
        }
    }
}

// ------------------------------------------------------------ request steps

/// The request steps shared by the code scanning endpoints.
pub(crate) struct CodeScanningRequest;

impl CodeScanningRequest {
    /// `ensure_code_scanning_enabled!` (code_scanning_helpers.rb:48-63).
    ///
    /// # Parameters:
    /// - `repo`: the repository.
    ///
    /// # Errors
    /// 403 with the reason code scanning is off.
    pub(crate) fn ensure_enabled(repo: &SecurityRepo) -> Result<()> {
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

    /// find_repo!, `ensure_read_access_and_code_scanning_enabled!`.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `id`: the repository id from the path.
    /// - `auth`: the authorization header.
    /// - `headers`: the request headers.
    ///
    /// # Returns
    /// The repository and the caller.
    ///
    /// # Errors
    /// 401, 404, 403 as legacy.
    pub(crate) async fn open<B: SecurityBackend>(
        b: &B,
        id: &str,
        auth: &Authed,
        headers: &HeaderMap,
    ) -> Result<(SecurityRepo, RepoCaller)> {
        let p = authenticate(b, auth, headers)?;
        let repo = find_repo(b, id).await?;
        let c = repo_caller(b, p, &repo).await?;
        ensure_read_repo(b, &c, &repo)?;
        Self::ensure_enabled(&repo)?;
        Ok((repo, c))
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

    /// `ensure_positive_analysis_id!` (repository_code_scanning.rb:452-454).
    fn analysis_id(raw: &str) -> Result<u64> {
        let n = int_param(raw)?;
        if n < 1 {
            return Err(ApiError::new(400, "analysis_id must be greater than zero"));
        }
        Ok(n as u64)
    }

    /// [`Self::open`], then an optional alert number, then the ability
    /// with its forbid message.
    async fn prelude<B: SecurityBackend>(
        b: &B,
        id: &str,
        auth: &Authed,
        headers: &HeaderMap,
        number: Option<&str>,
        perm: Perm,
        forbid: &str,
    ) -> Result<(SecurityRepo, RepoCaller, Option<u64>)> {
        let (repo, c) = Self::open(b, id, auth, headers).await?;
        let n = number.map(Self::alert_number).transpose()?;
        control_access_forbid(b, &c, &repo, perm, forbid)?;
        Ok((repo, c, n))
    }

    async fn find_alert<B: SecurityBackend>(b: &B, repo: &SecurityRepo, number: u64) -> Result<Alert> {
        b.code_scanning()
            .store()
            .alert(repo.id, number)
            .await
            .map_err(Unavailable::from_storage)?
            .ok_or_else(|| ApiError::new(404, format!("No alert found for alert number {number}")))
    }

    async fn alerts<B: SecurityBackend>(b: &B, repo: &SecurityRepo) -> Result<Vec<Alert>> {
        b.code_scanning().store().alerts(repo.id).await.map_err(Unavailable::from_storage)
    }

    async fn analyses<B: SecurityBackend>(b: &B, repo: &SecurityRepo) -> Result<Vec<Analysis>> {
        b.code_scanning().store().analyses(repo.id).await.map_err(Unavailable::from_storage)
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
    fn ref_name(pairs: &[(String, String)]) -> Option<String> {
        if let Some(r) = param(pairs, "ref").filter(|r| !r.is_empty()) {
            return Some(if r.starts_with("refs/") { r.to_owned() } else { format!("refs/heads/{r}") });
        }
        param(pairs, "pr").filter(|r| !r.is_empty()).map(|pr| format!("refs/pull/{pr}/merge"))
    }
}

/// The alert filters and ordering of the list endpoints.
struct AlertQuery<'a> {
    pairs: &'a [(String, String)],
}

impl AlertQuery<'_> {
    /// `to_alert_state_filter` (turboscan.rb:1125-1139): `closed` is
    /// dismissed or fixed; unknown states mean all.
    fn state_matches(&self, state: Option<AlertState>) -> bool {
        match param(self.pairs, "state") {
            Some("open") => state == Some(AlertState::Open),
            Some("dismissed") => state == Some(AlertState::Dismissed),
            Some("fixed") => state == Some(AlertState::Fixed),
            Some("closed") => matches!(state, Some(AlertState::Dismissed | AlertState::Fixed)),
            _ => true,
        }
    }

    /// `to_severity`: rule severities and security severity levels; anything
    /// else is no filter (turboscan.rb:1168-1174).
    fn severity_matches(&self, a: &Alert) -> bool {
        let Some(sev) = param(self.pairs, "severity").map(str::to_lowercase) else { return true };
        let known = ["critical", "high", "medium", "low", "warning", "note", "error"];
        if !known.contains(&sev.as_str()) {
            return true;
        }
        a.rule.severity.is_some_and(|s| s.as_str() == sev) || a.rule.security_severity.is_some_and(|s| s.as_str() == sev)
    }

    fn apply<T>(&self, mut rows: Vec<T>, view: impl Fn(&T) -> (&Alert, Option<AlertState>)) -> Vec<T> {
        let tool = param(self.pairs, "tool_name").filter(|t| !t.is_empty());
        let guid = param(self.pairs, "tool_guid").filter(|t| !t.is_empty());
        rows.retain(|t| {
            let (a, state) = view(t);
            self.state_matches(state)
                && tool.is_none_or(|t| a.tool.name == t)
                && guid.is_none_or(|g| a.tool.guid.as_deref() == Some(g))
                && self.severity_matches(a)
        });
        let updated = param(self.pairs, "sort").is_some_and(|s| s.eq_ignore_ascii_case("updated"));
        let asc = param(self.pairs, "direction").is_some_and(|d| d.eq_ignore_ascii_case("asc"));
        rows.sort_by_key(|t| {
            let (a, _) = view(t);
            (if updated { a.updated_at } else { a.created_at }, a.number)
        });
        if !asc {
            rows.reverse();
        }
        rows
    }
}

/// The lifecycle state the dismissal rules check.
struct LifecycleState;

impl LifecycleState {
    /// Dismissed while dismissed; otherwise open when any configuration
    /// reports it, else fixed.
    fn of(a: &Alert) -> CodeScanningAlertState {
        if a.dismissal.is_some() {
            CodeScanningAlertState::Dismissed
        } else if a.instances.iter().any(|i| i.state == gitvault_code_scanning::model::InstanceState::Open) {
            CodeScanningAlertState::Open
        } else {
            CodeScanningAlertState::Fixed
        }
    }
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
        let (repo, _, _) =
            CodeScanningRequest::prelude(&*b, &id, &auth, &headers, None, Perm::ReadCodeScanning, FORBID_READ).await?;
        let pairs = query_pairs(raw.as_deref());
        CodeScanningRequest::ensure_params(&pairs, true)?;
        if param_is_array(&pairs, "ref") {
            return Err(ApiError::new(400, "Only one `ref` parameter is allowed."));
        }
        let ref_name = match CodeScanningRequest::ref_name(&pairs) {
            Some(r) => r,
            None => repo.default_ref.clone().ok_or_else(|| ApiError::new(404, "no default branch found"))?,
        };
        if CodeScanningRequest::analyses(&*b, &repo).await?.is_empty() {
            return Err(ApiError::new(404, "no analysis found"));
        }
        let page = param(&pairs, "page").and_then(|p| p.trim().parse::<u64>().ok()).unwrap_or(1);
        if page > MAX_PAGE {
            return Err(ApiError::new(400, "Requested page exceeds maximum allowed range."));
        }
        let mut rows = CodeScanningRequest::alerts(&*b, &repo).await?;
        rows.retain(|a| a.instances_on(&ref_name).next().is_some());
        let rows = AlertQuery { pairs: &pairs }.apply(rows, |a| (a, a.state_on(&ref_name)));
        let (page, link) =
            paginate(rows, &pairs, api_url(&*b, &format!("/repositories/{}/code-scanning/alerts", repo.id)), raw.as_deref());
        let json = CodeScanningJson { b: &*b, repo: &repo };
        let mut body = Vec::with_capacity(page.len());
        for a in &page {
            body.push(json.alert(a, Some(&ref_name)).await?);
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
            CodeScanningRequest::prelude(&*b, &id, &auth, &headers, Some(&number), Perm::ReadCodeScanning, FORBID_READ)
                .await?;
        let alert = CodeScanningRequest::find_alert(&*b, &repo, n.unwrap_or_default()).await?;
        Ok(ok_json(&CodeScanningJson { b: &*b, repo: &repo }.single_alert(&alert).await?))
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
            CodeScanningRequest::prelude(&*b, &id, &auth, &headers, Some(&number), Perm::WriteCodeScanning, FORBID_WRITE)
                .await?;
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
        let mut alert = CodeScanningRequest::find_alert(&*b, &repo, n).await?;
        let store = b.code_scanning().store();
        if data.contains_key("state") {
            let now = b.clock().now_unix();
            let actor = c.user_id();
            let current = LifecycleState::of(&alert);
            if state.as_deref() == Some("dismissed") {
                let action = cs::validate_dismiss(
                    current,
                    reason.as_deref(),
                    comment.as_deref(),
                    repo.code_scanning.delegated_dismissal,
                    create_request,
                )
                .map_err(domain_error)?;
                match action {
                    DismissAction::Close { reason, comment } => {
                        alert.dismissal = Some(Dismissal { reason, comment, by: actor, at: now, approved_by: None });
                        alert.updated_at = now;
                        store.save_alert(&alert).await.map_err(Unavailable::from_storage)?;
                    }
                    DismissAction::CreateRequest { reason, comment } => {
                        let request = DismissalRequest { repo: repo.id, number: n, requester: actor, reason, comment };
                        let created = store.request_dismissal(request).await.map_err(|_| {
                            ApiError::new(400, "There was an issue creating the request. Please try again.")
                        })?;
                        if !created {
                            return Err(domain_error(cs::pending_request_exists()));
                        }
                    }
                }
            } else {
                let pending = store.pending_request(repo.id, n).await.map_err(Unavailable::from_storage)?;
                cs::validate_reopen(current, reason.as_deref(), comment.as_deref(), pending).map_err(domain_error)?;
                alert.dismissal = None;
                alert.updated_at = now;
                store.save_alert(&alert).await.map_err(Unavailable::from_storage)?;
            }
        }
        Ok(ok_json(&CodeScanningJson { b: &*b, repo: &repo }.single_alert(&alert).await?))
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
            CodeScanningRequest::prelude(&*b, &id, &auth, &headers, Some(&number), Perm::ReadCodeScanning, FORBID_READ)
                .await?;
        let pairs = query_pairs(raw.as_deref());
        if param_is_array(&pairs, "ref") {
            return Err(ApiError::new(400, "Only one `ref` parameter is allowed."));
        }
        let ref_name = CodeScanningRequest::ref_name(&pairs);
        let alert = CodeScanningRequest::find_alert(&*b, &repo, n.unwrap_or_default())
            .await
            .map_err(|e| if e.status.as_u16() == 404 { ApiError::new(404, "No alert found") } else { e })?;
        let mut rows: Vec<&Instance> =
            alert.instances.iter().filter(|i| ref_name.as_ref().is_none_or(|r| &i.set.ref_name == r)).collect();
        rows.sort_by_key(|i| std::cmp::Reverse((i.seen_at, i.analysis_id)));
        let (page, link) = paginate(
            rows,
            &pairs,
            api_url(&*b, &format!("/repositories/{}/code-scanning/alerts/{}/instances", repo.id, alert.number)),
            raw.as_deref(),
        );
        // Instances do not expose the logical alert's resolution
        // (code_scanning_dependency.rb:49-52).
        let body: Vec<InstanceBody> = page.into_iter().map(|i| CodeScanningJson::<B>::instance(i, false)).collect();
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
        let (repo, _, _) =
            CodeScanningRequest::prelude(&*b, &id, &auth, &headers, None, Perm::ReadCodeScanning, FORBID_READ).await?;
        let pairs = query_pairs(raw.as_deref());
        if param_is_array(&pairs, "ref") {
            return Err(ApiError::new(400, "Only one `ref` parameter is allowed."));
        }
        CodeScanningRequest::ensure_params(&pairs, false)?;
        let all = CodeScanningRequest::analyses(&*b, &repo).await?;
        if all.is_empty() {
            return Err(ApiError::new(404, "no analysis found"));
        }
        let deletable = AnalysisSets::deletable(&all);
        let ref_name = CodeScanningRequest::ref_name(&pairs);
        let tool = param(&pairs, "tool_name").filter(|t| !t.is_empty());
        let guid = param(&pairs, "tool_guid").filter(|t| !t.is_empty());
        let sarif = param(&pairs, "sarif_id").filter(|t| !t.is_empty());
        let mut rows: Vec<Analysis> = all
            .into_iter()
            .filter(|a| {
                ref_name.as_ref().is_none_or(|r| &a.set.ref_name == r)
                    && tool.is_none_or(|t| a.tool.name == t)
                    && guid.is_none_or(|g| a.tool.guid.as_deref() == Some(g))
                    && sarif.is_none_or(|s| a.sarif_id == s)
            })
            .collect();
        // Always by creation time (turboscan.rb:1150-1153).
        rows.sort_by_key(|a| a.order_key());
        if !param(&pairs, "direction").is_some_and(|d| d.eq_ignore_ascii_case("asc")) {
            rows.reverse();
        }
        let (page, link) =
            paginate(rows, &pairs, api_url(&*b, &format!("/repositories/{}/code-scanning/analyses", repo.id)), raw.as_deref());
        let json = CodeScanningJson { b: &*b, repo: &repo };
        let body: Vec<AnalysisBody> = page.iter().map(|a| json.analysis(a, deletable.contains(&a.id))).collect();
        Ok(with_link(ok_json(&body), link))
    }
    .await;
    finish(&*b, r)
}

/// code-scanning/get-analysis (repository_code_scanning.rb:248-299): JSON,
/// or the analysis's SARIF when `Accept` asks for `application/sarif+json`.
pub async fn analysis<B: SecurityBackend>(
    State(b): State<Arc<B>>,
    Path((id, analysis)): Path<(String, String)>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let r = async {
        let (repo, _, _) =
            CodeScanningRequest::prelude(&*b, &id, &auth, &headers, None, Perm::ReadCodeScanning, FORBID_READ).await?;
        let aid = CodeScanningRequest::analysis_id(&analysis)?;
        let all = CodeScanningRequest::analyses(&*b, &repo).await?;
        let not_found = || ApiError::new(404, format!("No analysis found for analysis ID {aid}"));
        let a = all.iter().find(|a| a.id == aid).ok_or_else(not_found)?;
        let wants_sarif = headers
            .get_all(header::ACCEPT)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .any(|v| v.split(',').any(|t| t.trim().split(';').next() == Some(SARIF_MEDIA_TYPE)));
        if wants_sarif {
            let env = b.code_scanning();
            let limits = env.limits();
            let store = env.store();
            let upload = store.upload(repo.id, &a.sarif_id).await.map_err(Unavailable::from_storage)?.ok_or_else(not_found)?;
            let archive = SarifArchive { blobs: env.blobs(), max_bytes: limits.max_gzip_bytes };
            let doc = archive
                .analysis_document(&upload.blob_oid, &a.run_indices, limits)
                .await
                .map_err(Unavailable::from_storage)?
                .ok_or_else(not_found)?;
            let mut res = (StatusCode::OK, Body::from(doc)).into_response();
            res.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static(SARIF_MEDIA_TYPE));
            return Ok(res);
        }
        let deletable = AnalysisSets::deletable(&all).contains(&a.id);
        Ok(ok_json(&CodeScanningJson { b: &*b, repo: &repo }.analysis(a, deletable)))
    }
    .await;
    finish(&*b, r)
}

/// code-scanning/delete-analysis (repository_code_scanning.rb:301-349).
pub async fn delete_analysis<B: SecurityBackend>(
    State(b): State<Arc<B>>,
    Path((id, analysis)): Path<(String, String)>,
    RawQuery(raw): RawQuery,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let r = async {
        let (repo, c) = CodeScanningRequest::open(&*b, &id, &auth, &headers).await?;
        let aid = CodeScanningRequest::analysis_id(&analysis)?;
        control_access_forbid(&*b, &c, &repo, Perm::DeleteCodeScanningAnalysis, FORBID_DELETE)?;
        let pairs = query_pairs(raw.as_deref());
        let confirm = pairs.iter().any(|(k, _)| k == "confirm_delete");
        let deletion = AnalysisDeletion { store: b.code_scanning().store() };
        let next = deletion.delete(repo.id, aid, confirm, b.clock().now_unix()).await.map_err(|e| match e {
            DeleteError::NotFound(id) => ApiError::new(404, format!("No analysis found for analysis ID {id}")),
            DeleteError::Refused(m) => ApiError::new(400, m),
            DeleteError::Storage(e) => Unavailable::from_storage(e),
        })?;
        let body = match next {
            Some(n) => {
                let url = api_url(&*b, &format!("/repos/{}/code-scanning/analyses/{n}", repo.full_name()));
                DeletedBody { confirm_delete_url: Some(format!("{url}?confirm_delete")), next_analysis_url: Some(url) }
            }
            None => DeletedBody { next_analysis_url: None, confirm_delete_url: None },
        };
        Ok(ok_json(&body))
    }
    .await;
    finish(&*b, r)
}

/// code-scanning/list-alerts-for-org (organization_code_scanning.rb:9-96):
/// alerts on each repository's default branch. Page-number paging only.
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
        CodeScanningRequest::ensure_params(&pairs, true)?;
        let mut rows: Vec<(&SecurityRepo, Alert)> = Vec::new();
        for repo in &repos {
            let Some(default) = repo.default_ref.as_deref() else { continue };
            if !repo.code_scanning.usable {
                continue;
            }
            for a in CodeScanningRequest::alerts(&*b, repo).await? {
                if a.instances_on(default).next().is_some() {
                    rows.push((repo, a));
                }
            }
        }
        let ordered = AlertQuery { pairs: &pairs }
            .apply(rows, |(repo, a)| (a, repo.default_ref.as_deref().and_then(|r| a.state_on(r))));
        let (page, link) =
            paginate(ordered, &pairs, api_url(&*b, &format!("/organizations/{}/code-scanning/alerts", org.id)), raw.as_deref());
        let mut body = Vec::with_capacity(page.len());
        for (repo, a) in &page {
            let mut json = CodeScanningJson { b: &*b, repo }.single_alert(a).await?;
            json.repository = Some(repo_body(&*b, repo));
            body.push(json);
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
