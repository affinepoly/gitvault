//! Security endpoints over `gitvault-security`:
//!
//! * code scanning alerts (app/api/repository_code_scanning.rb,
//!   organization_code_scanning.rb): list (repo, org), get, update state,
//!   instances, analyses list/get;
//! * secret scanning alerts (app/api/repository_secret_scanning.rb,
//!   organization_secret_scanning.rb): list (repo, org), get, update
//!   resolution, locations, push protection bypass creation;
//! * Dependabot alerts (app/api/repository_dependabot_alerts.rb,
//!   organization_dependabot_alerts.rb): list (repo, org), get, dismiss/reopen;
//! * settings: vulnerability alerts (repository_vulnerability_alerts.rb),
//!   automated security fixes (repository_automated_security_fixes.rb) and
//!   private vulnerability reporting (repository_advisories.rb:112-168).
//!
//! Paths are the legacy internal ones (`/repositories/{id}/...`,
//! `/organizations/{id}/...`). No endpoint writes git refs.
//!
//! Mount with `.merge(gitvault_api_security::routes::<B>().with_state(backend))`.

pub mod access;
mod code_scanning;
mod common;
mod dependabot;
pub mod memory;
pub mod model;
pub mod ports;
mod secret_scanning;
mod settings;

use std::sync::Arc;

use axum::routing::{get, post};
use axum::Router;

use gitvault_api::platform::clock::Clock;
use gitvault_api::ApiConfig;
use gitvault_core::auth::Authenticator;
use gitvault_security::ports::{CodeScanningEngine, SecretDetector};

use ports::{CodeScanningStore, DependabotStore, SecretScanningStore, SecurityAuthz, SecurityDirectory};

/// Everything the security endpoints need.
pub trait SecurityBackend: Send + Sync + 'static {
    type Authn: Authenticator;
    type Directory: SecurityDirectory;
    type Authz: SecurityAuthz;
    type Engine: CodeScanningEngine;
    type CodeScanning: CodeScanningStore;
    type Detector: SecretDetector;
    type Secrets: SecretScanningStore;
    type Dependabot: DependabotStore;
    type Clock: Clock;

    fn config(&self) -> &ApiConfig;
    fn authn(&self) -> &Self::Authn;
    fn directory(&self) -> &Self::Directory;
    fn authz(&self) -> &Self::Authz;
    /// Code scanning engine (alert lifecycle).
    fn engine(&self) -> &Self::Engine;
    fn code_scanning(&self) -> &Self::CodeScanning;
    /// Token scanning service (secret alert lifecycle, bypasses).
    fn detector(&self) -> &Self::Detector;
    fn secrets(&self) -> &Self::Secrets;
    fn dependabot(&self) -> &Self::Dependabot;
    fn clock(&self) -> &Self::Clock;
}

/// All security routes. Legacy operation ids in comments.
pub fn routes<B: SecurityBackend>() -> Router<Arc<B>> {
    Router::new()
        // code-scanning/list-alerts-for-repo
        .route("/repositories/{id}/code-scanning/alerts", get(code_scanning::list::<B>))
        // code-scanning/get-alert, code-scanning/update-alert
        .route(
            "/repositories/{id}/code-scanning/alerts/{number}",
            get(code_scanning::get_alert::<B>).patch(code_scanning::update::<B>),
        )
        // code-scanning/list-alert-instances
        .route("/repositories/{id}/code-scanning/alerts/{number}/instances", get(code_scanning::instances::<B>))
        // code-scanning/list-recent-analyses
        .route("/repositories/{id}/code-scanning/analyses", get(code_scanning::analyses::<B>))
        // code-scanning/get-analysis
        .route("/repositories/{id}/code-scanning/analyses/{analysis}", get(code_scanning::analysis::<B>))
        // code-scanning/list-alerts-for-org
        .route("/organizations/{id}/code-scanning/alerts", get(code_scanning::list_org::<B>))
        // secret-scanning/list-alerts-for-repo
        .route("/repositories/{id}/secret-scanning/alerts", get(secret_scanning::list::<B>))
        // secret-scanning/get-alert, secret-scanning/update-alert
        .route(
            "/repositories/{id}/secret-scanning/alerts/{number}",
            get(secret_scanning::get_alert::<B>).patch(secret_scanning::update::<B>),
        )
        // secret-scanning/list-locations-for-alert
        .route("/repositories/{id}/secret-scanning/alerts/{number}/locations", get(secret_scanning::locations::<B>))
        // secret-scanning/create-push-protection-bypass
        .route("/repositories/{id}/secret-scanning/push-protection-bypasses", post(secret_scanning::bypass::<B>))
        // secret-scanning/list-alerts-for-org
        .route("/organizations/{id}/secret-scanning/alerts", get(secret_scanning::list_org::<B>))
        // dependabot/list-alerts-for-repo
        .route("/repositories/{id}/dependabot/alerts", get(dependabot::list::<B>))
        // dependabot/get-alert, dependabot/update-alert
        .route(
            "/repositories/{id}/dependabot/alerts/{number}",
            get(dependabot::get_alert::<B>).patch(dependabot::update::<B>),
        )
        // dependabot/list-alerts-for-org
        .route("/organizations/{id}/dependabot/alerts", get(dependabot::list_org::<B>))
        // repos/{check,enable,disable}-vulnerability-alerts
        .route(
            "/repositories/{id}/vulnerability-alerts",
            get(settings::check_vulnerability_alerts::<B>)
                .put(settings::enable_vulnerability_alerts::<B>)
                .delete(settings::disable_vulnerability_alerts::<B>),
        )
        // repos/{check,enable,disable}-automated-security-fixes
        .route(
            "/repositories/{id}/automated-security-fixes",
            get(settings::check_automated_security_fixes::<B>)
                .put(settings::enable_automated_security_fixes::<B>)
                .delete(settings::disable_automated_security_fixes::<B>),
        )
        // repos/{check,enable,disable}-private-vulnerability-reporting
        .route(
            "/repositories/{id}/private-vulnerability-reporting",
            get(settings::check_pvr::<B>).put(settings::enable_pvr::<B>).delete(settings::disable_pvr::<B>),
        )
}

#[cfg(test)]
mod tests;
