//! `gitvault-api-actions`: workflows, runs, jobs, artifacts, repository
//! secrets and variables, runners and Actions settings, served from
//! in-memory stores ([`gitvault_api_actions::store_routes`]).
//!
//! Authorization is the core's: `ReadActions` / `WriteActions`,
//! `ReadSecrets` / `WriteSecrets`, `ReadVariables` / `WriteVariables`,
//! `ReadEnvironments` / `WriteEnvironments` (environment credentials), and
//! `AdminRepo` for runners and settings, through [`Full`]'s `AppAuthz`
//! (credentials narrow; a granular denial answers with its 403 message).
//!
//! Secrets: the public key is a per-repository X25519 key from
//! [`RepoSecretKeys`] (random, never shared between repositories). Values
//! are stored as received (the sealed box, packed with the key id) and no
//! response carries them. The private half is not kept: nothing in this
//! build opens a secret (no runner is served), so a stored value can be
//! read by no one.
//!
//! Held back (not routed, so 404):
//! - workflow dispatch and approve / rerun / retry / rerun-failed-jobs /
//!   cancel / force-cancel: they call Launch, which has no adapter
//!   ([`NoServices`] refuses, should they be routed);
//! - runner registration and removal tokens: the only signer is the
//!   unsigned `user:scope:expiry` fake; [`NoServices`] signs nothing;
//! - run log downloads: the results service has no adapter, and
//!   `:read_actions_downloads` (never public) is not a core action.
//!
//! Environment secrets and variables are served: `ReadEnvironments` /
//! `WriteEnvironments` (granular `environments`), with environments from
//! `super::environments`.
//!
//! Nothing registers runners or starts runs yet, so the run, job, artifact
//! and runner stores start empty.

use std::collections::HashMap;
use std::future::{ready, Future};
use std::sync::Mutex;

use serde_json::Value;

use gitvault_actions::memory::{MemActionsConfig, MemCaches, MemCredentials, MemRunners, MemRuns};
use gitvault_actions::ports::{RunService, SecretKeys, TokenSigner, Upstream};
use gitvault_actions::run::{RerunPlan, WorkflowRun};
use gitvault_actions::secrets::{base64_strict_encode, PublicKey, SecretOwner};
use gitvault_actions::Timestamp;
use gitvault_api::app::{AppAuthz, StoreDirectory};
use gitvault_api::ApiConfig;
use gitvault_api_actions::{ActionsBackend, MemActionsStore, OrgRepo, WorkflowDispatcher};
use gitvault_audit::MemAuditLog;
use gitvault_auth::TokenAuthenticator;
use gitvault_api::stores::{AnyOrgs, AnyRepos, AnyTokens};
use gitvault_core::ids::RepoId;
use gitvault_core::StorageError;

use crate::state::Full;

pub struct Stores {
    pub store: MemActionsStore,
    pub runs: MemRuns,
    pub runners: MemRunners,
    pub keys: RepoSecretKeys,
    pub credentials: MemCredentials,
    pub services: NoServices,
    /// Organization and repository Actions settings.
    pub settings: MemActionsConfig,
    /// The cache service: nothing writes caches yet, so it stays empty.
    pub caches: MemCaches,
}

impl Default for Stores {
    fn default() -> Self {
        Stores {
            store: MemActionsStore::default(),
            runs: MemRuns::default(),
            runners: MemRunners::default(),
            keys: RepoSecretKeys::default(),
            credentials: MemCredentials::per_owner(),
            services: NoServices,
            settings: MemActionsConfig::default(),
            caches: MemCaches::default(),
        }
    }
}

/// One X25519 public key per secret owner, generated on first use from
/// the system's secure random source, with a random key id.
#[derive(Default)]
pub struct RepoSecretKeys {
    keys: Mutex<HashMap<SecretOwner, (u64, PublicKey)>>,
}

impl RepoSecretKeys {
    fn generate() -> Result<(u64, PublicKey), ring::error::Unspecified> {
        use ring::agreement::{EphemeralPrivateKey, X25519};
        use ring::rand::{SecureRandom, SystemRandom};
        let rng = SystemRandom::new();
        // The private key is dropped here: see the module docs.
        let public = EphemeralPrivateKey::generate(&X25519, &rng)?.compute_public_key()?;
        let mut id = [0u8; 8];
        rng.fill(&mut id)?;
        let id = (u64::from_be_bytes(id) & (i64::MAX as u64)).max(1);
        Ok((id, PublicKey { key_id: id.to_string(), key: base64_strict_encode(public.as_ref()) }))
    }
}

impl SecretKeys for RepoSecretKeys {
    fn current_key(&self, owner: SecretOwner) -> impl Future<Output = Result<(u64, PublicKey), Upstream>> + Send + '_ {
        let mut keys = self.keys.lock().unwrap();
        let key = match keys.get(&owner) {
            Some(k) => Ok(k.clone()),
            None => Self::generate().map(|k| keys.entry(owner).or_insert(k).clone()).map_err(|_| unavailable()),
        };
        ready(key)
    }
}

fn unavailable() -> Upstream {
    Upstream { status: 503, message: None }
}

/// The external services with no adapter yet (Launch, the runner token
/// signer, workflow dispatch): every call fails, so nothing is ever
/// issued or started even if a route reaching them were mounted.
pub struct NoServices;

impl RunService for NoServices {
    fn cancel(&self, _run: &WorkflowRun, _force: bool) -> impl Future<Output = Result<(), Upstream>> + Send + '_ {
        ready(Err(unavailable()))
    }
    fn request_rerun(&self, _run: &WorkflowRun, _plan: &RerunPlan) -> impl Future<Output = Result<(), Upstream>> + Send + '_ {
        ready(Err(unavailable()))
    }
}

impl TokenSigner for NoServices {
    fn sign(&self, _user_id: u64, _scope: &str, _expires_at: Timestamp) -> impl Future<Output = Result<String, Upstream>> + Send + '_ {
        ready(Err(unavailable()))
    }
}

impl WorkflowDispatcher for NoServices {
    fn resolve_ref(&self, _repo: u64, _ref: String) -> impl Future<Output = Option<String>> + Send + '_ {
        ready(None)
    }
    fn has_dispatch_trigger(&self, _repo: u64, _path: String, _qualified_ref: String) -> impl Future<Output = bool> + Send + '_ {
        ready(false)
    }
    fn dispatch(
        &self,
        _repo: u64,
        _actor_id: u64,
        _path: String,
        _qualified_ref: String,
        _inputs: Value,
    ) -> impl Future<Output = Result<u64, Upstream>> + Send + '_ {
        ready(Err(unavailable()))
    }
}

impl ActionsBackend for Full {
    type Authn = TokenAuthenticator<AnyTokens>;
    type Authz = AppAuthz;
    type Dir = StoreDirectory<AnyRepos>;
    type Store = MemActionsStore;
    type Runs = MemRuns;
    type RunSvc = NoServices;
    type Runners = MemRunners;
    type Signer = NoServices;
    type Keys = RepoSecretKeys;
    type Creds = MemCredentials;
    type Dispatch = NoServices;
    type Settings = MemActionsConfig;
    type Caches = MemCaches;
    type Orgs = AnyOrgs;
    type Audit = MemAuditLog;

    fn authn(&self) -> &Self::Authn {
        &self.core.tokens
    }
    fn authz(&self) -> &AppAuthz {
        &self.core.authz
    }
    fn directory(&self) -> &Self::Dir {
        &self.core.directory
    }
    fn store(&self) -> &MemActionsStore {
        &self.repo.actions.store
    }
    fn runs(&self) -> &MemRuns {
        &self.repo.actions.runs
    }
    fn run_service(&self) -> &NoServices {
        &self.repo.actions.services
    }
    fn runners(&self) -> &MemRunners {
        &self.repo.actions.runners
    }
    fn signer(&self) -> &NoServices {
        &self.repo.actions.services
    }
    fn keys(&self) -> &RepoSecretKeys {
        &self.repo.actions.keys
    }
    fn credentials(&self) -> &MemCredentials {
        &self.repo.actions.credentials
    }
    fn dispatcher(&self) -> &NoServices {
        &self.repo.actions.services
    }
    fn config(&self) -> &ApiConfig {
        self.api_config()
    }
    fn settings(&self) -> &MemActionsConfig {
        &self.repo.actions.settings
    }
    fn caches(&self) -> &MemCaches {
        &self.repo.actions.caches
    }
    fn orgs(&self) -> &AnyOrgs {
        &self.core.orgs
    }
    fn audit(&self) -> &MemAuditLog {
        &self.people.audit_log
    }
    fn repo_org(&self, repo: RepoId) -> Option<u64> {
        let row = super::repo_row(self, repo)?;
        (row.owner_kind == gitvault_repos::model::AccountKind::Organization).then_some(row.owner_id)
    }
    fn org_repositories(&self, org: u64) -> Vec<OrgRepo> {
        use gitvault_repos::RepoStore;
        let rows = gitvault_api::stores::wait_now(self.core.repos.list_by_owner(org)).and_then(Result::ok).unwrap_or_default();
        rows.into_iter()
            .filter(|r| r.active)
            .map(|r| OrgRepo {
                id: r.id.get(),
                full_name: format!("{}/{}", r.owner_login, r.name),
                public: r.visibility == gitvault_repos::model::Visibility::Public,
                json: self.repository_json(r.id),
            })
            .collect()
    }
    fn user_login(&self, user_id: u64) -> Option<String> {
        self.people.accounts.users.store.user_now(user_id).map(|u| u.login)
    }
    fn now(&self) -> i64 {
        Full::now(self)
    }
    fn repo_public(&self, repo: RepoId) -> bool {
        super::repo_is_public(self, repo)
    }
    fn user_json(&self, user_id: u64) -> Value {
        crate::mount::people::simple_user_json(self, user_id)
    }
    fn repository_json(&self, repo: RepoId) -> Value {
        super::simple_repository_json(self, repo).and_then(|s| serde_json::from_str(&s).ok()).unwrap_or(Value::Null)
    }
    /// The environments of `gitvault-api-environments`.
    fn environment_id(&self, repo: u64, name: String) -> impl Future<Output = Result<Option<u64>, StorageError>> + Send + '_ {
        use gitvault_environments::EnvironmentStore;
        let found = self.repo.environments.environments.find(repo, name);
        async move { Ok(found.await?.map(|e| e.id)) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(keys: &RepoSecretKeys, owner: SecretOwner) -> (u64, PublicKey) {
        let f = keys.current_key(owner);
        let mut f = std::pin::pin!(f);
        match f.as_mut().poll(&mut std::task::Context::from_waker(std::task::Waker::noop())) {
            std::task::Poll::Ready(k) => k.unwrap(),
            std::task::Poll::Pending => unreachable!(),
        }
    }

    #[test]
    fn keys_are_random_per_owner_and_stable() {
        let keys = RepoSecretKeys::default();
        let (id1, k1) = key(&keys, SecretOwner::Repository(1));
        let (id2, k2) = key(&keys, SecretOwner::Repository(2));
        assert_ne!(k1.key, k2.key);
        assert_ne!(id1, id2);
        assert_eq!(k1.key_id, id1.to_string());
        assert_eq!(key(&keys, SecretOwner::Repository(1)), (id1, k1.clone()));
        let raw = gitvault_actions::secrets::base64_strict_decode(&k1.key).unwrap();
        assert_eq!(raw.len(), 32);
        // A second process (another store) gets other keys.
        assert_ne!(key(&RepoSecretKeys::default(), SecretOwner::Repository(1)).1.key, k1.key);
    }

    #[tokio::test]
    async fn no_services_issue_nothing() {
        let s = NoServices;
        assert!(s.sign(1, "repo:1", 0).await.is_err());
        assert!(s.dispatch(1, 1, "p".into(), "refs/heads/main".into(), Value::Null).await.is_err());
        assert!(s.resolve_ref(1, "main".into()).await.is_none());
    }
}
