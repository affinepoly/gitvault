//! In-memory backend for tests and local runs.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use gitvault_api::ApiConfig;
use gitvault_core::auth::{Action, AuthError, Authenticator, Authorizer, Decision, Principal};
use gitvault_core::ids::RepoId;
use gitvault_discussions::ids::UserId;
use gitvault_discussions::{DiscussionId, MemDiscussionStore};
use gitvault_timeline::reaction::ReactionCounts;

use crate::{DiscussionRepo, DiscussionsBackend, DiscussionsConfig, ReactionTarget, UserView};

/// Tokens to principals; an unknown token is bad credentials.
#[derive(Default)]
pub struct MemAuthn(pub Mutex<HashMap<String, Principal>>);

impl Authenticator for MemAuthn {
    fn authenticate(&self, credential: Option<&str>) -> Result<Principal, AuthError> {
        match credential {
            None => Ok(Principal::Anonymous),
            Some(t) => self.0.lock().unwrap().get(t).cloned().ok_or(AuthError::BadCredentials),
        }
    }
}

/// `(user, repo)` pairs with read access. Narrowing grants deny unless they
/// permit the action.
#[derive(Default)]
pub struct MemAuthz(pub Mutex<HashSet<(u64, RepoId)>>);

impl Authorizer for MemAuthz {
    fn decide(&self, p: &Principal, action: Action, repo: RepoId) -> Decision {
        let Some(user) = p.actor_id() else { return Decision::Deny };
        if let Some(g) = p.grant() {
            let facts = gitvault_core::auth::RepoFacts { id: repo, public: false, owner_id: 0, owner_is_org: false };
            if !g.permits(action, &facts) {
                return Decision::Deny;
            }
        }
        if action == Action::ReadRefs && self.0.lock().unwrap().contains(&(user, repo)) {
            Decision::Allow
        } else {
            Decision::Deny
        }
    }
}

pub struct MemBackend {
    pub store: MemDiscussionStore,
    pub authn: MemAuthn,
    pub authz: MemAuthz,
    pub config: DiscussionsConfig,
    pub repos: Mutex<HashMap<RepoId, DiscussionRepo>>,
    pub users: Mutex<HashMap<UserId, UserView>>,
    pub reactions: Mutex<HashMap<DiscussionId, ReactionCounts>>,
}

impl Default for MemBackend {
    fn default() -> Self {
        Self {
            store: MemDiscussionStore::new(),
            authn: MemAuthn::default(),
            authz: MemAuthz::default(),
            config: DiscussionsConfig {
                api: ApiConfig { api_base: "https://api.gitvault.test".into(), docs_base: "https://docs.gitvault.test".into() },
                web_base: "https://gitvault.test".into(),
                avatars_base: "https://avatars.gitvault.test".into(),
            },
            repos: Mutex::default(),
            users: Mutex::default(),
            reactions: Mutex::default(),
        }
    }
}

impl DiscussionsBackend for MemBackend {
    type Store = MemDiscussionStore;
    type Authn = MemAuthn;
    type Authz = MemAuthz;

    fn store(&self) -> &MemDiscussionStore {
        &self.store
    }
    fn authn(&self) -> &MemAuthn {
        &self.authn
    }
    fn authz(&self) -> &MemAuthz {
        &self.authz
    }
    fn config(&self) -> &DiscussionsConfig {
        &self.config
    }

    async fn repo(&self, id: RepoId) -> Option<DiscussionRepo> {
        self.repos.lock().unwrap().get(&id).cloned()
    }

    async fn user(&self, id: UserId) -> Option<UserView> {
        self.users.lock().unwrap().get(&id).cloned()
    }

    async fn author_association(&self, _repo: RepoId, _author: Option<UserId>) -> &'static str {
        "NONE"
    }

    async fn reactions(&self, target: ReactionTarget) -> ReactionCounts {
        match target {
            ReactionTarget::Discussion(d) => self.reactions.lock().unwrap().get(&d).cloned().unwrap_or_default(),
            ReactionTarget::Comment(_) => ReactionCounts::default(),
        }
    }

    async fn labels(&self, _discussion: DiscussionId) -> Vec<serde_json::Value> {
        Vec::new()
    }
}
