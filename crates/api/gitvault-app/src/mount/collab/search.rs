//! `gitvault-api-search`: repository, issue and user search.
//!
//! The index is the domain's in-memory engine; nothing indexes documents
//! yet, so results are empty. The permission filter reads the repository
//! store and the authorizer ([`RepoAccess`] for `Full`).
//!
//! - `can_search_private` (legacy `scope?(current_user, "repo")`) is true
//!   only without a narrowing credential: a token's scopes are not visible
//!   from the principal, so tokens search public data only.
//! - Hits render with `repository_hash` and `simple_user_json`; issue hits
//!   are dropped (`issue_hash` is the issues crate's and not exposed).
//! - Repositories the viewer reaches through grants cannot be enumerated
//!   (the ability store lists no grants), so the viewer's associated
//!   repositories are those they own.

use gitvault_api::repos::body::{repository_hash, HashOptions};
use gitvault_api::repos::ReposBackend;
use gitvault_api::shared::request::allowed;
use gitvault_api_search::gitvault_search::visibility::RepoRef;
use gitvault_api_search::gitvault_search::{Directory, Document, MemorySearchBackend, RepoAccess, SearchType, Viewer};
use gitvault_api_search::SearchApiBackend;
use gitvault_core::auth::{Action, Principal};
use gitvault_core::ids::RepoId;
use gitvault_repos::model::Repository;
use gitvault_repos::store::{AccountLookup, RepoStore};

use super::{now_or_never, repo_row};
use crate::mount::people::simple_user_json;
use crate::state::Full;

fn owned(full: &Full, owner: i64) -> Vec<Repository> {
    let Ok(owner) = u64::try_from(owner) else { return Vec::new() };
    now_or_never(full.core.repos.list_by_owner(owner)).and_then(Result::ok).unwrap_or_default()
}

fn public(full: &Full, repo: RepoId) -> bool {
    allowed(full, &Principal::Anonymous, Action::ReadRefs, repo)
}

fn readable(full: &Full, viewer: &Viewer, repo: RepoId) -> bool {
    u64::try_from(viewer.user_id)
        .is_ok_and(|u| viewer.can_search_private && allowed(full, &Principal::actor(u), Action::ReadRefs, repo))
}

fn repo_id(id: i64) -> Option<RepoId> {
    u64::try_from(id).ok().and_then(RepoId::new)
}

impl Directory for Full {
    fn user_id(&self, login: &str) -> Option<i64> {
        self.core.accounts.by_login(login).map(|a| a.id as i64)
    }
}

impl RepoAccess for Full {
    fn repo_by_nwo(&self, nwo: &str) -> Option<RepoRef> {
        let (owner, name) = nwo.split_once('/')?;
        let owner = self.core.accounts.by_login(owner)?;
        let r = now_or_never(self.core.repos.find_by_name(owner.id, name))?.ok()??;
        Some(RepoRef { id: r.id.get() as i64, public: public(self, r.id), owner_id: r.owner_id as i64 })
    }
    fn searchable_owner_ids(&self, logins: &[String], _viewer: Option<&Viewer>) -> Vec<i64> {
        logins.iter().filter_map(|l| self.core.accounts.by_login(l)).map(|a| a.id as i64).collect()
    }
    fn public_repo_ids_owned_by(&self, owner_ids: &[i64]) -> Vec<i64> {
        owner_ids
            .iter()
            .flat_map(|o| owned(self, *o))
            .filter(|r| public(self, r.id))
            .map(|r| r.id.get() as i64)
            .collect()
    }
    fn readable_private_repo_ids_owned_by(&self, viewer: &Viewer, owner_ids: &[i64]) -> Vec<i64> {
        owner_ids
            .iter()
            .flat_map(|o| owned(self, *o))
            .filter(|r| !public(self, r.id) && readable(self, viewer, r.id))
            .map(|r| r.id.get() as i64)
            .collect()
    }
    fn readable_repo_ids(&self, viewer: &Viewer, repo_ids: &[i64]) -> Vec<i64> {
        repo_ids.iter().copied().filter(|id| repo_id(*id).is_some_and(|r| readable(self, viewer, r))).collect()
    }
    fn associated_repo_ids(&self, viewer: &Viewer, exclude_public: bool) -> Vec<i64> {
        owned(self, viewer.user_id)
            .into_iter()
            .filter(|r| readable(self, viewer, r.id) && !(exclude_public && public(self, r.id)))
            .map(|r| r.id.get() as i64)
            .collect()
    }
    fn protected_repo_ids(&self, _viewer: &Viewer) -> Vec<i64> {
        Vec::new()
    }
}

impl SearchApiBackend for Full {
    type Api = Full;
    type Engine = MemorySearchBackend;
    type Directory = Full;
    type Access = Full;

    fn api(&self) -> &Full {
        self
    }
    fn engine(&self) -> &MemorySearchBackend {
        &self.collab.search
    }
    fn directory(&self) -> &Full {
        self
    }
    fn access(&self) -> &Full {
        self
    }
    fn viewer(&self, principal: &Principal) -> Option<Viewer> {
        let id = principal.actor_id()?;
        let account = self.core.accounts.by_id(id)?;
        Some(Viewer {
            user_id: id as i64,
            login: account.login,
            can_search_private: principal.grant().is_none(),
            bot: matches!(principal, Principal::Installation { .. }),
        })
    }
    fn render(&self, search_type: SearchType, doc: &Document, _viewer: Option<&Viewer>) -> Option<String> {
        let id: u64 = doc.id.parse().ok()?;
        match search_type {
            SearchType::Repositories => {
                let r = repo_row(self, RepoId::new(id)?)?;
                let h = repository_hash(<Full as ReposBackend>::repos_config(self), &r, HashOptions::default());
                serde_json::to_string(&h).ok()
            }
            SearchType::Users => {
                let v = simple_user_json(self, id);
                (!v.is_null()).then(|| v.to_string())
            }
            SearchType::Issues => None,
        }
    }
}
