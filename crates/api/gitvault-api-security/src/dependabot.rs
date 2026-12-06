//! Dependabot alert endpoints (app/api/repository_dependabot_alerts.rb,
//! organization_dependabot_alerts.rb, app/api/app/dependabot_alerts_helpers.rb),
//! JSON from app/api/serializer/dependabot_alerts_dependency.rb.

use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, RawQuery, State};
use axum::http::HeaderMap;
use axum::response::Response;
use serde::Serialize;

use gitvault_api::platform::clock::Clock;
use gitvault_api::platform::pagination::LinkCollection;
use gitvault_api::response::ApiError;
use gitvault_api::shared::request::Authed;
use gitvault_security::dependabot::{self as dep, AlertState, DismissReason, StateChangeReason, StateChangeRequest};
use gitvault_security::severity::AdvisorySeverity;
use gitvault_security::SecurityError;

use crate::access::Perm;
use crate::code_scanning::visible_org_repos;
use crate::common::*;
use crate::model::{DependabotRecord, SecurityRepo};
use crate::ports::{DependabotStore, SecurityAuthz};
use crate::SecurityBackend;

/// repository_dependabot_alerts.rb:8
const FORBIDDEN_MESSAGE: &str = "You are not authorized to perform this operation.";
/// dependabot_alerts_helpers.rb:11-14
const REPO_ARCHIVED_MESSAGE: &str = "Dependabot alerts are not available for archived repositories.";
const REPO_DISABLED_MESSAGE: &str = "Dependabot alerts are disabled for this repository.";
/// `DependabotAlertsEsQuery::MAX_PAGE_SIZE`.
const MAX_PAGE_SIZE: i64 = 100;
const DEFAULT_PAGE_SIZE: i64 = 30;

fn store_error(e: SecurityError) -> ApiError {
    port_error(e, "Service unavailable")
}

// ------------------------------------------------------------ JSON

#[derive(Serialize)]
struct PackageBody {
    ecosystem: String,
    name: String,
}

/// `dependabot_alert_dependency_hash` (dependabot_alerts_dependency.rb:145-157).
#[derive(Serialize)]
struct DependencyBody {
    package: PackageBody,
    manifest_path: Option<String>,
    scope: Option<String>,
    relationship: Option<String>,
}

/// `security_advisory_hash` (reduced).
#[derive(Serialize)]
struct AdvisoryBody {
    ghsa_id: String,
    cve_id: Option<String>,
    summary: String,
    severity: &'static str,
}

#[derive(Serialize)]
struct PatchedBody {
    identifier: String,
}

/// `security_vulnerability_hash`.
#[derive(Serialize)]
struct VulnerabilityBody {
    package: PackageBody,
    severity: &'static str,
    vulnerable_version_range: Option<String>,
    first_patched_version: Option<PatchedBody>,
}

/// `dependabot_alert_hash` + `dependabot_alert_metadata_hash`
/// (dependabot_alerts_dependency.rb:51-108, 159-200).
#[derive(Serialize)]
struct AlertBody {
    number: u64,
    state: &'static str,
    dependency: DependencyBody,
    security_advisory: AdvisoryBody,
    security_vulnerability: VulnerabilityBody,
    url: String,
    html_url: String,
    created_at: String,
    updated_at: String,
    dismissal_request: Option<()>,
    assignees: Vec<UserBody>,
    dismissed_at: Option<String>,
    dismissed_by: Option<UserBody>,
    dismissed_reason: Option<&'static str>,
    dismissed_comment: Option<String>,
    fixed_at: Option<String>,
    auto_dismissed_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    repository: Option<RepoBody>,
}

/// `use_medium_severity`, `use_unknown_severity`.
fn severity_str(s: Option<AdvisorySeverity>) -> &'static str {
    match s {
        None => "unknown",
        Some(AdvisorySeverity::Moderate) => "medium",
        Some(s) => s.as_str(),
    }
}

fn package(r: &DependabotRecord) -> PackageBody {
    PackageBody { ecosystem: r.ecosystem.to_lowercase(), name: r.package.clone() }
}

async fn alert_body<B: SecurityBackend>(b: &B, repo: &SecurityRepo, r: &DependabotRecord) -> Result<AlertBody> {
    let a = &r.alert;
    let nwo = repo.full_name();
    let severity = severity_str(a.severity);
    let changed = time(r.updated_at);
    let (dismissed_at, dismissed_by, dismissed_reason, dismissed_comment, fixed_at, auto_dismissed_at) = match a.state {
        AlertState::Dismissed => (
            Some(changed.clone()),
            user_body(b, a.last_state_change_actor).await?,
            match a.last_state_change_reason {
                Some(StateChangeReason::Dismissed(r)) => Some(r.as_str()),
                _ => None,
            },
            a.comment.clone().filter(|c| !c.is_empty()),
            None,
            None,
        ),
        AlertState::AutoDismissed => (None, None, None, None, None, Some(changed.clone())),
        AlertState::Fixed => (None, None, None, None, Some(changed.clone()), None),
        _ => (None, None, None, None, None, None),
    };
    Ok(AlertBody {
        number: a.number,
        state: a.state.as_str(),
        dependency: DependencyBody {
            package: package(r),
            manifest_path: r.manifest_path.clone().filter(|s| !s.is_empty()),
            scope: r.scope.clone().filter(|s| !s.is_empty()),
            relationship: r.relationship.clone().filter(|s| !s.is_empty()),
        },
        security_advisory: AdvisoryBody {
            ghsa_id: r.ghsa_id.clone(),
            cve_id: r.cve_id.clone(),
            summary: r.summary.clone(),
            severity,
        },
        security_vulnerability: VulnerabilityBody {
            package: package(r),
            severity,
            vulnerable_version_range: r.vulnerable_version_range.clone(),
            first_patched_version: r.first_patched_version.clone().map(|identifier| PatchedBody { identifier }),
        },
        url: api_url(b, &format!("/repos/{nwo}/dependabot/alerts/{}", a.number)),
        html_url: html_url(b, &format!("/{nwo}/security/dependabot/{}", a.number)),
        created_at: time(r.created_at),
        updated_at: changed,
        dismissal_request: None,
        assignees: Vec::new(),
        dismissed_at,
        dismissed_by,
        dismissed_reason,
        dismissed_comment,
        fixed_at,
        auto_dismissed_at,
        repository: None,
    })
}

// ------------------------------------------------------------ request steps

/// `ensure_repo_access_and_dependabot_alerts_enabled!`
/// (dependabot_alerts_helpers.rb:18-42) and the endpoint's ability.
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
    if !c.actor.site_admin {
        ensure_read_repo(b, &c, &repo)?;
    }
    if repo.archived {
        return Err(ApiError::new(403, REPO_ARCHIVED_MESSAGE));
    }
    if !repo.settings.vulnerability_alerts {
        return Err(ApiError::new(403, REPO_DISABLED_MESSAGE));
    }
    control_access_forbid(b, &c, &repo, perm, FORBIDDEN_MESSAGE)?;
    Ok((repo, c))
}

/// `find_alert!` (dependabot_alerts_helpers.rb:55-66).
async fn find_alert<B: SecurityBackend>(b: &B, repo: &SecurityRepo, raw: &str) -> Result<DependabotRecord> {
    let n = int_param(raw)?;
    let r = b
        .dependabot()
        .alerts(repo.id)
        .await
        .map_err(store_error)?
        .into_iter()
        .find(|r| r.alert.number as i64 == n)
        .ok_or_else(|| ApiError::new(404, format!("No alert found for alert number {n}")))?;
    if r.withdrawn() {
        return Err(ApiError::new(404, format!("Alert number {n} has been withdrawn")));
    }
    Ok(r)
}

fn csv<'a>(pairs: &'a [(String, String)], key: &str) -> Option<Vec<&'a str>> {
    param(pairs, key).filter(|v| !v.is_empty()).map(|v| v.split(',').map(str::trim).collect())
}

/// Filters, order and cursor paging of `alerts_for_repository` /
/// `alerts_for_organization`. The cursor is the last alert's position key.
fn select<T>(
    mut rows: Vec<T>,
    pairs: &[(String, String)],
    rec: impl Fn(&T) -> &DependabotRecord,
    url: String,
    raw: Option<&str>,
) -> Result<(Vec<T>, Option<axum::http::HeaderValue>)> {
    let has = |k: &str| pairs.iter().any(|(pk, _)| pk == k);
    // `ensure_non_conflicting_cursor_params!` (dependabot_alerts_helpers.rb:44-48).
    if has("after") && has("before") {
        return Err(ApiError::new(400, "Please do not provide both 'before' and 'after' parameters."));
    }
    let per_page = match param(pairs, "per_page").filter(|p| !p.is_empty()) {
        None => DEFAULT_PAGE_SIZE,
        Some(p) => p.trim().parse::<i64>().unwrap_or(0),
    };
    if !(0..=MAX_PAGE_SIZE).contains(&per_page) {
        return Err(ApiError::new(400, format!(":per_page must be between 0 and {MAX_PAGE_SIZE}")));
    }
    let states = csv(pairs, "state");
    let severities = csv(pairs, "severity");
    let ecosystems = csv(pairs, "ecosystem");
    let packages = csv(pairs, "package");
    let manifests = csv(pairs, "manifest");
    let scope = param(pairs, "scope").filter(|s| !s.is_empty());
    rows.retain(|t| {
        let r = rec(t);
        !r.withdrawn()
            && states.as_ref().is_none_or(|s| s.contains(&r.alert.state.as_str()))
            && severities.as_ref().is_none_or(|s| s.contains(&severity_str(r.alert.severity)))
            && ecosystems.as_ref().is_none_or(|s| s.iter().any(|e| e.eq_ignore_ascii_case(&r.ecosystem)))
            && packages.as_ref().is_none_or(|s| s.contains(&r.package.as_str()))
            && manifests.as_ref().is_none_or(|s| r.manifest_path.as_deref().is_some_and(|m| s.contains(&m)))
            && scope.is_none_or(|s| r.scope.as_deref() == Some(s))
    });
    let updated = param(pairs, "sort") == Some("updated");
    let asc = param(pairs, "direction") == Some("asc");
    let key = |r: &DependabotRecord| (if updated { r.updated_at } else { r.created_at }, r.repo.get(), r.alert.number);
    rows.sort_by_key(|t| key(rec(t)));
    if !asc {
        rows.reverse();
    }
    let cursor = |r: &DependabotRecord| {
        let (t, repo, n) = key(r);
        format!("{t}_{repo}_{n}")
    };
    let start = match param(pairs, "after").filter(|a| !a.is_empty()) {
        Some(after) => match rows.iter().position(|t| cursor(rec(t)) == after) {
            Some(i) => i + 1,
            None => return Err(ApiError::new(400, "Invalid cursor.")),
        },
        None => 0,
    };
    let more = rows.len() > start + per_page as usize;
    let page: Vec<T> = rows.into_iter().skip(start).take(per_page as usize).collect();
    let mut links = LinkCollection::new(url, raw);
    if more {
        if let Some(last) = page.last() {
            links.add_current("after", &cursor(rec(last)), "next");
        }
    }
    Ok((page, links.to_header()))
}

// ------------------------------------------------------------ handlers

/// dependabot/list-alerts-for-repo (repository_dependabot_alerts.rb:122-145).
pub async fn list<B: SecurityBackend>(
    State(b): State<Arc<B>>,
    Path(id): Path<String>,
    RawQuery(raw): RawQuery,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let r = async {
        let (repo, _) = prelude(&*b, &id, &auth, &headers, Perm::ReadDependabot).await?;
        let pairs = query_pairs(raw.as_deref());
        let rows = b.dependabot().alerts(repo.id).await.map_err(store_error)?;
        let (page, link) = select(
            rows,
            &pairs,
            |r| r,
            api_url(&*b, &format!("/repositories/{}/dependabot/alerts", repo.id)),
            raw.as_deref(),
        )?;
        let mut body = Vec::with_capacity(page.len());
        for r in &page {
            body.push(alert_body(&*b, &repo, r).await?);
        }
        Ok(with_link(ok_json(&body), link))
    }
    .await;
    finish(&*b, r)
}

/// dependabot/get-alert (repository_dependabot_alerts.rb:58-72).
pub async fn get_alert<B: SecurityBackend>(
    State(b): State<Arc<B>>,
    Path((id, number)): Path<(String, String)>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let r = async {
        let (repo, _) = prelude(&*b, &id, &auth, &headers, Perm::ReadDependabot).await?;
        let rec = find_alert(&*b, &repo, &number).await?;
        Ok(ok_json(&alert_body(&*b, &repo, &rec).await?))
    }
    .await;
    finish(&*b, r)
}

/// dependabot/update-alert (repository_dependabot_alerts.rb:77-120,
/// dependabot_alerts_helpers.rb:68-105). Assignees are not ported.
pub async fn update<B: SecurityBackend>(
    State(b): State<Arc<B>>,
    Path((id, number)): Path<(String, String)>,
    auth: Authed,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let r = async {
        let (repo, c) = prelude(&*b, &id, &auth, &headers, Perm::WriteDependabot).await?;
        let mut rec = find_alert(&*b, &repo, &number).await?;
        let data = parse_object(&body)?;
        let reasons: Vec<&str> = DismissReason::ALL.iter().map(|r| r.as_str()).collect();
        let state = opt_enum(&data, "state", &["dismissed", "open"])?;
        let req = StateChangeRequest {
            state: state.clone().unwrap_or_default(),
            dismissed_reason: opt_enum(&data, "dismissed_reason", &reasons)?,
            dismissed_comment: opt_string(&data, "dismissed_comment")?,
        };
        if data.contains_key("state") {
            let delegated = req.state == "dismissed"
                && rec.alert.state == AlertState::Open
                && req.dismissed_reason.is_some()
                && b.authz().dependabot_requires_dismissal_request(c.user_id(), &repo).await.map_err(store_error)?;
            dep::validate_state_change(&rec.alert, &req, delegated).map_err(domain_error)?;
            if req.state == "dismissed" {
                // `normalize_comment` (dependabot_alerts_helpers.rb:50-53).
                let comment = req
                    .dismissed_comment
                    .as_deref()
                    .filter(|c| !c.is_empty())
                    .map(|c| c.replace("\r\n", "\n").replace('\r', "\n"));
                let reason = req.dismissed_reason.as_deref().unwrap_or_default();
                rec.alert.dismiss(reason, c.user_id(), comment).map_err(|e| port_error(e, "Service unavailable"))?;
            } else {
                rec.alert.reopen(c.user_id());
            }
            rec.updated_at = b.clock().now_unix();
            b.dependabot().save(rec.clone()).await.map_err(store_error)?;
        }
        Ok(ok_json(&alert_body(&*b, &repo, &rec).await?))
    }
    .await;
    finish(&*b, r)
}

/// dependabot/list-alerts-for-org (organization_dependabot_alerts.rb:8-29).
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
        org_control_access(&*b, &p, &org, Perm::ListOrgDependabot).await?;
        let pairs = query_pairs(raw.as_deref());
        let repos = visible_org_repos(&*b, &p, org.id, Perm::ReadDependabot).await?;
        let mut rows: Vec<(&SecurityRepo, DependabotRecord)> = Vec::new();
        for repo in repos.iter().filter(|r| r.settings.vulnerability_alerts && !r.archived) {
            for rec in b.dependabot().alerts(repo.id).await.map_err(store_error)? {
                rows.push((repo, rec));
            }
        }
        let (page, link) = select(
            rows,
            &pairs,
            |(_, r)| r,
            api_url(&*b, &format!("/organizations/{}/dependabot/alerts", org.id)),
            raw.as_deref(),
        )?;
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
