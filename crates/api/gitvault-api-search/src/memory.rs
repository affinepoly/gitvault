//! In-memory [`SearchApiBackend`] for tests: the domain's
//! `MemorySearchBackend`, a small account and repository table for the
//! permission filter, and item hashes built from the indexed fields.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use gitvault_core::auth::Principal;
use gitvault_search::visibility::RepoRef;
use gitvault_search::{Document, MemorySearchBackend, RepoAccess, SearchType, Viewer};

use crate::json::Obj;
use crate::SearchApiBackend;

#[derive(Clone, Debug)]
pub struct MemRepo {
    pub id: i64,
    pub owner: String,
    pub owner_id: i64,
    pub name: String,
    pub public: bool,
}

/// Accounts, repositories and read grants.
#[derive(Default)]
pub struct MemWorld {
    pub users: Mutex<BTreeMap<String, i64>>,
    pub repos: Mutex<Vec<MemRepo>>,
    /// (user id, repo id) read grants on private repositories.
    pub grants: Mutex<BTreeSet<(i64, i64)>>,
}

impl MemWorld {
    fn readable(&self, v: &Viewer, id: i64) -> bool {
        self.grants.lock().unwrap().contains(&(v.user_id, id))
    }
}

impl gitvault_search::Directory for MemWorld {
    fn user_id(&self, login: &str) -> Option<i64> {
        self.users.lock().unwrap().get(&login.to_lowercase()).copied()
    }
}

impl RepoAccess for MemWorld {
    fn repo_by_nwo(&self, nwo: &str) -> Option<RepoRef> {
        let (o, n) = nwo.split_once('/')?;
        self.repos
            .lock()
            .unwrap()
            .iter()
            .find(|r| r.owner.eq_ignore_ascii_case(o) && r.name.eq_ignore_ascii_case(n))
            .map(|r| RepoRef { id: r.id, public: r.public, owner_id: r.owner_id })
    }

    fn searchable_owner_ids(&self, logins: &[String], _viewer: Option<&Viewer>) -> Vec<i64> {
        let users = self.users.lock().unwrap();
        logins.iter().filter_map(|l| users.get(&l.to_lowercase()).copied()).collect()
    }

    fn public_repo_ids_owned_by(&self, owner_ids: &[i64]) -> Vec<i64> {
        self.repos.lock().unwrap().iter().filter(|r| r.public && owner_ids.contains(&r.owner_id)).map(|r| r.id).collect()
    }

    fn readable_private_repo_ids_owned_by(&self, viewer: &Viewer, owner_ids: &[i64]) -> Vec<i64> {
        self.repos
            .lock()
            .unwrap()
            .iter()
            .filter(|r| !r.public && owner_ids.contains(&r.owner_id) && self.readable(viewer, r.id))
            .map(|r| r.id)
            .collect()
    }

    fn readable_repo_ids(&self, viewer: &Viewer, repo_ids: &[i64]) -> Vec<i64> {
        repo_ids.iter().copied().filter(|id| self.readable(viewer, *id)).collect()
    }

    fn associated_repo_ids(&self, viewer: &Viewer, exclude_public: bool) -> Vec<i64> {
        self.repos
            .lock()
            .unwrap()
            .iter()
            .filter(|r| self.readable(viewer, r.id) && !(exclude_public && r.public))
            .map(|r| r.id)
            .collect()
    }

    fn protected_repo_ids(&self, _viewer: &Viewer) -> Vec<i64> {
        vec![]
    }
}

/// The in-memory backend around any `gitvault_api::Backend`.
pub struct MemSearch<A> {
    pub api: Arc<A>,
    pub engine: MemorySearchBackend,
    pub world: MemWorld,
}

impl<A> MemSearch<A> {
    pub fn new(api: Arc<A>) -> Self {
        Self { api, engine: MemorySearchBackend::new(), world: MemWorld::default() }
    }
}

impl<A: gitvault_api::Backend> SearchApiBackend for MemSearch<A> {
    type Api = A;
    type Engine = MemorySearchBackend;
    type Directory = MemWorld;
    type Access = MemWorld;

    fn api(&self) -> &A {
        &self.api
    }
    fn engine(&self) -> &MemorySearchBackend {
        &self.engine
    }
    fn directory(&self) -> &MemWorld {
        &self.world
    }
    fn access(&self) -> &MemWorld {
        &self.world
    }

    /// Users by id; a narrowing credential searches public data only.
    fn viewer(&self, principal: &Principal) -> Option<Viewer> {
        let id = principal.actor_id()? as i64;
        let login = self.world.users.lock().unwrap().iter().find(|(_, v)| **v == id).map(|(k, _)| k.clone())?;
        Some(Viewer {
            user_id: id,
            login,
            can_search_private: principal.grant().is_none(),
            bot: matches!(principal, Principal::Installation { .. }),
        })
    }

    /// `{"id": <document id>, "type": <document type>}`.
    fn render(&self, _search_type: SearchType, doc: &Document, _viewer: Option<&Viewer>) -> Option<String> {
        let id: serde_json::Value = doc.id.parse::<i64>().map_or_else(|_| doc.id.clone().into(), Into::into);
        serde_json::to_string(&Obj::new().set("id", &id).set("type", doc.doc_type)).ok()
    }
}
