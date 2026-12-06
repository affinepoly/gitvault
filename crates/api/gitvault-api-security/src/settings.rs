//! Repository security settings: vulnerability alerts
//! (app/api/repository_vulnerability_alerts.rb), automated security fixes
//! (app/api/repository_automated_security_fixes.rb) and private
//! vulnerability reporting (app/api/repository_advisories.rb:112-168).
//! The instance-level switches (`enabled_for_instance?`,
//! `GitVault.dependabot_enabled?`) are always on here.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::response::Response;
use serde::Serialize;

use gitvault_api::response::ApiError;
use gitvault_api::shared::request::Authed;

use crate::access::Perm;
use crate::common::*;
use crate::model::{RepoSettings, SecurityRepo};
use crate::ports::SecurityDirectory;
use crate::SecurityBackend;

const PVR_NOT_PUBLIC: &str = "Repository must be public and not archived";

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
    Ok((repo, c))
}

/// Applies a change; a refusal is 422 with the service's message.
async fn apply<B: SecurityBackend>(
    b: &B,
    repo: &SecurityRepo,
    c: &RepoCaller,
    f: impl FnOnce(&mut RepoSettings),
) -> Result<RepoSettings> {
    let mut s = repo.settings.clone();
    f(&mut s);
    match b.directory().update_settings(repo.id, s.clone(), c.user_id()).await {
        Ok(Ok(())) => Ok(s),
        Ok(Err(message)) => Err(ApiError::new(422, message)),
        Err(e) => Err(port_error(e, "Service unavailable")),
    }
}

// ------------------------------------------------------------ vulnerability alerts

/// repos/check-vulnerability-alerts (repository_vulnerability_alerts.rb:8-24).
pub async fn check_vulnerability_alerts<B: SecurityBackend>(
    State(b): State<Arc<B>>,
    Path(id): Path<String>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let r = async {
        let (repo, _) = prelude(&*b, &id, &auth, &headers, Perm::ReadVulnerabilityAlertsConfig).await?;
        if repo.settings.vulnerability_alerts {
            Ok(no_content())
        } else {
            Err(ApiError::new(404, "Vulnerability alerts are disabled."))
        }
    }
    .await;
    finish(&*b, r)
}

/// repos/enable-vulnerability-alerts (repository_vulnerability_alerts.rb:27-48).
pub async fn enable_vulnerability_alerts<B: SecurityBackend>(
    State(b): State<Arc<B>>,
    Path(id): Path<String>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let r = async {
        let (repo, c) = prelude(&*b, &id, &auth, &headers, Perm::AdminVulnerabilityAlerts).await?;
        apply(&*b, &repo, &c, |s| s.vulnerability_alerts = true).await?;
        Ok(no_content())
    }
    .await;
    finish(&*b, r)
}

/// repos/disable-vulnerability-alerts (repository_vulnerability_alerts.rb:51-79).
/// Legacy also disables the dependency graph here; that setting is not
/// modelled.
pub async fn disable_vulnerability_alerts<B: SecurityBackend>(
    State(b): State<Arc<B>>,
    Path(id): Path<String>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let r = async {
        let (repo, c) = prelude(&*b, &id, &auth, &headers, Perm::AdminVulnerabilityAlerts).await?;
        apply(&*b, &repo, &c, |s| s.vulnerability_alerts = false).await?;
        Ok(no_content())
    }
    .await;
    finish(&*b, r)
}

// ------------------------------------------------------------ automated security fixes

#[derive(Serialize)]
struct FixesBody {
    enabled: bool,
    paused: bool,
}

/// repos/check-automated-security-fixes (repository_automated_security_fixes.rb:8-24).
pub async fn check_automated_security_fixes<B: SecurityBackend>(
    State(b): State<Arc<B>>,
    Path(id): Path<String>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let r = async {
        let (repo, _) = prelude(&*b, &id, &auth, &headers, Perm::ReadAutomatedSecurityFixes).await?;
        Ok(ok_json(&FixesBody {
            enabled: repo.settings.automated_security_fixes,
            paused: repo.settings.automated_security_fixes_paused,
        }))
    }
    .await;
    finish(&*b, r)
}

/// `ensure_vulnerability_alerts_enabled` (repository_automated_security_fixes.rb:77-81).
fn ensure_alerts_enabled(repo: &SecurityRepo) -> Result<()> {
    if repo.settings.vulnerability_alerts {
        Ok(())
    } else {
        Err(ApiError::new(422, "Vulnerability alerts must be enabled to configure automated security fixes."))
    }
}

/// repos/enable-automated-security-fixes (repository_automated_security_fixes.rb:27-49).
pub async fn enable_automated_security_fixes<B: SecurityBackend>(
    State(b): State<Arc<B>>,
    Path(id): Path<String>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let r = async {
        let (repo, c) = prelude(&*b, &id, &auth, &headers, Perm::AdminAutomatedSecurityFixes).await?;
        ensure_alerts_enabled(&repo)?;
        apply(&*b, &repo, &c, |s| s.automated_security_fixes = true).await?;
        Ok(no_content())
    }
    .await;
    finish(&*b, r)
}

/// repos/disable-automated-security-fixes (repository_automated_security_fixes.rb:52-73).
pub async fn disable_automated_security_fixes<B: SecurityBackend>(
    State(b): State<Arc<B>>,
    Path(id): Path<String>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let r = async {
        let (repo, c) = prelude(&*b, &id, &auth, &headers, Perm::AdminAutomatedSecurityFixes).await?;
        ensure_alerts_enabled(&repo)?;
        apply(&*b, &repo, &c, |s| s.automated_security_fixes = false).await?;
        Ok(no_content())
    }
    .await;
    finish(&*b, r)
}

// ------------------------------------------------------------ private vulnerability reporting

#[derive(Serialize)]
struct PvrBody {
    enabled: bool,
}

fn ensure_pvr_eligible(repo: &SecurityRepo) -> Result<()> {
    if repo.archived || !repo.public {
        Err(ApiError::new(422, PVR_NOT_PUBLIC))
    } else {
        Ok(())
    }
}

/// repos/check-private-vulnerability-reporting (repository_advisories.rb:112-126).
pub async fn check_pvr<B: SecurityBackend>(
    State(b): State<Arc<B>>,
    Path(id): Path<String>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let r = async {
        let (repo, _) = prelude(&*b, &id, &auth, &headers, Perm::ReadRepo).await?;
        ensure_pvr_eligible(&repo)?;
        Ok(ok_json(&PvrBody { enabled: repo.settings.private_vulnerability_reporting }))
    }
    .await;
    finish(&*b, r)
}

/// repos/enable-private-vulnerability-reporting (repository_advisories.rb:149-168).
pub async fn enable_pvr<B: SecurityBackend>(
    State(b): State<Arc<B>>,
    Path(id): Path<String>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let r = async {
        let (repo, c) = prelude(&*b, &id, &auth, &headers, Perm::TogglePrivateVulnerabilityReporting).await?;
        ensure_pvr_eligible(&repo)?;
        if repo.innersource {
            return Err(ApiError::new(422, "Private Vulnerability Reporting cannot be enabled for innersource repositories"));
        }
        apply(&*b, &repo, &c, |s| s.private_vulnerability_reporting = true).await?;
        Ok(no_content())
    }
    .await;
    finish(&*b, r)
}

/// repos/disable-private-vulnerability-reporting (repository_advisories.rb:129-146).
pub async fn disable_pvr<B: SecurityBackend>(
    State(b): State<Arc<B>>,
    Path(id): Path<String>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let r = async {
        let (repo, c) = prelude(&*b, &id, &auth, &headers, Perm::TogglePrivateVulnerabilityReporting).await?;
        ensure_pvr_eligible(&repo)?;
        apply(&*b, &repo, &c, |s| s.private_vulnerability_reporting = false).await?;
        Ok(no_content())
    }
    .await;
    finish(&*b, r)
}
