//! `gitvault-api-migrations`: organization and user migration exports.
//!
//! Only `export_routes()` is merged. The source import routes
//! (`source_import_routes()`, legacy `porter.rb`, deprecated 404s) are held
//! back with every import path: `gitvault-migrations`' tar reader inflates
//! whole archives in memory without size, entry-count or ratio limits.
//!
//! Accounts and repositories are the core stores; the migration lock is the
//! repository's `locked` flag (plus a record of which locks are migration
//! locks). The export job is only queued (no worker runs it yet).
//!
//! Authorization: `may_export` is the account itself (`user_exporter`:
//! `repo` and `user` on a classic token) or an organization admin
//! (`octoshift_exporter`: `admin:org` and `repo`, never an OAuth app);
//! `may_write_migration` an organization admin with `admin:org`
//! (`org_admin`). Fine-grained tokens and apps are refused (the endpoints
//! are not enabled for granular actors). Organization admins come from the
//! ability store's org owners; repository unlock is `EditRepo`
//! (`repo_administration_writer`).

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use gitvault_api::repos::body::{repository_hash, user_hash, HashOptions, OwnerView};
use gitvault_api::repos::ReposBackend;
use gitvault_api::Backend;
use gitvault_migrations::memory::{MemArchives, MemJobs, MemMigrationStore};
use gitvault_migrations::ports::MigrationRepos;
use gitvault_migrations::{Owner, OwnerKind};
use gitvault_api_migrations::{MigrationSettings, MigrationsBackend};
use gitvault_authz::{AbilityStore, OrgRole};
use gitvault_core::auth::{account, AccountFacts, AccountScope, Action, Authorizer, Decision, Principal};
use gitvault_core::error::StorageError;
use gitvault_core::ids::RepoId;
use gitvault_repos::model::{AccountKind, Repository};
use gitvault_repos::store::{AccountLookup, RepoStore};

use crate::state::{Core, Full};

pub struct Stores {
    pub store: MemMigrationStore,
    pub repos: CoreMigrationRepos,
    pub archives: MemArchives,
    pub jobs: MemJobs,
    pub settings: MigrationSettings,
}

impl Stores {
    pub fn new(core: &Arc<Core>) -> Self {
        Self {
            store: MemMigrationStore::default(),
            repos: CoreMigrationRepos { core: core.clone(), locks: Mutex::default() },
            archives: MemArchives::new(&format!("{}/migrations/archives", core.config.api_base)),
            jobs: MemJobs::default(),
            settings: MigrationSettings::default(),
        }
    }
}

fn storage<E: std::fmt::Debug>(e: E) -> StorageError {
    StorageError::Other(format!("repository store: {e:?}"))
}

/// Repositories from the core store; the migration lock is `locked`.
pub struct CoreMigrationRepos {
    core: Arc<Core>,
    locks: Mutex<HashSet<RepoId>>,
}

impl CoreMigrationRepos {
    async fn set_locked(&self, id: RepoId, locked: bool) -> Result<(), StorageError> {
        if let Some(mut r) = self.core.repos.get(id).await.map_err(storage)? {
            if r.locked != locked {
                r.locked = locked;
                self.core.repos.update(r).await.map_err(storage)?;
            }
        }
        Ok(())
    }
}

impl MigrationRepos for CoreMigrationRepos {
    async fn get(&self, id: RepoId) -> Result<Option<Repository>, StorageError> {
        Ok(self.core.repos.get(id).await.map_err(storage)?.filter(|r| r.active))
    }

    async fn find_for_owner(&self, owner_id: u64, name: &str) -> Result<Option<Repository>, StorageError> {
        self.core.repos.find_by_name(owner_id, name).await.map_err(storage)
    }

    async fn find_by_name_with_owner(&self, nwo: &str) -> Result<Option<Repository>, StorageError> {
        let Some((owner, name)) = nwo.split_once('/') else { return Ok(None) };
        let Some(account) = self.core.accounts.by_login(owner) else { return Ok(None) };
        self.core.repos.find_by_name(account.id, name).await.map_err(storage)
    }

    async fn lock_for_migration(&self, id: RepoId) -> Result<(), StorageError> {
        self.set_locked(id, true).await?;
        self.locks.lock().unwrap().insert(id);
        Ok(())
    }

    async fn locked_on_migration(&self, id: RepoId) -> Result<bool, StorageError> {
        Ok(self.locks.lock().unwrap().contains(&id))
    }

    async fn unlock_excluding_descendants(&self, id: RepoId) -> Result<(), StorageError> {
        let was = self.locks.lock().unwrap().remove(&id);
        if was {
            self.set_locked(id, false).await?;
        }
        Ok(())
    }
}

fn owner_of(core: &Core, id: u64, kind: OwnerKind) -> Option<Owner> {
    let a = core.accounts.by_id(id)?;
    let k = if a.is_org() { OwnerKind::Organization } else { OwnerKind::User };
    (k == kind).then(|| Owner { id: a.id, login: a.login.clone(), kind: k, trade_restricted: false })
}

/// The signed-in person when the credential carries `scope` on the account.
fn scoped_user(p: &Principal, scope: &AccountScope, account: AccountFacts) -> Option<u64> {
    p.person_id().filter(|_| p.has_account_scope(scope, &account))
}

fn org_owner(core: &Core, user: u64, org: u64) -> bool {
    matches!(core.abilities.org_role(user, org), Ok(Some(OrgRole::Owner)))
}

impl MigrationsBackend for Full {
    type Api = Full;
    type Store = MemMigrationStore;
    type Repos = CoreMigrationRepos;
    type Archives = MemArchives;
    type Jobs = MemJobs;

    fn api(&self) -> &Full {
        self
    }
    fn store(&self) -> &MemMigrationStore {
        &self.repo.migrations.store
    }
    fn repos(&self) -> &CoreMigrationRepos {
        &self.repo.migrations.repos
    }
    fn archives(&self) -> &MemArchives {
        &self.repo.migrations.archives
    }
    fn jobs(&self) -> &MemJobs {
        &self.repo.migrations.jobs
    }
    fn settings(&self) -> &MigrationSettings {
        &self.repo.migrations.settings
    }

    async fn organization(&self, id: u64) -> Result<Option<Owner>, StorageError> {
        Ok(owner_of(&self.core, id, OwnerKind::Organization))
    }

    async fn user(&self, id: u64) -> Result<Option<Owner>, StorageError> {
        Ok(owner_of(&self.core, id, OwnerKind::User))
    }

    fn may_export(&self, p: &Principal, owner: &Owner) -> bool {
        match owner.kind {
            OwnerKind::User => scoped_user(p, &account::USER_MIGRATION_EXPORT, AccountFacts { id: owner.id, is_org: false })
                .is_some_and(|id| id == owner.id),
            OwnerKind::Organization => {
                scoped_user(p, &account::ORG_MIGRATION_EXPORT, AccountFacts { id: owner.id, is_org: true })
                    .is_some_and(|id| org_owner(&self.core, id, owner.id))
            }
        }
    }

    fn may_write_migration(&self, p: &Principal, org: &Owner) -> bool {
        scoped_user(p, &account::WRITE_MIGRATION, AccountFacts { id: org.id, is_org: true })
            .is_some_and(|id| org_owner(&self.core, id, org.id))
    }

    fn may_unlock_repo(&self, p: &Principal, repo: &Repository) -> bool {
        <Full as Backend>::authz(self).decide(p, Action::EditRepo, repo.id) == Decision::Allow
    }

    fn owner_json(&self, owner: &Owner) -> String {
        let kind = match owner.kind {
            OwnerKind::Organization => AccountKind::Organization,
            OwnerKind::User => AccountKind::User,
        };
        let view = OwnerView { id: owner.id, login: &owner.login, kind };
        serde_json::to_string(&user_hash(self.repos_config(), &view)).unwrap_or_else(|_| "null".into())
    }

    fn repository_json(&self, repo: &Repository) -> String {
        serde_json::to_string(&repository_hash(self.repos_config(), repo, HashOptions::default()))
            .unwrap_or_else(|_| "null".into())
    }

    fn new_guid(&self) -> String {
        super::new_uuid(self)
    }

    fn now(&self) -> i64 {
        Full::now(self)
    }
}
