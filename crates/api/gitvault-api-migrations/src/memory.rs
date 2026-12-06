//! An in-memory backend for tests.

use std::collections::HashMap;
use std::future::{ready, Future};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use gitvault_core::auth::Principal;
use gitvault_core::error::StorageError;
use gitvault_migrations::memory::{MemArchives, MemJobs, MemMigrationRepos, MemMigrationStore};
use gitvault_migrations::{Owner, OwnerKind};
use gitvault_repos::model::Repository;

use crate::json::{raw, Obj};
use crate::{MigrationSettings, MigrationsBackend};

/// Accounts and grants in maps; owner and repository hashes are reduced
/// forms of `simple_user_hash` and `simple_repository_hash`.
pub struct MemMigrations<A> {
    pub api: A,
    pub store: MemMigrationStore,
    pub repos: MemMigrationRepos,
    pub archives: MemArchives,
    pub jobs: MemJobs,
    pub settings: MigrationSettings,
    pub accounts: Mutex<HashMap<u64, Owner>>,
    /// `(user, org)`: organization admins.
    pub org_admins: Mutex<Vec<(u64, u64)>>,
    /// `(user, repo id)`: repository admins.
    pub repo_admins: Mutex<Vec<(u64, u64)>>,
    guids: AtomicU64,
    pub clock: AtomicU64,
}

impl<A> MemMigrations<A> {
    pub fn new(api: A) -> Self {
        Self {
            api,
            store: MemMigrationStore::default(),
            repos: MemMigrationRepos::default(),
            archives: MemArchives::new("https://storage.test"),
            jobs: MemJobs::default(),
            settings: MigrationSettings::default(),
            accounts: Mutex::default(),
            org_admins: Mutex::default(),
            repo_admins: Mutex::default(),
            guids: AtomicU64::new(0),
            clock: AtomicU64::new(1_700_000_000),
        }
    }

    pub fn add_account(&self, o: Owner) {
        self.accounts.lock().unwrap().insert(o.id, o);
    }
}

fn kind(id: u64, accounts: &HashMap<u64, Owner>) -> Option<OwnerKind> {
    accounts.get(&id).map(|o| o.kind)
}

impl<A: gitvault_api::Backend> MigrationsBackend for MemMigrations<A> {
    type Api = A;
    type Store = MemMigrationStore;
    type Repos = MemMigrationRepos;
    type Archives = MemArchives;
    type Jobs = MemJobs;

    fn api(&self) -> &A {
        &self.api
    }
    fn store(&self) -> &MemMigrationStore {
        &self.store
    }
    fn repos(&self) -> &MemMigrationRepos {
        &self.repos
    }
    fn archives(&self) -> &MemArchives {
        &self.archives
    }
    fn jobs(&self) -> &MemJobs {
        &self.jobs
    }
    fn settings(&self) -> &MigrationSettings {
        &self.settings
    }

    fn organization(&self, id: u64) -> impl Future<Output = Result<Option<Owner>, StorageError>> + Send + '_ {
        let a = self.accounts.lock().unwrap();
        ready(Ok(a.get(&id).filter(|o| o.kind == OwnerKind::Organization).cloned()))
    }

    fn user(&self, id: u64) -> impl Future<Output = Result<Option<Owner>, StorageError>> + Send + '_ {
        let a = self.accounts.lock().unwrap();
        ready(Ok(a.get(&id).filter(|o| o.kind == OwnerKind::User).cloned()))
    }

    fn may_export(&self, p: &Principal, owner: &Owner) -> bool {
        let Principal::Actor { id, .. } = p else { return false };
        match owner.kind {
            OwnerKind::User => *id == owner.id,
            OwnerKind::Organization => self.org_admins.lock().unwrap().contains(&(*id, owner.id)),
        }
    }

    fn may_write_migration(&self, p: &Principal, org: &Owner) -> bool {
        let Principal::Actor { id, .. } = p else { return false };
        self.org_admins.lock().unwrap().contains(&(*id, org.id))
    }

    fn may_unlock_repo(&self, p: &Principal, repo: &Repository) -> bool {
        let Principal::Actor { id, .. } = p else { return false };
        *id == repo.owner_id
            && kind(repo.owner_id, &self.accounts.lock().unwrap()) == Some(OwnerKind::User)
            || self.repo_admins.lock().unwrap().contains(&(*id, repo.id.get()))
    }

    fn owner_json(&self, o: &Owner) -> String {
        let base = &self.api.config().api_base;
        let body = Obj::default()
            .set("login", &o.login)
            .set("id", &o.id)
            .set("url", &format!("{base}/users/{}", o.login))
            .set("type", if o.kind == OwnerKind::Organization { "Organization" } else { "User" })
            .set("site_admin", &false);
        raw(&body).get().to_owned()
    }

    fn repository_json(&self, r: &Repository) -> String {
        let base = &self.api.config().api_base;
        let body = Obj::default()
            .set("id", &r.id.get())
            .set("name", &r.name)
            .set("full_name", &r.name_with_owner())
            .set("private", &r.visibility.is_private())
            .set("url", &format!("{base}/repos/{}", r.name_with_owner()));
        raw(&body).get().to_owned()
    }

    fn new_guid(&self) -> String {
        let n = self.guids.fetch_add(1, Ordering::SeqCst) + 1;
        format!("00000000-0000-0000-0000-{n:012}")
    }

    fn now(&self) -> i64 {
        self.clock.load(Ordering::SeqCst) as i64
    }
}
