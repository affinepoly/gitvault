//! An in-memory [`AccountsBackend`] for tests and local runs.

use std::sync::Arc;

use gitvault_api::repos::ReposConfig;
use gitvault_authz::{
    AbilityAuthorizer, AbilityStore, CustomRole, MemAbilityStore, OrgRole, RepoFacts, RepoRole, RoleRef, StoreError,
};
use gitvault_core::auth::CredentialAuthorizer;
use gitvault_core::memory::MemTokens;
use gitvault_core::RepoId;
use gitvault_orgs::MemOrgStore;
use gitvault_users::{EmailPolicy, LoginPolicy, MemUserStore, UsersService};

use crate::details::MemDetails;
use crate::{AccountsBackend, AccountsConfig};

/// One `MemAbilityStore` shared by the authorizer and the handlers.
#[derive(Clone, Default)]
pub struct SharedAbilities(pub Arc<MemAbilityStore>);

impl AbilityStore for SharedAbilities {
    fn repo(&self, repo: RepoId) -> Result<Option<RepoFacts>, StoreError> {
        self.0.repo(repo)
    }
    fn user_grant(&self, user: u64, repo: RepoId) -> Result<Option<RoleRef>, StoreError> {
        self.0.user_grant(user, repo)
    }
    fn team_grant(&self, team: u64, repo: RepoId) -> Result<Option<RoleRef>, StoreError> {
        self.0.team_grant(team, repo)
    }
    fn teams_of(&self, user: u64) -> Result<Vec<u64>, StoreError> {
        self.0.teams_of(user)
    }
    fn parent_team(&self, team: u64) -> Result<Option<u64>, StoreError> {
        self.0.parent_team(team)
    }
    fn org_role(&self, user: u64, org: u64) -> Result<Option<OrgRole>, StoreError> {
        self.0.org_role(user, org)
    }
    fn org_base_permission(&self, org: u64) -> Result<Option<RepoRole>, StoreError> {
        self.0.org_base_permission(org)
    }
    fn custom_role(&self, id: u64) -> Result<Option<CustomRole>, StoreError> {
        self.0.custom_role(id)
    }
    fn user_grant_repos(&self, user: u64) -> Result<Vec<RepoId>, StoreError> {
        self.0.user_grant_repos(user)
    }
    fn orgs_of(&self, user: u64) -> Result<Vec<u64>, StoreError> {
        self.0.orgs_of(user)
    }
    fn repo_grant_users(&self, repo: RepoId) -> Result<Vec<u64>, StoreError> {
        self.0.repo_grant_users(repo)
    }
}

pub type MemAuthz = CredentialAuthorizer<AbilityAuthorizer<SharedAbilities>, AbilityAuthorizer<SharedAbilities>>;

pub struct MemAccounts {
    pub users: UsersService<MemUserStore>,
    pub orgs: MemOrgStore,
    pub abilities: SharedAbilities,
    pub authz: MemAuthz,
    pub authn: MemTokens,
    pub details: MemDetails,
    pub config: AccountsConfig,
}

impl MemAccounts {
    pub fn new(config: AccountsConfig, now: i64) -> Self {
        let abilities = SharedAbilities::default();
        let authz = CredentialAuthorizer::new(
            AbilityAuthorizer::new(abilities.clone()),
            AbilityAuthorizer::new(abilities.clone()),
        );
        Self {
            users: UsersService::new(MemUserStore::new(), LoginPolicy::DOTCOM, EmailPolicy::default()),
            orgs: MemOrgStore::default(),
            abilities,
            authz,
            authn: MemTokens::default(),
            details: MemDetails::new(now),
            config,
        }
    }

    /// Dotcom-like settings under the given bases.
    pub fn config(api_base: &str, web_base: &str, docs_base: &str) -> AccountsConfig {
        AccountsConfig {
            urls: ReposConfig {
                api_base: api_base.into(),
                docs_base: docs_base.into(),
                web_base: web_base.into(),
                avatars_base: "https://avatars.gitvault.test".into(),
                ssh_base: None,
            },
            stealth_email_enabled: true,
            bypass_org_invites: false,
        }
    }
}

impl AccountsBackend for MemAccounts {
    type Users = MemUserStore;
    type Orgs = MemOrgStore;
    type Abilities = SharedAbilities;
    type Authz = MemAuthz;
    type Authn = MemTokens;
    type Details = MemDetails;

    fn users(&self) -> &UsersService<MemUserStore> {
        &self.users
    }
    fn orgs(&self) -> &MemOrgStore {
        &self.orgs
    }
    fn abilities(&self) -> &SharedAbilities {
        &self.abilities
    }
    fn authz(&self) -> &MemAuthz {
        &self.authz
    }
    fn authn(&self) -> &MemTokens {
        &self.authn
    }
    fn details(&self) -> &MemDetails {
        &self.details
    }
    fn config(&self) -> &AccountsConfig {
        &self.config
    }
}
