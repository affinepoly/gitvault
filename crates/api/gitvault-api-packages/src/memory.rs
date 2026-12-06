//! In-memory [`PackagesBackend`] for tests: the domain's memory adapters, a
//! table of JSON hashes, a settable clock and a counter for deletion tokens.

use std::collections::HashMap;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use gitvault_packages::memory::{MemCredentials, MemOwners, MemPackages, MemRoles};
use gitvault_packages::{OwnerId, RepoId, UnixTime};

use crate::{PackagesBackend, PackagesLookups, PackagesSettings};

#[derive(Default)]
pub struct MemLookups {
    pub users: Mutex<HashMap<OwnerId, String>>,
    pub repositories: Mutex<HashMap<RepoId, String>>,
    pub licenses: Mutex<HashMap<RepoId, String>>,
    pub installation_targets: Mutex<HashMap<u64, OwnerId>>,
}

impl PackagesLookups for MemLookups {
    fn simple_user(&self, owner: OwnerId) -> Option<String> {
        self.users.lock().ok()?.get(&owner).cloned()
    }
    fn simple_repository(&self, repo: RepoId) -> Option<String> {
        self.repositories.lock().ok()?.get(&repo).cloned()
    }
    fn repository_license(&self, repo: RepoId) -> Option<String> {
        self.licenses.lock().ok()?.get(&repo).cloned()
    }
    fn installation_target(&self, installation_id: u64) -> Option<OwnerId> {
        self.installation_targets.lock().ok()?.get(&installation_id).copied()
    }
}

/// The in-memory backend around any `gitvault_api::Backend`.
pub struct MemPackagesBackend<A> {
    pub api: Arc<A>,
    pub store: MemPackages,
    pub owners: MemOwners,
    pub roles: MemRoles,
    pub credentials: MemCredentials,
    pub lookups: MemLookups,
    pub settings: PackagesSettings,
    pub clock: AtomicI64,
    tokens: AtomicU64,
}

impl<A> MemPackagesBackend<A> {
    pub fn new(api: Arc<A>, settings: PackagesSettings, now: i64) -> Self {
        Self {
            api,
            store: MemPackages::default(),
            owners: MemOwners::default(),
            roles: MemRoles::default(),
            credentials: MemCredentials::default(),
            lookups: MemLookups::default(),
            settings,
            clock: AtomicI64::new(now),
            tokens: AtomicU64::new(0),
        }
    }

    pub fn set_now(&self, now: i64) {
        self.clock.store(now, Ordering::SeqCst);
    }
}

impl<A: gitvault_api::Backend> PackagesBackend for MemPackagesBackend<A> {
    type Api = A;
    type Store = MemPackages;
    type Owners = MemOwners;
    type Roles = MemRoles;
    type Credentials = MemCredentials;
    type Lookups = MemLookups;

    fn api(&self) -> &A {
        &self.api
    }
    fn store(&self) -> &MemPackages {
        &self.store
    }
    fn owners(&self) -> &MemOwners {
        &self.owners
    }
    fn roles(&self) -> &MemRoles {
        &self.roles
    }
    fn credentials(&self) -> &MemCredentials {
        &self.credentials
    }
    fn lookups(&self) -> &MemLookups {
        &self.lookups
    }
    fn settings(&self) -> &PackagesSettings {
        &self.settings
    }
    fn now(&self) -> UnixTime {
        UnixTime(self.clock.load(Ordering::SeqCst))
    }
    fn new_token(&self) -> String {
        let n = self.tokens.fetch_add(1, Ordering::SeqCst) + 1;
        format!("00000000-0000-4000-8000-{n:012x}")
    }
}
