//! Runtime-selected stores for [`crate::app::AppState`]: each type is either
//! the in-memory adapter or the MySQL adapter of one port, chosen when the
//! state is built (`gitvault-server` picks MySQL when it has a URL).
//!
//! Every type implements its port by delegating to the selected variant, so
//! the routes, the authorizer and the authenticator are the same for both.
//! The in-memory variants also keep the inherent setters tests and the
//! development seed use (`MemRepoStore::put`, `MemAccounts::insert`, ...);
//! [`AnyRepos::memory`] and friends give access to them.
//!
//! The sync ports (`AccountLookup`, `AbilityStore`, `gitvault_auth::TokenStore`)
//! are answered by the MySQL adapters with `tokio::task::block_in_place`, so a
//! MySQL-backed state needs a multi-threaded runtime (the server's default).

use std::future::Future;
use std::path::PathBuf;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

use gitvault_auth::{MemTokenStore, StoredToken, TokenStore};
use gitvault_authz::{AbilityStore, CustomRole, MemAbilityStore, OrgRole, RepoFacts, RepoRole, RoleRef};
use gitvault_core::error::StorageError;
use gitvault_core::ids::RepoId;
use gitvault_core::memory::{MemDb, MemReconcile};
use gitvault_core::ports::{OutboxEnvelope, PushRecord, ReconcileQueue, Transactional};
use gitvault_core::refs::UpdateRef;
use gitvault_orgs::{Business, BusinessId, MemOrgStore, OrgError, OrgId, OrgStore, Organization, Team, TeamId};
use gitvault_repos::model::{Account, NetworkId, Repository};
use gitvault_repos::store::{AccountLookup, RepoStore, StoreError as RepoStoreError};
use gitvault_repos::{MemAccounts, MemRepoStore};
use gitvault_store_mysql::accounts::{MysqlAbilityStore, MysqlOrgStore};
use gitvault_store_mysql::credentials::MysqlTokenStore;
use gitvault_store_mysql::jobs::MysqlReconcileQueue;
use gitvault_store_mysql::repos::{DefaultBranchSource, MysqlAccounts, MysqlRepoStore};
use gitvault_store_mysql::MysqlTransactional;

/// Runs a store future to completion from synchronous code.
///
/// In-memory stores answer on the first poll. A MySQL store has to wait for
/// the database: inside a multi-threaded tokio runtime the future is driven
/// with `block_in_place`; anywhere else `None` is returned (callers treat
/// that as "no answer", which denies or reads as missing, never as allowed).
pub fn wait_now<F: Future>(f: F) -> Option<F::Output> {
    let mut f = pin!(f);
    if let Poll::Ready(v) = f.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
        return Some(v);
    }
    let handle = tokio::runtime::Handle::try_current().ok()?;
    if handle.runtime_flavor() != tokio::runtime::RuntimeFlavor::MultiThread {
        return None;
    }
    Some(tokio::task::block_in_place(|| handle.block_on(f)))
}

/// A repository's default branch read from its bare git directory's `HEAD`
/// (`ref: refs/heads/<name>`), which is where legacy keeps it too; MySQL does
/// not store it.
#[derive(Clone, Debug)]
pub struct GitHeads {
    root: PathBuf,
}

impl GitHeads {
    /// Repositories at `<root>/<repo_id>.git` (`gitvault_git::FlatLocator`).
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }
}

impl DefaultBranchSource for GitHeads {
    async fn default_branch(&self, repo: RepoId) -> Option<String> {
        let head = std::fs::read_to_string(self.root.join(format!("{}.git", repo.get())).join("HEAD")).ok()?;
        head.trim().strip_prefix("ref: refs/heads/").filter(|b| !b.is_empty()).map(str::to_owned)
    }
}

macro_rules! delegate {
    ($self:ident, $s:ident => $call:expr) => {
        match $self {
            Self::Memory($s) => $call,
            Self::Mysql($s) => $call,
        }
    };
}

fn report(what: &str, r: Result<(), StorageError>) {
    if let Err(e) = r {
        eprintln!("gitvault: {what} not stored: {e:?}");
    }
}

// ------------------------------------------------------------- repositories

pub enum AnyRepos {
    Memory(MemRepoStore),
    Mysql(MysqlRepoStore<GitHeads>),
}

impl Default for AnyRepos {
    fn default() -> Self {
        Self::Memory(MemRepoStore::new())
    }
}

impl AnyRepos {
    /// The in-memory store, if selected.
    pub fn memory(&self) -> Option<&MemRepoStore> {
        match self {
            Self::Memory(s) => Some(s),
            Self::Mysql(_) => None,
        }
    }

    /// Ids of the repositories persisted before this process started.
    ///
    /// # Returns
    /// Every active repository on MySQL; empty in memory, where nothing
    /// outlives the process.
    pub async fn persisted_ids(&self) -> Vec<RepoId> {
        match self {
            Self::Memory(_) => Vec::new(),
            Self::Mysql(s) => s.active_ids().await.unwrap_or_else(|e| {
                eprintln!("gitvault: cannot list repositories: {e:?}");
                Vec::new()
            }),
        }
    }

    /// Inserts or replaces a row (tests and fixtures): `MemRepoStore::put`.
    /// On MySQL an existing row is updated and a new id goes through the
    /// port's `insert`, which needs an id from `allocate_id`; a failure is
    /// reported on stderr.
    pub fn put(&self, repo: Repository) {
        match self {
            Self::Memory(s) => s.put(repo),
            Self::Mysql(s) => {
                let id = repo.id;
                let r = wait_now(async {
                    match s.get(repo.id).await? {
                        Some(_) => s.update(repo).await,
                        None => s.insert(repo).await,
                    }
                });
                if !matches!(r, Some(Ok(()))) {
                    eprintln!("gitvault: repository {id:?} not stored: {r:?}");
                }
            }
        }
    }
}

impl RepoStore for AnyRepos {
    async fn get(&self, id: RepoId) -> Result<Option<Repository>, RepoStoreError> {
        delegate!(self, s => s.get(id).await)
    }
    async fn find_by_name<'a>(&'a self, owner_id: u64, name: &'a str) -> Result<Option<Repository>, RepoStoreError> {
        delegate!(self, s => s.find_by_name(owner_id, name).await)
    }
    async fn list_by_owner(&self, owner_id: u64) -> Result<Vec<Repository>, RepoStoreError> {
        delegate!(self, s => s.list_by_owner(owner_id).await)
    }
    async fn allocate_id(&self) -> Result<RepoId, RepoStoreError> {
        delegate!(self, s => s.allocate_id().await)
    }
    async fn allocate_network(&self) -> Result<NetworkId, RepoStoreError> {
        delegate!(self, s => s.allocate_network().await)
    }
    async fn insert(&self, repo: Repository) -> Result<(), RepoStoreError> {
        delegate!(self, s => s.insert(repo).await)
    }
    async fn update(&self, repo: Repository) -> Result<(), RepoStoreError> {
        delegate!(self, s => s.update(repo).await)
    }
    async fn add_redirect<'a>(&'a self, from_nwo: &'a str, repo: RepoId) -> Result<(), RepoStoreError> {
        delegate!(self, s => s.add_redirect(from_nwo, repo).await)
    }
    async fn delete_redirects<'a>(&'a self, nwo: &'a str) -> Result<(), RepoStoreError> {
        delegate!(self, s => s.delete_redirects(nwo).await)
    }
    async fn resolve_redirect<'a>(&'a self, nwo: &'a str) -> Result<Option<RepoId>, RepoStoreError> {
        delegate!(self, s => s.resolve_redirect(nwo).await)
    }
    async fn is_retired<'a>(&'a self, owner_login: &'a str, name: &'a str) -> Result<bool, RepoStoreError> {
        delegate!(self, s => s.is_retired(owner_login, name).await)
    }
}

// ----------------------------------------------------------------- accounts

pub enum AnyAccounts {
    Memory(MemAccounts),
    Mysql(MysqlAccounts),
}

impl Default for AnyAccounts {
    fn default() -> Self {
        Self::Memory(MemAccounts::default())
    }
}

impl AnyAccounts {
    pub fn memory(&self) -> Option<&MemAccounts> {
        match self {
            Self::Memory(s) => Some(s),
            Self::Mysql(_) => None,
        }
    }

    /// `MemAccounts::insert`. On MySQL the account rows are the `users` rows
    /// the users store writes, so there is nothing to do.
    pub fn insert(&self, account: Account) {
        if let Self::Memory(s) = self {
            s.insert(account);
        }
    }
}

impl AccountLookup for AnyAccounts {
    fn by_login(&self, login: &str) -> Option<Account> {
        delegate!(self, s => s.by_login(login))
    }
    fn by_id(&self, id: u64) -> Option<Account> {
        delegate!(self, s => s.by_id(id))
    }
}

// ---------------------------------------------------------------- abilities

/// Collaborator, team and organization abilities.
///
/// # Note
/// One per application, behind an `Arc`: the size difference between the
/// variants does not matter, so the in-memory store is not boxed.
#[allow(clippy::large_enum_variant)]
pub enum AnyAbilities {
    Memory(MemAbilityStore),
    Mysql(MysqlAbilityStore),
}

impl Default for AnyAbilities {
    fn default() -> Self {
        Self::Memory(MemAbilityStore::new())
    }
}

impl AnyAbilities {
    pub fn memory(&self) -> Option<&MemAbilityStore> {
        match self {
            Self::Memory(s) => Some(s),
            Self::Mysql(_) => None,
        }
    }

    pub fn mysql(&self) -> Option<&MysqlAbilityStore> {
        match self {
            Self::Memory(_) => None,
            Self::Mysql(s) => Some(s),
        }
    }

    /// `MemAbilityStore::grant_user`, for tests and fixtures: a MySQL
    /// failure is reported on stderr. Request handlers use `try_grant_user`.
    pub fn grant_user(&self, user: u64, repo: RepoId, role: RoleRef) {
        report("grant_user", self.try_grant_user(user, repo, role));
    }

    pub fn add_team_member(&self, team: u64, user: u64) {
        report("add_team_member", self.try_add_team_member(team, user));
    }

    /// Grants a team a role on a repository; a store failure is reported
    /// on stderr.
    ///
    /// # Parameters:
    /// - `team`: the team.
    /// - `repo`: the repository.
    /// - `role`: the role.
    pub fn grant_team(&self, team: u64, repo: RepoId, role: RoleRef) {
        let r = match self {
            Self::Memory(s) => {
                s.grant_team(team, repo, role);
                Ok(())
            }
            Self::Mysql(s) => self.write("grant_team", s.grant_team_async(team, repo, role)),
        };
        report("grant_team", r);
    }

    /// Removes a user's direct grant on a repository; a store failure is
    /// reported on stderr.
    ///
    /// # Parameters:
    /// - `user`: the user.
    /// - `repo`: the repository.
    pub fn revoke_user(&self, user: u64, repo: RepoId) {
        let r = match self {
            Self::Memory(s) => {
                s.revoke_user(user, repo);
                Ok(())
            }
            Self::Mysql(s) => self.write("revoke_user", s.revoke_user_async(user, repo)),
        };
        report("revoke_user", r);
    }

    /// Removes every team's grant on a repository; a store failure is
    /// reported on stderr.
    ///
    /// # Parameters:
    /// - `repo`: the repository.
    pub fn revoke_teams(&self, repo: RepoId) {
        let r = match self {
            Self::Memory(s) => {
                s.revoke_teams(repo);
                Ok(())
            }
            Self::Mysql(s) => self.write("revoke_teams", s.revoke_teams_async(repo)),
        };
        report("revoke_teams", r);
    }

    pub fn set_org_role(&self, user: u64, org: u64, role: OrgRole) {
        report("set_org_role", self.try_set_org_role(user, org, role));
    }

    pub fn set_org_base_permission(&self, org: u64, role: Option<RepoRole>) {
        report("set_org_base_permission", self.try_set_org_base_permission(org, role));
    }

    /// Runs a MySQL write from a synchronous setter.
    fn write(&self, what: &str, f: impl Future<Output = Result<(), StorageError>>) -> Result<(), StorageError> {
        wait_now(f).unwrap_or_else(|| Err(StorageError::Other(format!("{what}: no multi-threaded runtime"))))
    }

    /// A collaborator grant (`MemAbilityStore::grant_user`).
    pub fn try_grant_user(&self, user: u64, repo: RepoId, role: RoleRef) -> Result<(), StorageError> {
        match self {
            Self::Memory(s) => {
                s.grant_user(user, repo, role);
                Ok(())
            }
            Self::Mysql(s) => self.write("grant_user", s.grant_user_async(user, repo, role)),
        }
    }

    pub fn try_add_team_member(&self, team: u64, user: u64) -> Result<(), StorageError> {
        match self {
            Self::Memory(s) => {
                s.add_team_member(team, user);
                Ok(())
            }
            Self::Mysql(s) => self.write("add_team_member", s.add_team_member_async(team, user)),
        }
    }

    pub fn try_set_org_role(&self, user: u64, org: u64, role: OrgRole) -> Result<(), StorageError> {
        match self {
            Self::Memory(s) => {
                s.set_org_role(user, org, role);
                Ok(())
            }
            Self::Mysql(s) => self.write("set_org_role", s.set_org_role_async(user, org, role)),
        }
    }

    /// The org's base repository permission. On MySQL that is the
    /// organization's `default_repository_permission` configuration entry.
    pub fn try_set_org_base_permission(&self, org: u64, role: Option<RepoRole>) -> Result<(), StorageError> {
        match self {
            Self::Memory(s) => {
                s.set_org_base_permission(org, role);
                Ok(())
            }
            Self::Mysql(s) => self.write("set_org_base_permission", s.set_org_base_permission_async(org, role)),
        }
    }
}

impl AbilityStore for AnyAbilities {
    fn repo(&self, repo: RepoId) -> Result<Option<RepoFacts>, gitvault_authz::StoreError> {
        delegate!(self, s => s.repo(repo))
    }
    fn user_grant(&self, user: u64, repo: RepoId) -> Result<Option<RoleRef>, gitvault_authz::StoreError> {
        delegate!(self, s => s.user_grant(user, repo))
    }
    fn team_grant(&self, team: u64, repo: RepoId) -> Result<Option<RoleRef>, gitvault_authz::StoreError> {
        delegate!(self, s => s.team_grant(team, repo))
    }
    fn teams_of(&self, user: u64) -> Result<Vec<u64>, gitvault_authz::StoreError> {
        delegate!(self, s => s.teams_of(user))
    }
    fn parent_team(&self, team: u64) -> Result<Option<u64>, gitvault_authz::StoreError> {
        delegate!(self, s => s.parent_team(team))
    }
    fn org_role(&self, user: u64, org: u64) -> Result<Option<OrgRole>, gitvault_authz::StoreError> {
        delegate!(self, s => s.org_role(user, org))
    }
    fn org_base_permission(&self, org: u64) -> Result<Option<RepoRole>, gitvault_authz::StoreError> {
        delegate!(self, s => s.org_base_permission(org))
    }
    fn custom_role(&self, id: u64) -> Result<Option<CustomRole>, gitvault_authz::StoreError> {
        delegate!(self, s => s.custom_role(id))
    }
    fn user_grant_repos(&self, user: u64) -> Result<Vec<RepoId>, gitvault_authz::StoreError> {
        delegate!(self, s => s.user_grant_repos(user))
    }
    fn orgs_of(&self, user: u64) -> Result<Vec<u64>, gitvault_authz::StoreError> {
        delegate!(self, s => s.orgs_of(user))
    }
    fn repo_grant_users(&self, repo: RepoId) -> Result<Vec<u64>, gitvault_authz::StoreError> {
        delegate!(self, s => s.repo_grant_users(repo))
    }
}

// --------------------------------------------------------------------- orgs

pub enum AnyOrgs {
    Memory(MemOrgStore),
    Mysql(MysqlOrgStore),
}

impl Default for AnyOrgs {
    fn default() -> Self {
        Self::Memory(MemOrgStore::default())
    }
}

impl OrgStore for AnyOrgs {
    async fn create_org<'a>(&'a self, org: &'a Organization) -> Result<(), OrgError> {
        delegate!(self, s => s.create_org(org).await)
    }
    async fn get_org(&self, id: OrgId) -> Result<Organization, OrgError> {
        delegate!(self, s => s.get_org(id).await)
    }
    async fn update_org<'a>(&'a self, org: &'a Organization) -> Result<(), OrgError> {
        delegate!(self, s => s.update_org(org).await)
    }
    async fn list_teams(&self, org: OrgId) -> Result<Vec<Team>, OrgError> {
        delegate!(self, s => s.list_teams(org).await)
    }
    async fn get_team(&self, id: TeamId) -> Result<Team, OrgError> {
        delegate!(self, s => s.get_team(id).await)
    }
    async fn create_team(&self, team: Team) -> Result<Team, OrgError> {
        delegate!(self, s => s.create_team(team).await)
    }
    async fn update_team(&self, team: Team) -> Result<Team, OrgError> {
        delegate!(self, s => s.update_team(team).await)
    }
    async fn create_business<'a>(&'a self, business: &'a Business) -> Result<(), OrgError> {
        delegate!(self, s => s.create_business(business).await)
    }
    async fn get_business(&self, id: BusinessId) -> Result<Business, OrgError> {
        delegate!(self, s => s.get_business(id).await)
    }
    async fn update_business<'a>(&'a self, business: &'a Business) -> Result<(), OrgError> {
        delegate!(self, s => s.update_business(business).await)
    }
}

// ------------------------------------------------------------------- tokens

pub enum AnyTokens {
    Memory(MemTokenStore),
    Mysql(MysqlTokenStore),
}

impl Default for AnyTokens {
    fn default() -> Self {
        Self::Memory(MemTokenStore::new())
    }
}

impl AnyTokens {
    /// The token with this id: `MemTokenStore::get`; on MySQL, `None`
    /// (the store looks tokens up by hash only).
    pub fn get(&self, id: u64) -> Option<StoredToken> {
        match self {
            Self::Memory(s) => s.get(id),
            Self::Mysql(_) => None,
        }
    }
}

impl TokenStore for AnyTokens {
    fn find_by_hash(&self, hashed: &str) -> Result<Option<StoredToken>, gitvault_auth::StoreError> {
        delegate!(self, s => s.find_by_hash(hashed))
    }
    fn insert(&self, token: StoredToken) -> Result<(), gitvault_auth::StoreError> {
        delegate!(self, s => s.insert(token))
    }
    fn revoke_by_hash(&self, hashed: &str, now: u64) -> Result<bool, gitvault_auth::StoreError> {
        delegate!(self, s => s.revoke_by_hash(hashed, now))
    }
    fn bump(&self, id: u64, now: u64) -> Result<(), gitvault_auth::StoreError> {
        delegate!(self, s => s.bump(id, now))
    }
    /// The MySQL store has no user-wide revocation yet, so it keeps the
    /// trait's default and a password reset fails closed there.
    fn revoke_all_for_actor(&self, actor: u64, now: u64) -> Result<u64, gitvault_auth::StoreError> {
        delegate!(self, s => s.revoke_all_for_actor(actor, now))
    }
}

// ------------------------------------------------- ref history and outbox

pub enum AnyTx {
    Memory(MemDb),
    Mysql(MysqlTransactional),
}

impl Default for AnyTx {
    fn default() -> Self {
        Self::Memory(MemDb::default())
    }
}

impl AnyTx {
    pub fn memory(&self) -> Option<&MemDb> {
        match self {
            Self::Memory(s) => Some(s),
            Self::Mysql(_) => None,
        }
    }

    /// The ref update events the in-process relay imports.
    ///
    /// # Note
    /// On MySQL the outbox rows are the worker's to relay
    /// (`gitvault-worker`), so this is empty there and the in-process
    /// relay sees no ref updates.
    ///
    /// # Returns
    /// Every envelope committed so far in memory, or nothing on MySQL.
    pub fn outbox(&self) -> Vec<gitvault_core::outbox::OutboxEnvelope> {
        match self {
            Self::Memory(s) => s.outbox(),
            Self::Mysql(_) => Vec::new(),
        }
    }
}

impl Transactional for AnyTx {
    async fn commit_ref_update<'a>(
        &'a self,
        record: &'a PushRecord,
        outbox: &'a [OutboxEnvelope],
    ) -> Result<(), StorageError> {
        delegate!(self, s => s.commit_ref_update(record, outbox).await)
    }
}

pub enum AnyReconcile {
    Memory(MemReconcile),
    Mysql(MysqlReconcileQueue),
}

impl Default for AnyReconcile {
    fn default() -> Self {
        Self::Memory(MemReconcile::default())
    }
}

impl AnyReconcile {
    pub fn memory(&self) -> Option<&MemReconcile> {
        match self {
            Self::Memory(s) => Some(s),
            Self::Mysql(_) => None,
        }
    }
}

impl ReconcileQueue for AnyReconcile {
    async fn enqueue<'a>(&'a self, cmd: &'a UpdateRef) {
        delegate!(self, s => s.enqueue(cmd).await)
    }
}

/// Repository settings legacy keeps in configuration entries (discussions,
/// merge settings): in memory, or `configuration_entries`.
pub enum AnyRepoSettings {
    Memory(gitvault_repos::MemRepoSettings),
    Mysql(gitvault_store_mysql::repos::MysqlRepoSettings),
}

impl Default for AnyRepoSettings {
    fn default() -> Self {
        Self::Memory(gitvault_repos::MemRepoSettings::default())
    }
}

impl AnyRepoSettings {
    /// The repository's settings.
    ///
    /// # Parameters:
    /// - `repo`: the repository.
    ///
    /// # Returns
    /// The settings; legacy's defaults when none are stored.
    ///
    /// # Errors
    /// A storage error from the MySQL reads.
    pub async fn get(&self, repo: RepoId) -> Result<gitvault_repos::RepoSettings, StorageError> {
        match self {
            Self::Memory(m) => Ok(m.get(repo)),
            Self::Mysql(s) => s.get(repo).await,
        }
    }

    /// Stores the settings.
    ///
    /// # Parameters:
    /// - `repo`: the repository.
    /// - `before`: the settings the change was computed from.
    /// - `after`: the new settings.
    ///
    /// # Errors
    /// A storage error from the MySQL writes.
    pub async fn put(
        &self,
        repo: RepoId,
        before: &gitvault_repos::RepoSettings,
        after: &gitvault_repos::RepoSettings,
    ) -> Result<(), StorageError> {
        match self {
            Self::Memory(m) => {
                m.put(repo, after.clone());
                Ok(())
            }
            Self::Mysql(s) => s.put(repo, before, after).await,
        }
    }
}

/// Releases and the explicit latest release: in memory, or the legacy
/// `releases` and `repository_latest_releases` tables.
pub enum AnyReleases {
    Memory(crate::releases::MemReleases),
    Mysql(gitvault_store_mysql::releases::MysqlReleaseStore),
}

impl Default for AnyReleases {
    fn default() -> Self {
        Self::Memory(crate::releases::MemReleases::default())
    }
}

impl AnyReleases {
    /// The MySQL row of a release.
    fn row(r: crate::releases::Release) -> gitvault_store_mysql::releases::ReleaseRow {
        gitvault_store_mysql::releases::ReleaseRow {
            id: r.id,
            repository_id: r.repo.get(),
            tag_name: r.tag_name,
            pending_tag: r.pending_tag,
            target_commitish: r.target_commitish,
            name: r.name,
            body: r.body,
            draft: r.draft,
            prerelease: r.prerelease,
            author_id: r.author_id,
            created_at: r.created_at,
            updated_at: r.updated_at,
            published_at: r.published_at,
        }
    }

    /// The release of a MySQL row.
    fn release(r: gitvault_store_mysql::releases::ReleaseRow) -> Result<crate::releases::Release, StorageError> {
        Ok(crate::releases::Release {
            id: r.id,
            repo: RepoId::new(r.repository_id).ok_or_else(|| StorageError::Other("releases.repository_id is 0".into()))?,
            tag_name: r.tag_name,
            pending_tag: r.pending_tag,
            target_commitish: r.target_commitish,
            name: r.name,
            body: r.body,
            draft: r.draft,
            prerelease: r.prerelease,
            author_id: r.author_id,
            created_at: r.created_at,
            updated_at: r.updated_at,
            published_at: r.published_at,
        })
    }
}

impl crate::releases::ReleaseStore for AnyReleases {
    async fn list(&self, repo: RepoId) -> Result<Vec<crate::releases::Release>, StorageError> {
        match self {
            Self::Memory(m) => m.list(repo).await,
            Self::Mysql(s) => s.list(repo.get()).await?.into_iter().map(Self::release).collect(),
        }
    }

    async fn get(&self, repo: RepoId, id: u64) -> Result<Option<crate::releases::Release>, StorageError> {
        match self {
            Self::Memory(m) => m.get(repo, id).await,
            Self::Mysql(s) => s.get(repo.get(), id).await?.map(Self::release).transpose(),
        }
    }

    async fn insert(&self, release: crate::releases::Release) -> Result<crate::releases::Release, StorageError> {
        match self {
            Self::Memory(m) => m.insert(release).await,
            Self::Mysql(s) => Self::release(s.insert(Self::row(release)).await?),
        }
    }

    async fn update(&self, release: crate::releases::Release) -> Result<(), StorageError> {
        match self {
            Self::Memory(m) => m.update(release).await,
            Self::Mysql(s) => s.update(&Self::row(release)).await,
        }
    }

    async fn delete(&self, repo: RepoId, id: u64) -> Result<bool, StorageError> {
        match self {
            Self::Memory(m) => m.delete(repo, id).await,
            Self::Mysql(s) => s.delete(repo.get(), id).await,
        }
    }

    async fn latest_id(&self, repo: RepoId) -> Result<Option<u64>, StorageError> {
        match self {
            Self::Memory(m) => m.latest_id(repo).await,
            Self::Mysql(s) => s.latest_id(repo.get()).await,
        }
    }

    async fn set_latest_id(&self, repo: RepoId, id: Option<u64>) -> Result<(), StorageError> {
        match self {
            Self::Memory(m) => m.set_latest_id(repo, id).await,
            Self::Mysql(s) => s.set_latest_id(repo.get(), id).await,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wait_now_outside_a_runtime_answers_ready_futures_only() {
        assert_eq!(wait_now(async { 1 }), Some(1));
        assert_eq!(wait_now(std::future::pending::<()>()), None);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn wait_now_in_a_multi_thread_runtime_waits() {
        let f = async {
            tokio::task::yield_now().await;
            2
        };
        assert_eq!(wait_now(f), Some(2));
    }

    #[test]
    fn git_heads_reads_the_symbolic_head() {
        let t = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(t.path().join("7.git")).unwrap();
        std::fs::write(t.path().join("7.git/HEAD"), "ref: refs/heads/trunk\n").unwrap();
        let heads = GitHeads::new(t.path());
        let read = |id| wait_now(heads.default_branch(RepoId::new(id).unwrap())).unwrap();
        assert_eq!(read(7).as_deref(), Some("trunk"));
        assert_eq!(read(8), None);
    }
}
