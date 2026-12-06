//! `gitvault-api-discussions`: the read-only REST discussion endpoints.
//!
//! The store is the domain service's ([`Stores::discussions`](super::Stores)),
//! whose number sequence is the issue store's (`IssueSequence`), so
//! issues, pull requests and discussions share numbers. A repository has
//! discussions on once they are enabled (`DiscussionService::enable`
//! creates its categories); before that the endpoints answer 410, as
//! legacy does for `discussions_on?` false. The credential layer is
//! `access` (`Perm::Discussions`).

use gitvault_api::app::AppAuthz;
use gitvault_api_discussions::gitvault_discussions::ids::UserId;
use gitvault_api_discussions::gitvault_discussions::{DiscussionId, DiscussionStore, MemDiscussionStore};
use gitvault_api_discussions::{DiscussionRepo, DiscussionsBackend, DiscussionsConfig, ReactionTarget, UserView};
use gitvault_api_timeline::gitvault_timeline::reaction::ReactionCounts;
use gitvault_auth::{MemTokenStore, TokenAuthenticator};
use gitvault_core::auth::Principal;
use gitvault_core::ids::RepoId;
use gitvault_repos::store::AccountLookup;

use super::{repo_row, user_role};
use crate::state::{Core, Full};

pub fn config(core: &Core) -> DiscussionsConfig {
    DiscussionsConfig {
        api: gitvault_api::Backend::config(core).clone(),
        web_base: core.config.web_base.clone(),
        avatars_base: core.config.avatars_base.clone(),
    }
}

/// `author_association` from what is modelled: the owner, a collaborator
/// (any role on the repository), else `NONE`.
pub fn author_association(full: &Full, repo: RepoId, author: u64) -> &'static str {
    match repo_row(full, repo) {
        Some(r) if r.owner_id == author => "OWNER",
        Some(_) if user_role(full, author, repo).is_some() => "COLLABORATOR",
        _ => "NONE",
    }
}

impl DiscussionsBackend for Full {
    type Store = MemDiscussionStore;
    type Authn = TokenAuthenticator<MemTokenStore>;
    type Authz = AppAuthz;

    fn store(&self) -> &MemDiscussionStore {
        &self.collab.discussions.store
    }
    fn authn(&self) -> &Self::Authn {
        &self.core.tokens
    }
    fn authz(&self) -> &AppAuthz {
        &self.core.authz
    }
    fn config(&self) -> &DiscussionsConfig {
        &self.collab.discussions_config
    }

    async fn repo(&self, id: RepoId) -> Option<DiscussionRepo> {
        let r = repo_row(self, id)?;
        if !r.active {
            return None;
        }
        let enabled = !self.collab.discussions.store.list_categories(id).await.ok()?.is_empty();
        Some(DiscussionRepo {
            id,
            full_name: r.name_with_owner(),
            public: gitvault_api::shared::request::allowed(
                self,
                &Principal::Anonymous,
                gitvault_core::auth::Action::ReadRefs,
                id,
            ),
            discussions_enabled: enabled,
        })
    }

    async fn user(&self, id: UserId) -> Option<UserView> {
        let a = self.core.accounts.by_id(id.0)?;
        Some(UserView { id: a.id, login: a.login, bot: false })
    }

    async fn author_association(&self, repo: RepoId, author: Option<UserId>) -> &'static str {
        match author {
            Some(a) => author_association(self, repo, a.0),
            None => "NONE",
        }
    }

    /// Discussion reactions are not modelled yet.
    async fn reactions(&self, _target: ReactionTarget) -> ReactionCounts {
        ReactionCounts::default()
    }

    /// Discussion labels are not modelled in the domain crate yet.
    async fn labels(&self, _discussion: DiscussionId) -> Vec<serde_json::Value> {
        Vec::new()
    }
}
