//! In-memory adapters for tests.

use std::collections::HashMap;
use std::future::{ready, Future};
use std::sync::Mutex;

use gitvault_core::{RepoId, StorageError};

use crate::installation::{Installation, InstallationId};
use crate::integration::{Account, Integration, IntegrationId};
use crate::ports::{AppStore, RepoInfo, RepositoryDirectory, TokenStore};
use crate::token::InstallationToken;
use crate::version::IntegrationVersion;

#[derive(Default)]
struct AppState {
    integrations: HashMap<IntegrationId, Integration>,
    keys: HashMap<IntegrationId, Vec<String>>,
    versions: HashMap<(IntegrationId, u32), IntegrationVersion>,
    installations: HashMap<InstallationId, Installation>,
}

#[derive(Default)]
pub struct MemAppStore {
    state: Mutex<AppState>,
}

impl MemAppStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn put_integration(&self, integration: Integration) {
        self.state.lock().unwrap().integrations.insert(integration.id, integration);
    }

    pub fn add_public_key(&self, id: IntegrationId, pem: impl Into<String>) {
        self.state.lock().unwrap().keys.entry(id).or_default().push(pem.into());
    }

    pub fn put_version(&self, version: IntegrationVersion) {
        self.state.lock().unwrap().versions.insert((version.integration_id, version.number), version);
    }
}

impl AppStore for MemAppStore {
    fn get_integration(
        &self,
        id: IntegrationId,
    ) -> impl Future<Output = Result<Option<Integration>, StorageError>> + Send + '_ {
        ready(Ok(self.state.lock().unwrap().integrations.get(&id).cloned()))
    }

    fn find_integration_by_client_id<'a>(
        &'a self,
        client_id: &'a str,
    ) -> impl Future<Output = Result<Option<Integration>, StorageError>> + Send + 'a {
        let s = self.state.lock().unwrap();
        ready(Ok(s
            .integrations
            .values()
            .find(|i| i.client_id.eq_ignore_ascii_case(client_id))
            .cloned()))
    }

    fn public_keys(
        &self,
        id: IntegrationId,
    ) -> impl Future<Output = Result<Vec<String>, StorageError>> + Send + '_ {
        ready(Ok(self.state.lock().unwrap().keys.get(&id).cloned().unwrap_or_default()))
    }

    fn get_version(
        &self,
        id: IntegrationId,
        number: u32,
    ) -> impl Future<Output = Result<Option<IntegrationVersion>, StorageError>> + Send + '_ {
        ready(Ok(self.state.lock().unwrap().versions.get(&(id, number)).cloned()))
    }

    fn get_installation(
        &self,
        id: InstallationId,
    ) -> impl Future<Output = Result<Option<Installation>, StorageError>> + Send + '_ {
        ready(Ok(self.state.lock().unwrap().installations.get(&id).cloned()))
    }

    fn save_installation<'a>(
        &'a self,
        installation: &'a Installation,
    ) -> impl Future<Output = Result<(), StorageError>> + Send + 'a {
        let mut s = self.state.lock().unwrap();
        let clash = s.installations.values().any(|i| {
            i.id != installation.id
                && i.integration_id == installation.integration_id
                && i.target == installation.target
        });
        if clash {
            return ready(Err(StorageError::Conflict { table: "integration_installations" }));
        }
        s.installations.insert(installation.id, installation.clone());
        ready(Ok(()))
    }
}

#[derive(Default)]
pub struct MemRepositoryDirectory {
    repos: Mutex<HashMap<RepoId, RepoInfo>>,
}

impl MemRepositoryDirectory {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn put(&self, repo: RepoInfo) {
        self.repos.lock().unwrap().insert(repo.id, repo);
    }
}

impl RepositoryDirectory for MemRepositoryDirectory {
    fn get_repo(
        &self,
        id: RepoId,
    ) -> impl Future<Output = Result<Option<RepoInfo>, StorageError>> + Send + '_ {
        ready(Ok(self.repos.lock().unwrap().get(&id).cloned()))
    }

    fn find_by_names<'a>(
        &'a self,
        owner: Account,
        names: &'a [String],
    ) -> impl Future<Output = Result<Vec<RepoInfo>, StorageError>> + Send + 'a {
        let repos = self.repos.lock().unwrap();
        let mut found: Vec<RepoInfo> = repos
            .values()
            .filter(|r| r.owner == owner && names.iter().any(|n| n.eq_ignore_ascii_case(&r.name)))
            .cloned()
            .collect();
        found.sort_by_key(|r| r.id);
        ready(Ok(found))
    }
}

#[derive(Default)]
pub struct MemTokenStore {
    tokens: Mutex<HashMap<String, InstallationToken>>,
}

impl MemTokenStore {
    pub fn new() -> Self {
        Self::default()
    }
}

impl TokenStore for MemTokenStore {
    fn insert<'a>(
        &'a self,
        token: &'a InstallationToken,
    ) -> impl Future<Output = Result<(), StorageError>> + Send + 'a {
        self.tokens.lock().unwrap().insert(token.hashed_value.clone(), token.clone());
        ready(Ok(()))
    }

    fn find_by_hash<'a>(
        &'a self,
        hashed_value: &'a str,
    ) -> impl Future<Output = Result<Option<InstallationToken>, StorageError>> + Send + 'a {
        ready(Ok(self.tokens.lock().unwrap().get(hashed_value).cloned()))
    }
}
