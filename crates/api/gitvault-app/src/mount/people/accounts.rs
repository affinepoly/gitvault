//! `gitvault-api-accounts`: users, emails, organizations, memberships,
//! teams and repository collaborators.
//!
//! Users are [`CoreUsers`] (the core accounts), organizations and teams the
//! core `MemOrgStore`, grants the core ability store (with repository facts from the core
//! repositories), decisions the core
//! authorizer and authentication the core token authenticator: what this
//! API writes (memberships, teams) is what repository authorization reads.

use std::sync::Arc;

use axum::Router;

use gitvault_api::repos::ReposBackend;
use gitvault_users::{EmailPolicy, LoginPolicy, UsersService};
use gitvault_api_accounts::{AccountDetails, AccountsBackend, AccountsConfig, MemDetails, Profile, TeamDetails};
use gitvault_api::app::{AppAuthz, RepoAbilities};
use gitvault_auth::{MemTokenStore, TokenAuthenticator};
use gitvault_orgs::MemOrgStore;
use gitvault_repos::MemRepoStore;

use super::users::CoreUsers;
use crate::state::{Core, Full};

/// Profiles and team attributes, on the wall clock. Clones share the rows.
#[derive(Clone)]
pub struct Details(pub Arc<MemDetails>);

impl AccountDetails for Details {
    fn profile(&self, account: u64) -> Option<Profile> {
        self.0.profile(account)
    }
    fn team(&self, team: u64) -> Option<TeamDetails> {
        self.0.team(team)
    }
    fn put_team(&self, team: u64, details: TeamDetails) {
        self.0.put_team(team, details)
    }
    fn next_team_id(&self) -> u64 {
        self.0.next_team_id()
    }
    fn now(&self) -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64)
    }
}

pub struct Stores {
    /// The core grants, with repository facts from the core repositories
    /// (as the core authorizer reads them).
    pub abilities: RepoAbilities<MemRepoStore>,
    pub users: UsersService<CoreUsers>,
    pub details: Details,
    pub config: AccountsConfig,
}

impl Stores {
    pub fn new(core: &Arc<Core>) -> Self {
        Self {
            abilities: RepoAbilities { repos: core.repos.clone(), abilities: core.abilities.clone() },
            // The stealth host follows the web base, as commit identities do.
            users: UsersService::new(
                CoreUsers::new(core.clone()),
                LoginPolicy::DOTCOM,
                EmailPolicy {
                    stealth_email_host_name: gitvault_users::commit_identity::stealth_email_host(&core.config.web_base),
                    ..EmailPolicy::default()
                },
            ),
            details: Details(Arc::new(MemDetails::new(0))),
            config: AccountsConfig {
                urls: <Core as ReposBackend>::repos_config(core).clone(),
                stealth_email_enabled: true,
                bypass_org_invites: false,
            },
        }
    }
}

impl AccountsBackend for Full {
    type Users = CoreUsers;
    type Orgs = MemOrgStore;
    type Abilities = RepoAbilities<MemRepoStore>;
    type Authz = AppAuthz;
    type Authn = TokenAuthenticator<MemTokenStore>;
    type Details = Details;

    fn users(&self) -> &UsersService<CoreUsers> {
        &self.people.accounts.users
    }
    fn orgs(&self) -> &MemOrgStore {
        &self.core.orgs
    }
    fn abilities(&self) -> &RepoAbilities<MemRepoStore> {
        &self.people.accounts.abilities
    }
    fn authz(&self) -> &AppAuthz {
        &self.core.authz
    }
    fn authn(&self) -> &Self::Authn {
        &self.core.tokens
    }
    fn details(&self) -> &Details {
        &self.people.accounts.details
    }
    fn config(&self) -> &AccountsConfig {
        &self.people.accounts.config
    }
    /// From the core repository store (in memory, so always ready).
    fn repo_counts(&self, account: u64, organization: bool) -> Option<gitvault_repos::RepoCounts> {
        use gitvault_repos::store::RepoStore;
        use std::future::Future;
        use std::task::{Context, Poll, Waker};
        let f = std::pin::pin!(self.core.repos.list_by_owner(account));
        match f.poll(&mut Context::from_waker(Waker::noop())) {
            Poll::Ready(Ok(owned)) => Some(gitvault_repos::counts::repository_counts(&owned, organization)),
            _ => None,
        }
    }
}

pub fn routes() -> Router<Arc<Full>> {
    gitvault_api_accounts::routes::<Full>()
}
