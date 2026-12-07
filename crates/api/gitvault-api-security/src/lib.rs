//! Security endpoints over `gitvault-security`:
//!
//! * code scanning (app/api/repository_code_scanning.rb,
//!   repository_code_scanning_upload.rb,
//!   repository_code_scanning_default_setup.rb,
//!   organization_code_scanning.rb) over the `gitvault-code-scanning`
//!   engine: SARIF upload and upload status, alerts list (repo, org), get,
//!   update state, instances, analyses list/get (JSON or SARIF)/delete,
//!   default setup;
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
//! Mount with `.merge(gitvault_api_security::routes::<B>().with_state(backend))`,
//! or only the code scanning routes with [`code_scanning_routes`] over a
//! [`SecurityBase`].

pub mod access;
mod code_scanning;
mod code_scanning_sarifs;
mod common;
mod dependabot;
pub mod memory;
pub mod model;
pub mod ports;
mod secret_scanning;
mod settings;

use std::sync::Arc;

use axum::extract::DefaultBodyLimit;
use axum::routing::{get, post};
use axum::Router;

use gitvault_api::platform::clock::Clock;
use gitvault_api::ApiConfig;
use gitvault_core::auth::Authenticator;
use gitvault_code_scanning::ports::CodeScanningEnv;
use gitvault_security::ports::SecretDetector;

use ports::{DependabotStore, SecretScanningStore, SecurityAuthz, SecurityDirectory};

/// What every security endpoint needs: callers, repositories and the code
/// scanning engine. Code scanning routes ([`code_scanning_routes`]) need
/// only this.
pub trait SecurityBase: Send + Sync + 'static {
    type Authn: Authenticator;
    type Directory: SecurityDirectory;
    type Authz: SecurityAuthz;
    /// The code scanning engine's stores, blob store, git facts and checks.
    type CodeScanning: CodeScanningEnv;
    type Clock: Clock;

    fn config(&self) -> &ApiConfig;
    fn authn(&self) -> &Self::Authn;
    fn directory(&self) -> &Self::Directory;
    fn authz(&self) -> &Self::Authz;
    /// The code scanning engine's environment.
    fn code_scanning(&self) -> &Self::CodeScanning;
    fn clock(&self) -> &Self::Clock;
}

/// Everything the security endpoints need.
pub trait SecurityBackend: SecurityBase {
    type Detector: SecretDetector;
    type Secrets: SecretScanningStore;
    type Dependabot: DependabotStore;

    /// Token scanning service (secret alert lifecycle, bypasses).
    fn detector(&self) -> &Self::Detector;
    fn secrets(&self) -> &Self::Secrets;
    fn dependabot(&self) -> &Self::Dependabot;
}

/// The code scanning routes. Legacy operation ids in comments.
pub fn code_scanning_routes<B: SecurityBase>() -> Router<Arc<B>> {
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
        // code-scanning/get-analysis, code-scanning/delete-analysis
        .route(
            "/repositories/{id}/code-scanning/analyses/{analysis}",
            get(code_scanning::analysis::<B>).delete(code_scanning::delete_analysis::<B>),
        )
        // code-scanning/upload-sarif (the handler bounds the body itself)
        .route(
            "/repositories/{id}/code-scanning/sarifs",
            post(code_scanning_sarifs::upload::<B>).layer(DefaultBodyLimit::disable()),
        )
        // code-scanning/get-sarif
        .route("/repositories/{id}/code-scanning/sarifs/{sarif}", get(code_scanning_sarifs::upload_status::<B>))
        // code-scanning/get-default-setup, code-scanning/update-default-setup
        .route(
            "/repositories/{id}/code-scanning/default-setup",
            get(code_scanning_sarifs::default_setup::<B>).patch(code_scanning_sarifs::update_default_setup::<B>),
        )
        // code-scanning/list-alerts-for-org
        .route("/organizations/{id}/code-scanning/alerts", get(code_scanning::list_org::<B>))
}

/// All security routes. Legacy operation ids in comments.
pub fn routes<B: SecurityBackend>() -> Router<Arc<B>> {
    code_scanning_routes::<B>()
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
