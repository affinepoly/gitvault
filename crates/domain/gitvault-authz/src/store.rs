//! `AbilityStore` port and in-memory adapter.
//!
//! Legacy stores everything in the `abilities` table as
//! `(actor_type, actor_id, action, subject_type, subject_id, priority, parent_id)`
//! (packages/app_security/app/models/ability.rb:51-81) plus role tables.
//! The port exposes the facts the resolver needs, already typed.

use std::collections::{HashMap, HashSet};
use std::sync::RwLock;

use gitvault_core::RepoId;

use crate::role::{CustomRole, RepoRole, RoleRef};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Owner {
    User(u64),
    Org(u64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Visibility {
    Public,
    Private,
}

/// Repository facts that affect authorization.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RepoFacts {
    pub owner: Owner,
    pub visibility: Visibility,
    /// `archived?` makes the repo read-only (repository.rb:1818-1824).
    pub archived: bool,
    /// Any lock (`locked`, `locked_on_migration?`, `access.disabled?`) makes
    /// the repo non-writable (repository.rb:1819).
    pub locked: bool,
}

/// Organization role of a user. Org owners hold an `admin` ability on the org
/// subject; members hold `read` (ability.rb:302-313 checks `action = admin` on
/// the owning org).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum OrgRole {
    Member,
    Owner,
}

/// Read-side port. Implementations must be consistent snapshots; a failed read
/// should surface as `Err`, which the authorizer turns into a deny.
pub trait AbilityStore: Send + Sync {
    fn repo(&self, repo: RepoId) -> Result<Option<RepoFacts>, StoreError>;
    /// Direct collaborator grant: user -> repo.
    fn user_grant(&self, user: u64, repo: RepoId) -> Result<Option<RoleRef>, StoreError>;
    /// Direct team grant: team -> repo.
    fn team_grant(&self, team: u64, repo: RepoId) -> Result<Option<RoleRef>, StoreError>;
    /// Teams the user is a direct member of.
    fn teams_of(&self, user: u64) -> Result<Vec<u64>, StoreError>;
    /// Parent team, if nested (legacy `Team::Nested`, packages/orgs/app/models/team/nested.rb).
    fn parent_team(&self, team: u64) -> Result<Option<u64>, StoreError>;
    fn org_role(&self, user: u64, org: u64) -> Result<Option<OrgRole>, StoreError>;
    /// Org base permission (`default_repository_permission`); `None` is `:none`.
    fn org_base_permission(&self, org: u64) -> Result<Option<RepoRole>, StoreError>;
    fn custom_role(&self, id: u64) -> Result<Option<CustomRole>, StoreError>;
    /// Repositories the user holds a direct collaborator grant on (the
    /// `:direct` part of `User#associated_repository_ids`), ascending.
    fn user_grant_repos(&self, user: u64) -> Result<Vec<RepoId>, StoreError>;
    /// Organizations the user is a member or owner of, ascending.
    fn orgs_of(&self, user: u64) -> Result<Vec<u64>, StoreError>;
    /// Users holding a direct collaborator grant on the repository (the
    /// repository's `member_ids`), ascending.
    fn repo_grant_users(&self, repo: RepoId) -> Result<Vec<u64>, StoreError>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoreError(pub String);

#[derive(Default)]
struct State {
    repos: HashMap<RepoId, RepoFacts>,
    user_grants: HashMap<(u64, RepoId), RoleRef>,
    team_grants: HashMap<(u64, RepoId), RoleRef>,
    team_members: HashMap<u64, HashSet<u64>>,
    team_parent: HashMap<u64, u64>,
    org_roles: HashMap<(u64, u64), OrgRole>,
    org_base: HashMap<u64, RepoRole>,
    custom_roles: HashMap<u64, CustomRole>,
}

/// In-memory adapter for tests and local runs.
#[derive(Default)]
pub struct MemAbilityStore {
    s: RwLock<State>,
}

impl MemAbilityStore {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn put_repo(&self, repo: RepoId, facts: RepoFacts) {
        self.s.write().unwrap().repos.insert(repo, facts);
    }
    pub fn grant_user(&self, user: u64, repo: RepoId, role: RoleRef) {
        self.s.write().unwrap().user_grants.insert((user, repo), role);
    }
    pub fn grant_team(&self, team: u64, repo: RepoId, role: RoleRef) {
        self.s.write().unwrap().team_grants.insert((team, repo), role);
    }
    /// Removes the user's direct grant on the repository.
    pub fn revoke_user(&self, user: u64, repo: RepoId) {
        self.s.write().unwrap().user_grants.remove(&(user, repo));
    }
    /// Removes every team's grant on the repository.
    pub fn revoke_teams(&self, repo: RepoId) {
        self.s.write().unwrap().team_grants.retain(|(_, r), _| *r != repo);
    }
    pub fn add_team_member(&self, team: u64, user: u64) {
        self.s.write().unwrap().team_members.entry(user).or_default().insert(team);
    }
    pub fn set_parent_team(&self, team: u64, parent: u64) {
        self.s.write().unwrap().team_parent.insert(team, parent);
    }
    pub fn set_org_role(&self, user: u64, org: u64, role: OrgRole) {
        self.s.write().unwrap().org_roles.insert((user, org), role);
    }
    pub fn set_org_base_permission(&self, org: u64, role: Option<RepoRole>) {
        let mut s = self.s.write().unwrap();
        match role {
            Some(r) => s.org_base.insert(org, r),
            None => s.org_base.remove(&org),
        };
    }
    pub fn put_custom_role(&self, role: CustomRole) {
        self.s.write().unwrap().custom_roles.insert(role.id, role);
    }

    fn read(&self) -> Result<std::sync::RwLockReadGuard<'_, State>, StoreError> {
        self.s.read().map_err(|_| StoreError("poisoned".into()))
    }
}

impl AbilityStore for MemAbilityStore {
    fn repo(&self, repo: RepoId) -> Result<Option<RepoFacts>, StoreError> {
        Ok(self.read()?.repos.get(&repo).copied())
    }
    fn user_grant(&self, user: u64, repo: RepoId) -> Result<Option<RoleRef>, StoreError> {
        Ok(self.read()?.user_grants.get(&(user, repo)).copied())
    }
    fn team_grant(&self, team: u64, repo: RepoId) -> Result<Option<RoleRef>, StoreError> {
        Ok(self.read()?.team_grants.get(&(team, repo)).copied())
    }
    fn teams_of(&self, user: u64) -> Result<Vec<u64>, StoreError> {
        let mut v: Vec<u64> = self
            .read()?
            .team_members
            .get(&user)
            .map(|t| t.iter().copied().collect())
            .unwrap_or_default();
        v.sort_unstable();
        Ok(v)
    }
    fn parent_team(&self, team: u64) -> Result<Option<u64>, StoreError> {
        Ok(self.read()?.team_parent.get(&team).copied())
    }
    fn org_role(&self, user: u64, org: u64) -> Result<Option<OrgRole>, StoreError> {
        Ok(self.read()?.org_roles.get(&(user, org)).copied())
    }
    fn org_base_permission(&self, org: u64) -> Result<Option<RepoRole>, StoreError> {
        Ok(self.read()?.org_base.get(&org).copied())
    }
    fn custom_role(&self, id: u64) -> Result<Option<CustomRole>, StoreError> {
        Ok(self.read()?.custom_roles.get(&id).cloned())
    }
    fn user_grant_repos(&self, user: u64) -> Result<Vec<RepoId>, StoreError> {
        let mut v: Vec<RepoId> =
            self.read()?.user_grants.keys().filter(|(u, _)| *u == user).map(|(_, r)| *r).collect();
        v.sort_unstable();
        Ok(v)
    }
    fn orgs_of(&self, user: u64) -> Result<Vec<u64>, StoreError> {
        let mut v: Vec<u64> = self.read()?.org_roles.keys().filter(|(u, _)| *u == user).map(|(_, o)| *o).collect();
        v.sort_unstable();
        Ok(v)
    }
    fn repo_grant_users(&self, repo: RepoId) -> Result<Vec<u64>, StoreError> {
        let mut v: Vec<u64> =
            self.read()?.user_grants.keys().filter(|(_, r)| *r == repo).map(|(u, _)| *u).collect();
        v.sort_unstable();
        Ok(v)
    }
}
