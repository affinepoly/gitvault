//! Ports for the external analysis services. Legacy talks to them over RPC:
//! the token scanning service (`SecretScanning::Services::PushProtectionService`,
//! `TokenScanResult` lives in its database), the code scanning engine
//! (`GitVault::Turboscan`, lib/github/turboscan.rb) and the advisory database
//! (`AdvisoryDB`, packages/security_products/app/models/advisory_db.rb).

use std::future::Future;

use gitvault_core::RepoId;

use crate::code_scanning::{CodeScanningAlert, DismissedReason};
use crate::error::SecurityError;
use crate::push_protection::{BypassReason, DetectedSecret};
use crate::secret_scanning::{Resolution, SecretScanningAlert};
use crate::severity::AdvisorySeverity;

/// One ref update to scan.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RefUpdate {
    pub refname: String,
    pub old_oid: String,
    pub new_oid: String,
}

/// Token scanning service.
pub trait SecretDetector: Send + Sync {
    /// Secrets introduced by the ref updates (`scan_ref_updates`).
    fn scan_push<'a>(&'a self, repo: RepoId, updates: &'a [RefUpdate]) -> impl Future<Output = Result<Vec<DetectedSecret>, SecurityError>> + Send + 'a;

    /// Records a direct bypass (`allow_secret`).
    fn allow_secret<'a>(&'a self, repo: RepoId, actor: u64, token_signature: &'a str, reason: BypassReason) -> impl Future<Output = Result<(), SecurityError>> + Send + 'a;

    fn alerts(&self, repo: RepoId) -> impl Future<Output = Result<Vec<SecretScanningAlert>, SecurityError>> + Send + '_;

    /// `resolve_alert_from_service`.
    fn resolve_alert(&self, repo: RepoId, number: u64, resolution: Resolution, actor: u64, comment: Option<String>) -> impl Future<Output = Result<SecretScanningAlert, SecurityError>> + Send + '_;
}

/// Code scanning engine.
pub trait CodeScanningEngine: Send + Sync {
    fn alerts(&self, repo: RepoId) -> impl Future<Output = Result<Vec<CodeScanningAlert>, SecurityError>> + Send + '_;

    /// `AlertDismissalService.close_alerts`.
    fn close_alert(&self, repo: RepoId, number: u64, reason: DismissedReason, actor: u64, note: Option<String>) -> impl Future<Output = Result<CodeScanningAlert, SecurityError>> + Send + '_;

    /// `AlertDismissalService.open_alert`.
    fn open_alert(&self, repo: RepoId, number: u64, actor: u64) -> impl Future<Output = Result<CodeScanningAlert, SecurityError>> + Send + '_;
}

/// An advisory affecting a package.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Advisory {
    pub ghsa_id: String,
    pub severity: AdvisorySeverity,
    pub ecosystem: String,
    pub package: String,
    pub vulnerable_range: String,
}

/// Advisory database.
pub trait AdvisoryDatabase: Send + Sync {
    fn advisory<'a>(&'a self, ghsa_id: &'a str) -> impl Future<Output = Result<Option<Advisory>, SecurityError>> + Send + 'a;
    fn advisories_for_package<'a>(&'a self, ecosystem: &'a str, package: &'a str) -> impl Future<Output = Result<Vec<Advisory>, SecurityError>> + Send + 'a;
}
