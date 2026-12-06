//! An in-memory backend for tests and development.

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Mutex;

use gitvault_blobs::{BlobStore, MemBlobStore};
use gitvault_core::auth::{Authenticator, Authorizer};
use gitvault_core::ids::RepoId;

use crate::store::{MemLfsObjects, MemLocks};
use crate::{LfsBackend, LfsQuota, LfsRepo, LfsSettings, Sku};

/// Budgets that can be switched off per repository and SKU.
#[derive(Default)]
pub struct MemQuota {
    pub exceeded: Mutex<HashSet<(RepoId, &'static str)>>,
    pub max_blob_size: Mutex<Option<u64>>,
}

impl LfsQuota for MemQuota {
    fn budget_exceeded(&self, sku: Sku, repo: RepoId, _: Option<u64>) -> impl Future<Output = bool> + Send + '_ {
        std::future::ready(self.exceeded.lock().unwrap().contains(&(repo, sku.as_str())))
    }

    fn max_blob_size(&self, _: RepoId) -> u64 {
        self.max_blob_size.lock().unwrap().unwrap_or(crate::MAX_ASSET_SIZE)
    }
}

pub struct MemLfs<Z, N, S = MemBlobStore> {
    pub authz: Z,
    pub authn: N,
    pub objects: MemLfsObjects,
    pub locks: MemLocks,
    pub blobs: S,
    pub quota: MemQuota,
    pub settings: LfsSettings,
    pub now: AtomicI64,
    /// `owner/name` (lowercase) to repository.
    pub repos: Mutex<HashMap<String, LfsRepo>>,
    pub logins: Mutex<HashMap<u64, String>>,
}

impl<Z, N, S> MemLfs<Z, N, S> {
    pub fn new(authz: Z, authn: N, blobs: S, settings: LfsSettings, now: i64) -> Self {
        Self {
            authz,
            authn,
            objects: MemLfsObjects::default(),
            locks: MemLocks::default(),
            blobs,
            quota: MemQuota::default(),
            settings,
            now: AtomicI64::new(now),
            repos: Mutex::default(),
            logins: Mutex::default(),
        }
    }

    pub fn add_repo(&self, repo: LfsRepo) {
        let key = format!("{}/{}", repo.repo.info.owner_login, repo.repo.info.name).to_ascii_lowercase();
        self.repos.lock().unwrap().insert(key, repo);
    }
}

impl<Z: Authorizer + 'static, N: Authenticator + 'static, S: BlobStore> LfsBackend for MemLfs<Z, N, S> {
    type Authz = Z;
    type Authn = N;
    type Objects = MemLfsObjects;
    type Locks = MemLocks;
    type Blobs = S;
    type Quota = MemQuota;

    fn authz(&self) -> &Z {
        &self.authz
    }
    fn authn(&self) -> &N {
        &self.authn
    }
    fn objects(&self) -> &MemLfsObjects {
        &self.objects
    }
    fn locks(&self) -> &MemLocks {
        &self.locks
    }
    fn blobs(&self) -> &S {
        &self.blobs
    }
    fn quota(&self) -> &MemQuota {
        &self.quota
    }
    fn settings(&self) -> &LfsSettings {
        &self.settings
    }
    fn now(&self) -> i64 {
        self.now.load(Ordering::SeqCst)
    }
    fn resolve<'a>(&'a self, owner: &'a str, name: &'a str) -> impl Future<Output = Option<LfsRepo>> + Send + 'a {
        let key = format!("{owner}/{name}").to_ascii_lowercase();
        std::future::ready(self.repos.lock().unwrap().get(&key).cloned())
    }
    fn login(&self, actor_id: u64) -> impl Future<Output = Option<String>> + Send + '_ {
        std::future::ready(self.logins.lock().unwrap().get(&actor_id).cloned())
    }
    /// SSH tokens of users act as the user; deploy keys are not modelled.
    fn ssh_principal(&self, subject: crate::token::SshSubject) -> impl Future<Output = Option<gitvault_core::auth::Principal>> + Send + '_ {
        std::future::ready(match subject {
            crate::token::SshSubject::User(id) => Some(gitvault_core::auth::Principal::actor(id)),
            crate::token::SshSubject::DeployKey(_) => None,
        })
    }
}
