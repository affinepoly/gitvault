//! `gitvault-api-gists`: gists, stars, forks, comments.
//!
//! Users ([`GistPeople`]) are the core accounts with the users domain's
//! emails, and blocks are moderation's block store. Authentication is the
//! core token authenticator. Gist rows, gist repositories and their refs
//! are the domain's in-memory adapters (`MemGistStore`, `MemGistGit`, and
//! `UpdateRefService` over in-memory core adapters authorized by gist
//! ownership): gist repositories are not repositories of the core store,
//! and the git CLI adapter would share its directory and id space.
//!
//! Writes by narrowing credentials ([`GistCreds`]) are refused: legacy
//! needs the `gist` scope or the `gists: write` user permission, and the
//! principal does not carry account scopes.

use std::sync::Arc;

use axum::Router;

use gitvault_api_accounts::gitvault_users::EmailState;
use gitvault_api_gists::gitvault_gists::memory::{mem_refs, MemGistGit, MemGistRefs, MemGistStore};
use gitvault_api_gists::gitvault_gists::model::GistUser;
use gitvault_api_gists::gitvault_gists::ports::{GistCredentials, GistUsers, SystemClock};
use gitvault_api_gists::gitvault_gists::GistService;
use gitvault_api_gists::{GistsBackend, GistsConfig, Service};
use gitvault_api_moderation::gitvault_moderation::memory::MemBlocks;
use gitvault_api_moderation::gitvault_moderation::ports::BlockStore;
use gitvault_api_moderation::gitvault_moderation::{AccountId, Timestamp};
use gitvault_auth::{MemTokenStore, TokenAuthenticator};
use gitvault_core::auth::{Credential, Principal};
use gitvault_repos::store::AccountLookup;

use super::users::CoreUsers;
use crate::state::{Core, Full};

pub type GistsService = GistService<MemGistStore, MemGistGit, MemGistRefs<MemGistStore>, GistPeople, GistCreds, SystemClock>;

pub struct Stores {
    pub service: GistsService,
    pub config: GistsConfig,
}

impl Stores {
    pub fn new(core: &Arc<Core>, accounts: &super::accounts::Stores, moderation: &super::moderation::Stores) -> Self {
        let web = core.config.web_base.trim_end_matches('/');
        let (scheme, host) = web.split_once("://").unwrap_or(("https", web));
        let raw_host = match host.rsplit_once('.') {
            Some((name, tld)) => format!("{name}usercontent.{tld}"),
            None => format!("{host}usercontent"),
        };
        let store = MemGistStore::default();
        Self {
            service: GistService {
                refs: mem_refs(store.clone()),
                store,
                git: MemGistGit::default(),
                users: GistPeople {
                    core: core.clone(),
                    users: accounts.users.store.clone(),
                    blocks: moderation.blocks.clone(),
                    stealth_host: format!("users.noreply.{host}"),
                },
                creds: GistCreds,
                clock: SystemClock,
            },
            config: GistsConfig {
                api_base: core.config.api_base.clone(),
                docs_base: core.config.docs_base.clone(),
                web_base: core.config.web_base.clone(),
                avatars_base: core.config.avatars_base.clone(),
                gist_base: format!("{scheme}://gist.{host}"),
                gist_raw_base: format!("{scheme}://gist.{raw_host}"),
            },
        }
    }
}

/// Gist users over the core accounts, users' emails and moderation blocks.
pub struct GistPeople {
    core: Arc<Core>,
    users: CoreUsers,
    blocks: Arc<MemBlocks>,
    stealth_host: String,
}

impl GistPeople {
    fn user_now(&self, id: u64) -> Option<GistUser> {
        let u = self.users.user_now(id)?;
        let account = self.core.accounts.by_id(id)?;
        let verified = self.users.emails_now(id).iter().any(|e| e.state == EmailState::Verified);
        Some(GistUser {
            id,
            email: format!("{id}+{}@{}", u.login, self.stealth_host),
            login: u.login,
            default_branch: Some(account.default_new_repo_branch).filter(|b| !b.is_empty()),
            verified_email: verified,
        })
    }
}

impl GistUsers for GistPeople {
    async fn user(&self, id: u64) -> Option<GistUser> {
        self.user_now(id)
    }

    async fn by_email(&self, email: &str) -> Option<GistUser> {
        let owner = self.users.all_emails_now().into_iter().find(|e| e.email.eq_ignore_ascii_case(email)).map(|e| e.user_id.0);
        match owner {
            Some(id) => self.user_now(id),
            // The commit author address of gist commits.
            None => {
                let (local, host) = email.split_once('@')?;
                let id: u64 = local.split_once('+')?.0.parse().ok()?;
                (host.eq_ignore_ascii_case(&self.stealth_host)).then(|| self.user_now(id)).flatten()
            }
        }
    }

    async fn blocked_by(&self, user_id: u64, owner_id: u64) -> bool {
        let now = Timestamp(
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64),
        );
        // An unreadable block store reads as blocked (fail closed).
        self.blocks.get(AccountId(owner_id), AccountId(user_id), now).await.map_or(true, |b| b.is_some())
    }
}

/// See the module docs: only non-narrowing credentials write gists.
pub struct GistCreds;

impl GistCredentials for GistCreds {
    fn may_write_gists(&self, principal: &Principal) -> bool {
        matches!(principal, Principal::Actor { credential: Credential::Full, .. })
    }
}

impl GistsBackend for Full {
    type Store = MemGistStore;
    type Git = MemGistGit;
    type Refs = MemGistRefs<MemGistStore>;
    type Users = GistPeople;
    type Creds = GistCreds;
    type Clock = SystemClock;
    type Authn = TokenAuthenticator<MemTokenStore>;

    fn gists(&self) -> &Service<Self> {
        &self.people.gists.service
    }
    fn authn(&self) -> &Self::Authn {
        &self.core.tokens
    }
    fn gists_config(&self) -> &GistsConfig {
        &self.people.gists.config
    }
}

pub fn routes() -> Router<Arc<Full>> {
    gitvault_api_gists::routes::<Full>()
}
