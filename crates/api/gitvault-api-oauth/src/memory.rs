//! An in-memory backend for tests and local runs.

use std::collections::HashMap;
use std::sync::Mutex;

use axum::http::HeaderMap;
use serde_json::{json, Map, Value};

use gitvault_api::ApiConfig;
use gitvault_auth::{FixedClock, MemTokenStore};
use gitvault_oauth::memory::{MemOAuthStore, MemRateLimits, MemUsers};
use gitvault_oauth::{OAuthClient, OAuthConfig, OAuthService};

use crate::{OAuthBackend, ScopedInstallation};

/// Header carrying the signed-in user id (stands in for the browser session).
pub const SESSION_HEADER: &str = "x-test-session-user";

/// `(installation id, target, repository ids)`.
pub type CreatedInstallation = (u64, u64, Option<Vec<u64>>);

pub struct MemOAuthBackend {
    pub service: OAuthService<MemOAuthStore, MemTokenStore, MemRateLimits, MemUsers, FixedClock>,
    pub api: ApiConfig,
    /// login → user id.
    pub accounts: HashMap<String, u64>,
    /// (target, repository name) → id.
    pub repositories: HashMap<(u64, String), u64>,
    /// Scoped installations created, with their request.
    pub installations: Mutex<Vec<CreatedInstallation>>,
}

impl MemOAuthBackend {
    pub fn new(now: u64, users: &[(u64, &str)]) -> Self {
        Self {
            service: OAuthService {
                store: MemOAuthStore::new(),
                tokens: MemTokenStore::new(),
                limits: MemRateLimits::new(),
                users: MemUsers::with(users),
                clock: FixedClock::at(now),
                config: OAuthConfig {
                    web_base: "https://gitvault.com".into(),
                    developer_help_url: "https://docs.gitvault.com".into(),
                    contact_url: "https://support.gitvault.com".into(),
                    policy: Default::default(),
                },
            },
            api: ApiConfig { api_base: "https://api.gitvault.com".into(), docs_base: "https://docs.gitvault.com".into() },
            accounts: users.iter().map(|(i, l)| (l.to_string(), *i)).collect(),
            repositories: HashMap::new(),
            installations: Mutex::new(Vec::new()),
        }
    }
}

impl OAuthBackend for MemOAuthBackend {
    type Store = MemOAuthStore;
    type Tokens = MemTokenStore;
    type Limits = MemRateLimits;
    type Users = MemUsers;
    type Clock = FixedClock;

    fn service(&self) -> &OAuthService<MemOAuthStore, MemTokenStore, MemRateLimits, MemUsers, FixedClock> {
        &self.service
    }

    fn api_config(&self) -> &ApiConfig {
        &self.api
    }

    async fn session_user(&self, headers: &HeaderMap, _csrf: Option<&str>) -> Option<u64> {
        headers.get(SESSION_HEADER)?.to_str().ok()?.parse().ok()
    }

    fn user_json(&self, user_id: u64) -> Option<Value> {
        let login = self.accounts.iter().find(|(_, i)| **i == user_id).map(|(l, _)| l.clone())?;
        Some(json!({"login": login, "id": user_id}))
    }

    fn find_target(&self, target_id: Option<u64>, login: Option<&str>) -> Option<u64> {
        match (target_id, login) {
            (Some(id), _) => self.accounts.values().copied().find(|i| *i == id),
            (None, Some(l)) => self.accounts.get(l).copied(),
            _ => None,
        }
    }

    fn repository_ids_by_name(&self, target: u64, names: &[String]) -> Vec<u64> {
        names.iter().filter_map(|n| self.repositories.get(&(target, n.clone())).copied()).collect()
    }

    fn create_scoped_installation(
        &self,
        _client: &OAuthClient,
        _user_id: u64,
        target: u64,
        permissions: Option<&Map<String, Value>>,
        repository_ids: Option<&[u64]>,
    ) -> Result<ScopedInstallation, String> {
        if permissions.is_some_and(|p| p.values().any(|v| !matches!(v.as_str(), Some("read" | "write" | "admin")))) {
            return Err("There is at least one permission action that is not supported. It should be one of: \"read\", \"write\" or \"admin\".".into());
        }
        let mut list = self.installations.lock().unwrap();
        let id = 9000 + list.len() as u64;
        list.push((id, target, repository_ids.map(<[u64]>::to_vec)));
        Ok(ScopedInstallation { id, json: json!({"id": id, "repository_selection": if repository_ids.is_some() { "selected" } else { "all" }}) })
    }
}
