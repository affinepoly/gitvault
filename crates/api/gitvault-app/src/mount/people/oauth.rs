//! `gitvault-api-oauth`: the OAuth web flow endpoints (`/login/oauth/*`,
//! `/login/device/code`) and the application token API
//! (`/applications/{client_id}/...`). These handlers authenticate the
//! client themselves ([`gitvault_api_oauth::is_oauth_route`], in the
//! group's `skip_auth`).
//!
//! Tokens are the core token store ([`CoreTokens`]): a token issued here
//! authenticates every other route, and one revoked here stops. Users are
//! the core accounts; clients, accesses, authorizations, refresh tokens and
//! device grants are the domain's in-memory store, whose ids start above
//! 1000 (the core token ids are its access ids).
//!
//! - No browser session exists yet, so the authorize endpoints see a
//!   signed-out user.
//! - Scoped user-to-server tokens (`POST /applications/{client_id}/token/scoped`)
//!   need an installation from the apps domain, which this assembly cannot
//!   create: that request answers 403 with the reason.

use std::sync::Arc;

use axum::http::HeaderMap;
use axum::Router;
use serde_json::{Map, Value};

use gitvault_api::ApiConfig;
use gitvault_api_oauth::gitvault_oauth::memory::{MemOAuthStore, MemRateLimits};
use gitvault_api_oauth::gitvault_oauth::service::OAuthConfig;
use gitvault_api_oauth::gitvault_oauth::{OAuthClient, OAuthService, Users};
use gitvault_api_oauth::{OAuthBackend, ScopedInstallation};
use gitvault_auth::store::StoreError;
use gitvault_auth::token::StoredToken;
use gitvault_auth::{SystemClock, TokenStore};
use gitvault_repos::store::{AccountLookup, RepoStore};

use super::users::{now_ready, CoreUsers};
use crate::state::{Core, Full};

pub type Service = OAuthService<MemOAuthStore, CoreTokens, MemRateLimits, OAuthUsers, SystemClock>;

pub struct Stores {
    pub service: Service,
}

impl Stores {
    pub fn new(core: &Arc<Core>, accounts: &super::accounts::Stores) -> Self {
        Self {
            service: OAuthService {
                store: MemOAuthStore::new(),
                tokens: CoreTokens(core.clone()),
                limits: MemRateLimits::new(),
                users: OAuthUsers(accounts.users.store.clone()),
                clock: SystemClock,
                config: OAuthConfig {
                    web_base: core.config.web_base.clone(),
                    developer_help_url: core.config.docs_base.clone(),
                    contact_url: format!("{}/contact", core.config.web_base),
                    policy: Default::default(),
                },
            },
        }
    }
}

/// The core token store, as the OAuth service's token port.
pub struct CoreTokens(Arc<Core>);

impl TokenStore for CoreTokens {
    fn find_by_hash(&self, hashed: &str) -> Result<Option<StoredToken>, StoreError> {
        self.0.tokens.store().find_by_hash(hashed)
    }
    fn insert(&self, token: StoredToken) -> Result<(), StoreError> {
        self.0.tokens.store().insert(token)
    }
    fn revoke_by_hash(&self, hashed: &str, now: u64) -> Result<bool, StoreError> {
        self.0.tokens.store().revoke_by_hash(hashed, now)
    }
    fn bump(&self, id: u64, now: u64) -> Result<(), StoreError> {
        self.0.tokens.store().bump(id, now)
    }
}

/// Users over the core accounts.
pub struct OAuthUsers(CoreUsers);

impl Users for OAuthUsers {
    fn login(&self, user_id: u64) -> Option<String> {
        self.0.user_now(user_id).map(|u| u.login)
    }
    fn can_authenticate_via_oauth(&self, user_id: u64) -> bool {
        self.0.user_now(user_id).is_some_and(|u| u.account_type.is_user() && !u.is_suspended() && !u.spammy)
    }
}

impl OAuthBackend for Full {
    type Store = MemOAuthStore;
    type Tokens = CoreTokens;
    type Limits = MemRateLimits;
    type Users = OAuthUsers;
    type Clock = SystemClock;

    fn service(&self) -> &Service {
        &self.people.oauth.service
    }
    fn api_config(&self) -> &ApiConfig {
        Full::api_config(self)
    }
    /// No web session yet.
    fn session_user(&self, _headers: &HeaderMap) -> Option<u64> {
        None
    }
    fn user_json(&self, user_id: u64) -> Option<Value> {
        Some(super::simple_user_json(self, user_id)).filter(|v| !v.is_null())
    }
    fn find_target(&self, target_id: Option<u64>, login: Option<&str>) -> Option<u64> {
        match (target_id, login) {
            (Some(id), _) => self.core.accounts.by_id(id).map(|a| a.id),
            (None, Some(l)) => self.core.accounts.by_login(l).map(|a| a.id),
            _ => None,
        }
    }
    fn repository_ids_by_name(&self, target: u64, names: &[String]) -> Vec<u64> {
        names
            .iter()
            .filter_map(|n| now_ready(self.core.repos.find_by_name(target, n))?.ok()?)
            .map(|r| r.id.get())
            .collect()
    }
    fn create_scoped_installation(
        &self,
        _client: &OAuthClient,
        _user_id: u64,
        _target: u64,
        _permissions: Option<&Map<String, Value>>,
        _repository_ids: Option<&[u64]>,
    ) -> Result<ScopedInstallation, String> {
        Err("Scoped installations are not available.".into())
    }
}

pub fn routes() -> Router<Arc<Full>> {
    gitvault_api_oauth::routes::<Full>()
}
