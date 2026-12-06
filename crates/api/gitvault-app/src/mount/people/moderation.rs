//! `gitvault-api-moderation`: user and organization blocks, interaction
//! limits.
//!
//! Accounts are the core accounts (with accounts' profile names),
//! organization relations the core `MemOrgStore`, repositories the core
//! repository store; blocks and limits are in memory here.
//!
//! `control_access` ([`People::allows`]):
//! - user abilities (blocks, the user's interaction limits): the signed-in
//!   user with a non-narrowing credential. Narrowing credentials are
//!   refused: legacy needs the `user` scope or the `blocking` /
//!   `interaction_limits` user permissions, which the core grant port
//!   cannot answer.
//! - organization abilities: an owner of the organization, non-narrowing
//!   credential (legacy `org_admin`; moderators are not modelled).
//! - repository abilities: the core `AdminRepo` decision: admin, and for
//!   classic tokens `oauth_allows_access?`, as legacy's
//!   `repo_administration_reader` / `repo_interaction_limiter`
//!   (`roles.rb:634-642, 711-717`); fine-grained tokens fail closed.

use std::sync::Arc;

use axum::Router;

use gitvault_api::repos::ReposConfig;
use gitvault_api_accounts::gitvault_users::User;
use gitvault_api_accounts::{user_hash, AccountDetails, UserOpts, UserView};
use gitvault_api_moderation::gitvault_moderation::interaction::RepoRef;
use gitvault_api_moderation::gitvault_moderation::memory::{MemBlocks, MemLimits};
use gitvault_api_moderation::gitvault_moderation::ports::{Directory, OrgRelation};
use gitvault_api_moderation::gitvault_moderation::{
    Account, AccountId, AccountKind, RepoId, Settings, Timestamp,
};
use gitvault_api_moderation::{Ability, ModerationBackend, ModerationLookups};
use gitvault_core::auth::{Action, Authorizer, Credential, Decision, Principal};
use gitvault_core::StorageError;
use gitvault_orgs::{MemberRole, OrgId, OrgStore, Organization, UserId};
use gitvault_repos::model::{AccountKind as CoreKind, Visibility};
use gitvault_repos::store::RepoStore;

use super::accounts::Details;
use super::users::{now_ready, CoreUsers};
use crate::state::{Core, Full};

pub struct Stores {
    /// Shared with gists (`blocked_by`).
    pub blocks: Arc<MemBlocks>,
    pub limits: MemLimits,
    pub people: People,
    pub settings: Settings,
}

impl Stores {
    pub fn new(core: &Arc<Core>, accounts: &super::accounts::Stores) -> Self {
        Self {
            blocks: Arc::default(),
            limits: MemLimits::default(),
            people: People {
                core: core.clone(),
                users: accounts.users.store.clone(),
                details: accounts.details.clone(),
                urls: accounts.config.urls.clone(),
            },
            settings: Settings::default(),
        }
    }
}

/// Accounts, organizations and repositories as moderation sees them.
pub struct People {
    core: Arc<Core>,
    users: CoreUsers,
    details: Details,
    urls: ReposConfig,
}

impl People {
    fn account(&self, u: User) -> Account {
        let kind = if u.account_type.is_organization() {
            AccountKind::Organization
        } else if u.account_type.is_bot() {
            AccountKind::Bot
        } else if u.account_type.is_mannequin() {
            AccountKind::Mannequin
        } else {
            AccountKind::User
        };
        let profile = self.details.profile(u.id.0);
        let mut a = Account::new(u.id.0, u.login.clone(), kind);
        a.name = profile.as_ref().and_then(|p| p.name.clone());
        a.created_at = Timestamp(profile.as_ref().map_or(0, |p| p.created_at));
        a.spammy = u.spammy;
        a.suspended = u.is_suspended();
        a.site_admin = u.site_admin;
        a.enterprise_managed = u.enterprise_managed;
        a
    }

    fn org(&self, id: u64) -> Option<Organization> {
        now_ready(self.core.orgs.get_org(OrgId(id)))?.ok()
    }

    fn is_owner(&self, org: AccountId, user: u64) -> bool {
        self.org(org.0).is_some_and(|o| o.member_role(UserId(user)) == Some(MemberRole::Owner))
    }
}

impl Directory for People {
    async fn account(&self, id: AccountId) -> Result<Option<Account>, StorageError> {
        Ok(self.users.user_now(id.0).map(|u| self.account(u)))
    }

    async fn account_by_login<'a>(&'a self, login: &'a str) -> Result<Option<Account>, StorageError> {
        Ok(self.users.by_login_now(login).map(|u| self.account(u)))
    }

    async fn org_relation(&self, org: AccountId, user: AccountId) -> Result<OrgRelation, StorageError> {
        let member = match self.core.orgs.get_org(OrgId(org.0)).await {
            Ok(o) => o.member_role(UserId(user.0)).is_some(),
            Err(_) => false,
        };
        // Billing managers are not modelled.
        Ok(OrgRelation { member, billing_manager: false })
    }
}

impl ModerationLookups for People {
    fn user_json(&self, user: AccountId) -> Option<String> {
        let u = self.users.user_now(user.0)?;
        let profile = self.details.profile(user.0);
        let opts = UserOpts { view: UserView::Full, plan: false, exclude_email: false, check_email_claimed: false };
        Some(user_hash(&self.urls, &u, profile.as_ref(), opts).to_json())
    }

    fn repository(&self, repo: RepoId) -> Option<RepoRef> {
        let id = gitvault_core::RepoId::new(repo.0)?;
        let r = now_ready(self.core.repos.get(id))?.ok()??;
        r.active.then_some(RepoRef {
            id: repo,
            owner: AccountId(r.owner_id),
            owner_is_org: r.owner_kind == CoreKind::Organization,
            private: r.visibility != Visibility::Public,
        })
    }

    fn allows(&self, p: &Principal, ability: Ability) -> bool {
        let full_user = match p {
            Principal::Actor { id, credential: Credential::Full } => Some(*id),
            _ => None,
        };
        match ability {
            Ability::ReadBlocks
            | Ability::ManageBlocks
            | Ability::ReadUserInteractionLimits
            | Ability::WriteUserInteractionLimits => full_user.is_some(),
            Ability::ReadOrgBlocks(org)
            | Ability::ManageOrgBlocks(org)
            | Ability::ReadOrgInteractionLimits(org)
            | Ability::SetOrgInteractionLimits(org) => full_user.is_some_and(|u| self.is_owner(org, u)),
            Ability::ReadRepoInteractionLimits(repo) | Ability::SetRepoInteractionLimits(repo) => {
                gitvault_core::RepoId::new(repo.0)
                    .is_some_and(|r| self.core.authz.decide(p, Action::AdminRepo, r) == Decision::Allow)
            }
        }
    }
}

impl ModerationBackend for Full {
    type Api = Full;
    type Blocks = MemBlocks;
    type Limits = MemLimits;
    type Directory = People;
    type Lookups = People;

    fn api(&self) -> &Full {
        self
    }
    fn blocks(&self) -> &MemBlocks {
        &self.people.moderation.blocks
    }
    fn limits(&self) -> &MemLimits {
        &self.people.moderation.limits
    }
    fn directory(&self) -> &People {
        &self.people.moderation.people
    }
    fn lookups(&self) -> &People {
        &self.people.moderation.people
    }
    fn settings(&self) -> Settings {
        self.people.moderation.settings
    }
    fn now(&self) -> Timestamp {
        Timestamp(Full::now(self))
    }
}

pub fn routes() -> Router<Arc<Full>> {
    gitvault_api_moderation::routes::<Full>()
}
