//! In-memory backend, and the license catalog as an adapter for
//! `gitvault-api-archives` (`/repos/{owner}/{repo}/license`).

use std::collections::HashMap;
use std::future::Future;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use gitvault_api::platform::{ApiVersions, InMemoryRateLimiter, Platform, VersionDefinition};
use gitvault_api::shared::request::Authed;
use gitvault_api::ApiConfig;
use gitvault_api_archives::{License as ArchivesLicense, LicenseStore};
use gitvault_core::error::StorageError;
use gitvault_core::ids::RepoId;

use crate::catalog::license_summary;
use crate::markdown::{IssueRef, MarkdownLookups};
use crate::settings::MetaSettings;
use crate::MetaBackend;

/// Users and issues the `gfm` mode can link, and the repositories markdown
/// context may name.
#[derive(Default)]
pub struct MemWorld {
    /// Lowercased login -> display login.
    pub users: Mutex<HashMap<String, String>>,
    /// (`owner/repo`, number) -> issue.
    pub issues: Mutex<HashMap<(String, u64), IssueRef>>,
    /// Lowercased `owner/repo` -> canonical `owner/repo`, readable by all.
    pub repositories: Mutex<HashMap<String, String>>,
}

pub struct MemMeta {
    pub api: ApiConfig,
    pub settings: MetaSettings,
    pub platform: Arc<Platform>,
    pub versions: Vec<VersionDefinition>,
    pub world: MemWorld,
    /// Next value of [`MetaBackend::random_index`] (taken modulo `n`).
    pub next_random: AtomicUsize,
}

impl MemMeta {
    /// Legacy version definitions and an in-memory rate limiter.
    pub fn new(api: ApiConfig, settings: MetaSettings) -> Self {
        let versions = vec![
            VersionDefinition { name: "2022-11-28".into(), retirement_date: Some("2027-02-01".into()) },
            VersionDefinition { name: "2026-03-10".into(), retirement_date: None },
        ];
        let platform = Platform::new(api.clone(), ApiVersions::new(versions.clone()), Arc::new(InMemoryRateLimiter::new()));
        Self { api, settings, platform: Arc::new(platform), versions, world: MemWorld::default(), next_random: AtomicUsize::new(0) }
    }
}

struct WorldLookups<'a>(&'a MemWorld);

impl MarkdownLookups for WorldLookups<'_> {
    fn user(&self, login: &str) -> Option<String> {
        self.0.users.lock().unwrap().get(&login.to_lowercase()).cloned()
    }

    fn issue(&self, nwo: &str, number: u64) -> Option<IssueRef> {
        self.0.issues.lock().unwrap().get(&(nwo.to_lowercase(), number)).cloned()
    }
}

impl MetaBackend for MemMeta {
    fn api_config(&self) -> &ApiConfig {
        &self.api
    }
    fn settings(&self) -> &MetaSettings {
        &self.settings
    }
    fn platform(&self) -> &Platform {
        &self.platform
    }
    fn version_definitions(&self) -> Vec<VersionDefinition> {
        self.versions.clone()
    }
    fn random_index(&self, n: usize) -> usize {
        self.next_random.load(Ordering::SeqCst) % n.max(1)
    }
    fn markdown_repository(&self, _authed: &Authed, nwo: &str) -> Option<String> {
        self.world.repositories.lock().unwrap().get(&nwo.to_lowercase()).cloned()
    }
    fn markdown_lookups(&self, _authed: &Authed) -> Box<dyn MarkdownLookups + '_> {
        Box::new(WorldLookups(&self.world))
    }
}

// ------------------------------------------------------------ archives adapter

/// Detected license keys per repository (legacy `repository_licenses` and
/// `RepositoryLicense.detect_license`).
pub trait LicenseKeys: Send + Sync {
    /// The key detected on the default branch.
    fn repository_license_key(&self, repo: RepoId) -> impl Future<Output = Result<Option<String>, StorageError>> + Send + '_;
    /// The key detected at `git_ref`.
    fn detect_key<'a>(&'a self, repo: RepoId, git_ref: &'a str) -> impl Future<Output = Result<Option<String>, StorageError>> + Send + 'a;
}

/// `gitvault_api_archives::LicenseStore` over [`LicenseKeys`] and the
/// vendored catalog: keys become `License` values with names, SPDX ids and
/// node ids from `licensee`, so the archives crate needs no license data.
pub struct CatalogLicenses<K>(pub K);

fn to_archives(key: Option<String>) -> Option<ArchivesLicense> {
    let s = license_summary(&key?)?;
    Some(ArchivesLicense { key: s.key, name: s.name, spdx_id: s.spdx_id, pseudo_license: s.pseudo_license, node_id: s.node_id })
}

impl<K: LicenseKeys> LicenseStore for CatalogLicenses<K> {
    async fn repository_license(&self, repo: RepoId) -> Result<Option<ArchivesLicense>, StorageError> {
        Ok(to_archives(self.0.repository_license_key(repo).await?))
    }

    async fn detect<'a>(&'a self, repo: RepoId, git_ref: &'a str) -> Result<Option<ArchivesLicense>, StorageError> {
        Ok(to_archives(self.0.detect_key(repo, git_ref).await?))
    }
}

/// In-memory [`LicenseKeys`].
#[derive(Default)]
pub struct MemLicenseKeys {
    pub repository: Mutex<HashMap<RepoId, String>>,
    pub detected: Mutex<HashMap<(RepoId, String), String>>,
}

impl LicenseKeys for MemLicenseKeys {
    fn repository_license_key(&self, repo: RepoId) -> impl Future<Output = Result<Option<String>, StorageError>> + Send + '_ {
        let v = self.repository.lock().unwrap().get(&repo).cloned();
        async move { Ok(v) }
    }

    fn detect_key<'a>(&'a self, repo: RepoId, git_ref: &'a str) -> impl Future<Output = Result<Option<String>, StorageError>> + Send + 'a {
        let v = self.detected.lock().unwrap().get(&(repo, git_ref.to_owned())).cloned();
        async move { Ok(v) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn catalog_licenses_for_archives() {
        let keys = MemLicenseKeys::default();
        let repo = RepoId::new(1).unwrap();
        keys.repository.lock().unwrap().insert(repo, "mit".into());
        keys.detected.lock().unwrap().insert((repo, "dev".into()), "other".into());
        let store = CatalogLicenses(keys);
        let l = store.repository_license(repo).await.unwrap().unwrap();
        assert_eq!((l.name.as_str(), l.spdx_id.as_str(), l.node_id.as_str()), ("MIT License", "MIT", "L_kgCjbWl0"));
        let o = store.detect(repo, "dev").await.unwrap().unwrap();
        assert!(o.pseudo_license);
        assert!(store.detect(repo, "x").await.unwrap().is_none());
    }
}
