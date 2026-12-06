//! An in-memory backend for tests and local runs.

use std::collections::{HashMap, HashSet};
use std::future::{ready, Future};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Mutex;

use gitvault_core::auth::{Credential, Principal};
use gitvault_core::error::StorageError;
use gitvault_core::RepoId;
use gitvault_repo_admin::fork::ForkFacts;
use gitvault_repo_admin::invitation::InviteFacts;
use gitvault_repo_admin::memory::{
    MemAutolinks, MemCollaborators, MemDeployKeys, MemInvitations, MemKeyScreen, MemStars, MemTopics, RecordingCloner,
    RecordingEvents, RecordingTransfers,
};
use gitvault_repo_admin::transfer::TransferFacts;
use gitvault_repos::memory::{MemAccounts, MemRepoStore};
use gitvault_repos::{Account, Repository};

use crate::{AdminLookups, AdminPolicy, AdminSettings, NetworkIndex, RepoAdminBackend, UserGrant};

/// Fork edges.
#[derive(Default)]
pub struct MemNetwork {
    forks: Mutex<Vec<(RepoId, RepoId)>>,
}

impl NetworkIndex for MemNetwork {
    fn forks(&self, parent: RepoId) -> impl Future<Output = Result<Vec<RepoId>, StorageError>> + Send + '_ {
        ready(Ok(self.forks.lock().unwrap().iter().filter(|(p, _)| *p == parent).map(|(_, f)| *f).collect()))
    }

    fn record_fork(&self, parent: RepoId, fork: RepoId) -> impl Future<Output = Result<(), StorageError>> + Send + '_ {
        self.forks.lock().unwrap().push((parent, fork));
        ready(Ok(()))
    }
}

/// Minimal JSON stand-ins for the other serializers' hashes.
#[derive(Default)]
pub struct MemLookups {
    logins: Mutex<HashMap<u64, String>>,
}

impl MemLookups {
    pub fn name_user(&self, id: u64, login: &str) {
        self.logins.lock().unwrap().insert(id, login.to_owned());
    }
}

fn repo_json(kind: &str, r: &Repository) -> String {
    serde_json::json!({"id": r.id.get(), "full_name": r.name_with_owner(), "hash": kind}).to_string()
}

impl AdminLookups for MemLookups {
    fn user(&self, id: u64) -> Option<String> {
        let login = self.logins.lock().unwrap().get(&id).cloned()?;
        Some(serde_json::json!({"login": login, "id": id}).to_string())
    }
    fn simple_repository(&self, repo: &Repository) -> Option<String> {
        Some(repo_json("simple", repo))
    }
    fn repository(&self, repo: &Repository, _: Option<u64>) -> Option<String> {
        Some(repo_json("repository", repo))
    }
    fn full_repository(&self, repo: &Repository, _: Option<u64>) -> Option<String> {
        Some(repo_json("full", repo))
    }
}

/// Configurable policy facts. Narrowing credentials hold only the
/// user-level grants listed in `narrow_grants`.
pub struct MemPolicy {
    pub narrow_grants: Mutex<HashSet<UserGrant>>,
    pub invite: Mutex<InviteFacts>,
    pub fork: Mutex<ForkFacts>,
    pub transfer: Mutex<TransferFacts>,
    pub two_factor_failures: Mutex<HashSet<u64>>,
    pub private_profiles: Mutex<HashSet<u64>>,
    pub empty_repos: Mutex<HashSet<RepoId>>,
    pub forking_disabled: Mutex<HashSet<RepoId>>,
    pub updates_invite_permission: Mutex<bool>,
}

impl Default for MemPolicy {
    fn default() -> Self {
        Self {
            narrow_grants: Mutex::default(),
            invite: Mutex::new(InviteFacts { fine_grained_supported: true, ..Default::default() }),
            fork: Mutex::new(ForkFacts { policy_allows: true, forker_can_fork: true, ..Default::default() }),
            transfer: Mutex::new(TransferFacts {
                can_transfer_ownership: true,
                policies_allow: true,
                can_create_in_target: true,
                target_in_same_enterprise: true,
                ..Default::default()
            }),
            two_factor_failures: Mutex::default(),
            private_profiles: Mutex::default(),
            empty_repos: Mutex::default(),
            forking_disabled: Mutex::default(),
            updates_invite_permission: Mutex::new(false),
        }
    }
}

impl AdminPolicy for MemPolicy {
    fn user_grant(&self, principal: &Principal, grant: UserGrant) -> bool {
        match principal {
            Principal::Actor { credential: Credential::Full, .. } => true,
            Principal::Anonymous => false,
            _ => self.narrow_grants.lock().unwrap().contains(&grant),
        }
    }
    fn invite_facts(&self, _: &Repository, _: &Account, _: u64) -> InviteFacts {
        self.invite.lock().unwrap().clone()
    }
    fn fork_facts(&self, _: &Repository, _: u64, _: &Account) -> ForkFacts {
        self.fork.lock().unwrap().clone()
    }
    fn transfer_facts(&self, _: &Repository, _: &Account, _: &Account) -> TransferFacts {
        self.transfer.lock().unwrap().clone()
    }
    fn two_factor_met(&self, _: &Repository, user: u64) -> bool {
        !self.two_factor_failures.lock().unwrap().contains(&user)
    }
    fn private_profile(&self, user: u64, viewer: Option<u64>) -> bool {
        viewer != Some(user) && self.private_profiles.lock().unwrap().contains(&user)
    }
    async fn repo_is_empty(&self, repo: &Repository) -> bool {
        self.empty_repos.lock().unwrap().contains(&repo.id)
    }
    fn can_create_in_org(&self, _: &Account, _: u64) -> bool {
        true
    }
    fn forking_disabled(&self, repo: &Repository) -> bool {
        self.forking_disabled.lock().unwrap().contains(&repo.id)
    }
    fn updates_invite_permission(&self, _: u64) -> bool {
        *self.updates_invite_permission.lock().unwrap()
    }
}

/// Everything in memory over an API backend `A` (authn, authz, config).
pub struct MemRepoAdmin<A> {
    pub api: A,
    pub repos: MemRepoStore,
    pub accounts: MemAccounts,
    pub network: MemNetwork,
    pub keys: MemDeployKeys,
    pub key_screen: MemKeyScreen,
    pub autolinks: MemAutolinks,
    pub topics: MemTopics,
    pub invitations: MemInvitations,
    pub collaborators: MemCollaborators,
    pub stars: MemStars,
    pub cloner: RecordingCloner,
    pub transfers: RecordingTransfers,
    pub events: RecordingEvents,
    pub lookups: MemLookups,
    pub policy: MemPolicy,
    pub settings: AdminSettings,
    pub web_base: String,
    pub clock: AtomicI64,
}

impl<A> MemRepoAdmin<A> {
    pub fn new(api: A) -> Self {
        Self {
            api,
            repos: MemRepoStore::new(),
            accounts: MemAccounts::default(),
            network: MemNetwork::default(),
            keys: MemDeployKeys::default(),
            key_screen: MemKeyScreen::default(),
            autolinks: MemAutolinks::default(),
            topics: MemTopics::default(),
            invitations: MemInvitations::default(),
            collaborators: MemCollaborators::default(),
            stars: MemStars::default(),
            cloner: RecordingCloner::default(),
            transfers: RecordingTransfers::default(),
            events: RecordingEvents::default(),
            lookups: MemLookups::default(),
            policy: MemPolicy::default(),
            settings: AdminSettings::default(),
            web_base: "https://gitvault.test".into(),
            clock: AtomicI64::new(1_700_000_000),
        }
    }

    pub fn set_now(&self, t: i64) {
        self.clock.store(t, Ordering::SeqCst);
    }
}

impl<A: gitvault_api::Backend> RepoAdminBackend for MemRepoAdmin<A> {
    type Api = A;
    type Repos = MemRepoStore;
    type Accounts = MemAccounts;
    type Network = MemNetwork;
    type Keys = MemDeployKeys;
    type KeyScreen = MemKeyScreen;
    type Autolinks = MemAutolinks;
    type Topics = MemTopics;
    type Invitations = MemInvitations;
    type Collaborators = MemCollaborators;
    type Stars = MemStars;
    type Cloner = RecordingCloner;
    type Transfers = RecordingTransfers;
    type Events = RecordingEvents;
    type Lookups = MemLookups;
    type Policy = MemPolicy;

    fn api(&self) -> &A {
        &self.api
    }
    fn repos(&self) -> &MemRepoStore {
        &self.repos
    }
    fn accounts(&self) -> &MemAccounts {
        &self.accounts
    }
    fn network(&self) -> &MemNetwork {
        &self.network
    }
    fn keys(&self) -> &MemDeployKeys {
        &self.keys
    }
    fn key_screen(&self) -> &MemKeyScreen {
        &self.key_screen
    }
    fn autolinks(&self) -> &MemAutolinks {
        &self.autolinks
    }
    fn topics(&self) -> &MemTopics {
        &self.topics
    }
    fn invitations(&self) -> &MemInvitations {
        &self.invitations
    }
    fn collaborators(&self) -> &MemCollaborators {
        &self.collaborators
    }
    fn stars(&self) -> &MemStars {
        &self.stars
    }
    fn cloner(&self) -> &RecordingCloner {
        &self.cloner
    }
    fn transfers(&self) -> &RecordingTransfers {
        &self.transfers
    }
    fn events(&self) -> &RecordingEvents {
        &self.events
    }
    fn lookups(&self) -> &MemLookups {
        &self.lookups
    }
    fn policy(&self) -> &MemPolicy {
        &self.policy
    }
    fn settings(&self) -> &AdminSettings {
        &self.settings
    }
    fn web_base(&self) -> &str {
        &self.web_base
    }
    fn now(&self) -> i64 {
        self.clock.load(Ordering::SeqCst)
    }
}
