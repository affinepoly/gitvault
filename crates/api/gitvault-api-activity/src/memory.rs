//! In-memory [`ActivityBackend`] for tests: the domain's memory store and
//! facts, and tables for users, organizations and repositories.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use gitvault_activity::memory::{MemEventStore, MemFacts};
use gitvault_activity::{OrgId, RepoId, UserId};
use gitvault_core::auth::{CredentialKind, Principal};

use crate::{ActivityBackend, ActivityLookups, OrgInfo, RepoVisibility, UserInfo};

#[derive(Default)]
pub struct MemLookups {
    pub users: Mutex<HashMap<UserId, UserInfo>>,
    pub orgs: Mutex<HashMap<OrgId, OrgInfo>>,
    pub repos: Mutex<HashMap<RepoId, (String, String, RepoVisibility)>>,
    /// Organization members, for `user_org_event_reader`.
    pub members: Mutex<HashMap<OrgId, HashSet<UserId>>>,
}

/// The legacy role rule for a non-granular credential: the user themselves.
/// Fine-grained and app credentials are refused here (their resource
/// grants are not modelled in memory).
fn self_reader(p: &Principal, user: UserId) -> bool {
    match p {
        Principal::Actor { id, .. } => {
            *id == user.0
                && !matches!(p.grant().map(|g| g.kind()), Some(CredentialKind::FineGrainedToken | CredentialKind::App))
        }
        _ => false,
    }
}

impl ActivityLookups for MemLookups {
    fn user(&self, id: UserId) -> Option<UserInfo> {
        self.users.lock().unwrap().get(&id).cloned()
    }
    fn org(&self, id: OrgId) -> Option<OrgInfo> {
        self.orgs.lock().unwrap().get(&id).cloned()
    }
    fn org_by_login(&self, login: &str) -> Option<OrgInfo> {
        self.orgs.lock().unwrap().values().find(|o| o.login.eq_ignore_ascii_case(login)).cloned()
    }
    fn repo_by_nwo(&self, owner: &str, name: &str) -> Option<RepoId> {
        self.repos
            .lock()
            .unwrap()
            .iter()
            .find(|(_, (o, n, _))| o.eq_ignore_ascii_case(owner) && n.eq_ignore_ascii_case(name))
            .map(|(id, _)| *id)
    }
    fn repository(&self, repo: RepoId) -> Option<RepoVisibility> {
        self.repos.lock().unwrap().get(&repo).map(|(_, _, v)| v.clone())
    }
    fn event_reader(&self, p: &Principal, user: UserId) -> bool {
        self_reader(p, user)
    }
    fn user_org_event_reader(&self, p: &Principal, user: UserId, _org: OrgId) -> bool {
        self_reader(p, user)
    }
}

/// The in-memory backend around any `gitvault_api::Backend`.
pub struct MemActivity<A> {
    pub api: Arc<A>,
    pub store: MemEventStore,
    pub facts: MemFacts,
    pub lookups: MemLookups,
    pub avatars_base: String,
}

impl<A> MemActivity<A> {
    pub fn new(api: Arc<A>) -> Self {
        Self {
            api,
            store: MemEventStore::default(),
            facts: MemFacts::default(),
            lookups: MemLookups::default(),
            avatars_base: "https://avatars.example.com".into(),
        }
    }
}

impl<A: gitvault_api::Backend> ActivityBackend for MemActivity<A> {
    type Api = A;
    type Store = MemEventStore;
    type Facts = MemFacts;
    type Lookups = MemLookups;

    fn api(&self) -> &A {
        &self.api
    }
    fn store(&self) -> &MemEventStore {
        &self.store
    }
    fn facts(&self) -> &MemFacts {
        &self.facts
    }
    fn lookups(&self) -> &MemLookups {
        &self.lookups
    }
    fn avatars_base(&self) -> &str {
        &self.avatars_base
    }
}
