//! In-memory `RepoStore`.

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::sync::Mutex;

use gitvault_core::RepoId;

use crate::model::{NetworkId, Repository};
use crate::store::{RepoStore, StoreError};

#[derive(Default)]
struct State {
    repos: HashMap<RepoId, Repository>,
    redirects: HashMap<String, RepoId>,
    retired: HashSet<String>,
    next_id: u64,
    next_network: u64,
}

#[derive(Default)]
pub struct MemRepoStore {
    state: Mutex<State>,
}

fn key(nwo: &str) -> String {
    nwo.to_ascii_lowercase()
}

impl MemRepoStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// Seeds a row directly (tests). Keeps the id counters ahead of it.
    pub fn put(&self, repo: Repository) {
        let mut s = self.state.lock().unwrap();
        s.next_id = s.next_id.max(repo.id.get());
        s.next_network = s.next_network.max(repo.network_id.0);
        s.repos.insert(repo.id, repo);
    }

    pub fn retire(&self, owner_login: &str, name: &str) {
        self.state.lock().unwrap().retired.insert(key(&format!("{owner_login}/{name}")));
    }

    fn conflict(s: &State, repo: &Repository) -> bool {
        repo.active
            && s.repos.values().any(|r| {
                r.active && r.id != repo.id && r.owner_id == repo.owner_id && r.name.eq_ignore_ascii_case(&repo.name)
            })
    }
}

impl RepoStore for MemRepoStore {
    fn get(&self, id: RepoId) -> impl Future<Output = Result<Option<Repository>, StoreError>> + Send + '_ {
        let r = self.state.lock().unwrap().repos.get(&id).cloned();
        async move { Ok(r) }
    }

    fn find_by_name<'a>(&'a self, owner_id: u64, name: &'a str) -> impl Future<Output = Result<Option<Repository>, StoreError>> + Send + 'a {
        let r = self
            .state
            .lock()
            .unwrap()
            .repos
            .values()
            .find(|r| r.active && r.owner_id == owner_id && r.name.eq_ignore_ascii_case(name))
            .cloned();
        async move { Ok(r) }
    }

    fn list_by_owner(&self, owner_id: u64) -> impl Future<Output = Result<Vec<Repository>, StoreError>> + Send + '_ {
        let mut v: Vec<Repository> = self
            .state
            .lock()
            .unwrap()
            .repos
            .values()
            .filter(|r| r.active && r.owner_id == owner_id)
            .cloned()
            .collect();
        v.sort_by_key(|r| r.id);
        async move { Ok(v) }
    }

    fn allocate_id(&self) -> impl Future<Output = Result<RepoId, StoreError>> + Send + '_ {
        let mut s = self.state.lock().unwrap();
        s.next_id += 1;
        let id = RepoId::new(s.next_id).expect("nonzero");
        async move { Ok(id) }
    }

    fn allocate_network(&self) -> impl Future<Output = Result<NetworkId, StoreError>> + Send + '_ {
        let mut s = self.state.lock().unwrap();
        s.next_network += 1;
        let id = NetworkId(s.next_network);
        async move { Ok(id) }
    }

    fn insert(&self, repo: Repository) -> impl Future<Output = Result<(), StoreError>> + Send + '_ {
        let mut s = self.state.lock().unwrap();
        let res = if Self::conflict(&s, &repo) {
            Err(StoreError::NameTaken)
        } else {
            s.repos.insert(repo.id, repo);
            Ok(())
        };
        async move { res }
    }

    fn update(&self, repo: Repository) -> impl Future<Output = Result<(), StoreError>> + Send + '_ {
        let mut s = self.state.lock().unwrap();
        let res = if !s.repos.contains_key(&repo.id) {
            Err(StoreError::NotFound)
        } else if Self::conflict(&s, &repo) {
            Err(StoreError::NameTaken)
        } else {
            s.repos.insert(repo.id, repo);
            Ok(())
        };
        async move { res }
    }

    fn add_redirect<'a>(&'a self, from_nwo: &'a str, repo: RepoId) -> impl Future<Output = Result<(), StoreError>> + Send + 'a {
        self.state.lock().unwrap().redirects.insert(key(from_nwo), repo);
        async move { Ok(()) }
    }

    fn delete_redirects<'a>(&'a self, nwo: &'a str) -> impl Future<Output = Result<(), StoreError>> + Send + 'a {
        self.state.lock().unwrap().redirects.remove(&key(nwo));
        async move { Ok(()) }
    }

    fn resolve_redirect<'a>(&'a self, nwo: &'a str) -> impl Future<Output = Result<Option<RepoId>, StoreError>> + Send + 'a {
        let r = self.state.lock().unwrap().redirects.get(&key(nwo)).copied();
        async move { Ok(r) }
    }

    fn is_retired<'a>(&'a self, owner_login: &'a str, name: &'a str) -> impl Future<Output = Result<bool, StoreError>> + Send + 'a {
        let r = self.state.lock().unwrap().retired.contains(&key(&format!("{owner_login}/{name}")));
        async move { Ok(r) }
    }
}

/// In-memory `AccountLookup`.
#[derive(Default)]
pub struct MemAccounts {
    accounts: Mutex<HashMap<u64, crate::model::Account>>,
}

impl MemAccounts {
    pub fn insert(&self, a: crate::model::Account) {
        self.accounts.lock().unwrap().insert(a.id, a);
    }
}

impl crate::store::AccountLookup for MemAccounts {
    fn by_login(&self, login: &str) -> Option<crate::model::Account> {
        self.accounts
            .lock()
            .unwrap()
            .values()
            .find(|a| a.login.eq_ignore_ascii_case(login))
            .cloned()
    }
    fn by_id(&self, id: u64) -> Option<crate::model::Account> {
        self.accounts.lock().unwrap().get(&id).cloned()
    }
}
