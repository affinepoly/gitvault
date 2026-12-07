//! In-memory adapters for tests.

use std::collections::HashMap;
use std::sync::Mutex;

use gitvault_core::RepoId;

use crate::error::SecurityError;
use crate::ports::{Advisory, AdvisoryDatabase, RefUpdate, SecretDetector};
use crate::push_protection::{BypassReason, DetectedSecret};
use crate::secret_scanning::{Resolution, SecretScanningAlert};

#[derive(Default)]
pub struct MemSecretDetector {
    /// Secrets returned for a given new oid.
    pub secrets_by_oid: Mutex<HashMap<String, Vec<DetectedSecret>>>,
    pub allowed: Mutex<Vec<(RepoId, u64, String, BypassReason)>>,
    pub alerts: Mutex<HashMap<RepoId, Vec<SecretScanningAlert>>>,
}

impl SecretDetector for MemSecretDetector {
    async fn scan_push<'a>(&'a self, _repo: RepoId, updates: &'a [RefUpdate]) -> Result<Vec<DetectedSecret>, SecurityError> {
        let map = self.secrets_by_oid.lock().unwrap();
        Ok(updates.iter().flat_map(|u| map.get(&u.new_oid).cloned().unwrap_or_default()).collect())
    }

    async fn allow_secret<'a>(&'a self, repo: RepoId, actor: u64, token_signature: &'a str, reason: BypassReason) -> Result<(), SecurityError> {
        self.allowed.lock().unwrap().push((repo, actor, token_signature.to_owned(), reason));
        Ok(())
    }

    async fn alerts(&self, repo: RepoId) -> Result<Vec<SecretScanningAlert>, SecurityError> {
        Ok(self.alerts.lock().unwrap().get(&repo).cloned().unwrap_or_default())
    }

    async fn resolve_alert(&self, repo: RepoId, number: u64, resolution: Resolution, actor: u64, comment: Option<String>) -> Result<SecretScanningAlert, SecurityError> {
        let mut map = self.alerts.lock().unwrap();
        let a = map.get_mut(&repo).and_then(|v| v.iter_mut().find(|a| a.number == number)).ok_or(SecurityError::NotFound)?;
        a.resolve(resolution, actor, comment);
        Ok(a.clone())
    }
}

#[derive(Default)]
pub struct MemAdvisoryDatabase {
    pub advisories: Mutex<Vec<Advisory>>,
}

impl AdvisoryDatabase for MemAdvisoryDatabase {
    async fn advisory<'a>(&'a self, ghsa_id: &'a str) -> Result<Option<Advisory>, SecurityError> {
        Ok(self.advisories.lock().unwrap().iter().find(|a| a.ghsa_id == ghsa_id).cloned())
    }

    async fn advisories_for_package<'a>(&'a self, ecosystem: &'a str, package: &'a str) -> Result<Vec<Advisory>, SecurityError> {
        Ok(self.advisories.lock().unwrap().iter().filter(|a| a.ecosystem == ecosystem && a.package.eq_ignore_ascii_case(package)).cloned().collect())
    }
}
