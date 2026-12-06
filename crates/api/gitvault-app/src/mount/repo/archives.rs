//! `gitvault-api-archives`: tarball/zipball redirects, readme, license.
//!
//! Only the API `routes()` are merged. `codeload_routes()` belongs on the
//! codeload host and is not mounted, so the archive generator here never
//! runs (it answers an error), and the issued archive tokens are kept only
//! so that the redirect URLs carry one.

use std::future::{ready, Future};
use std::sync::Arc;

use gitvault_api_archives::archive::ArchiveFormat;
use gitvault_api_archives::memory::{MemArchiveTokens, MemLicenses, PlainMarkup};
use gitvault_api_archives::{ArchiveGenerator, ArchiveSettings, ArchivesBackend, RepoCatalog};
use gitvault_core::error::{GitError, StorageError};
use gitvault_core::ids::RepoId;
use gitvault_core::ports::RepoInfo;
use gitvault_core::refs::Oid;
use gitvault_repos::store::{AccountLookup, RepoStore};

use crate::state::{Core, Full};

pub struct Stores {
    pub tokens: MemArchiveTokens,
    pub repos: CoreCatalog,
    pub licenses: MemLicenses,
    pub markup: PlainMarkup,
    pub settings: ArchiveSettings,
}

impl Stores {
    pub fn new(core: &Arc<Core>) -> Self {
        Self {
            tokens: MemArchiveTokens::default(),
            repos: CoreCatalog(core.clone()),
            licenses: MemLicenses::default(),
            markup: PlainMarkup,
            settings: ArchiveSettings::default(),
        }
    }
}

/// Codeload is not served by this application.
pub struct NoCodeload;

impl ArchiveGenerator for NoCodeload {
    fn archive<'a>(
        &'a self,
        _repo: RepoId,
        _format: ArchiveFormat,
        _prefix: &'a str,
        _commit: &'a Oid,
    ) -> impl Future<Output = Result<Vec<u8>, GitError>> + Send + 'a {
        ready(Err(GitError::Other("codeload is not served by the API host".into())))
    }

    fn describe<'a>(
        &'a self,
        _repo: RepoId,
        _commitish: &'a str,
        _abbrev: usize,
    ) -> impl Future<Output = Result<Option<String>, GitError>> + Send + 'a {
        ready(Ok(None))
    }
}

/// Repository facts from the core repository store.
pub struct CoreCatalog(Arc<Core>);

fn storage<E: std::fmt::Debug>(e: E) -> StorageError {
    StorageError::Other(format!("repository store: {e:?}"))
}

impl RepoCatalog for CoreCatalog {
    async fn is_public(&self, repo: RepoId) -> Result<bool, StorageError> {
        let r = self.0.repos.get(repo).await.map_err(storage)?;
        Ok(r.is_some_and(|r| r.active && r.visibility == gitvault_repos::model::Visibility::Public))
    }

    async fn find_by_name(&self, owner: &str, name: &str) -> Result<Option<RepoInfo>, StorageError> {
        let Some(account) = self.0.accounts.by_login(owner) else { return Ok(None) };
        let r = self.0.repos.find_by_name(account.id, name).await.map_err(storage)?;
        Ok(r.map(|r| r.repo_info()))
    }

    /// Branch renames are not recorded yet.
    async fn branch_rename(&self, _repo: RepoId, _old_name: &str) -> Result<Option<String>, StorageError> {
        Ok(None)
    }

    /// No spam flags are modelled yet.
    async fn is_spammy(&self, _user_id: u64) -> Result<bool, StorageError> {
        Ok(false)
    }
}

impl ArchivesBackend for Full {
    type Api = Full;
    type Archiver = NoCodeload;
    type Tokens = MemArchiveTokens;
    type Repos = CoreCatalog;
    type Licenses = MemLicenses;
    type Markup = PlainMarkup;

    fn api(&self) -> &Full {
        self
    }
    fn archiver(&self) -> &NoCodeload {
        &NoCodeload
    }
    fn tokens(&self) -> &MemArchiveTokens {
        &self.repo.archives.tokens
    }
    fn repos(&self) -> &CoreCatalog {
        &self.repo.archives.repos
    }
    fn licenses(&self) -> &MemLicenses {
        &self.repo.archives.licenses
    }
    fn markup(&self) -> &PlainMarkup {
        &self.repo.archives.markup
    }
    fn settings(&self) -> &ArchiveSettings {
        &self.repo.archives.settings
    }
    fn now(&self) -> i64 {
        Full::now(self)
    }
}
