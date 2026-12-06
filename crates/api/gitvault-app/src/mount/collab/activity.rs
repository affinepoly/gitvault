//! `gitvault-api-activity`: the events timelines.
//!
//! Nothing records events yet, so the timelines are empty; the store is
//! the domain's in-memory one.
//!
//! The private timelines need `event_reader` / `user_org_event_reader`
//! (`roles.rb:3171-3191`): the user themselves with classic scope `repo`,
//! or a granular credential that can read the user's (organization's)
//! events. A credential's scopes and resource grants are not visible from
//! the principal, so only a signed-in user without a narrowing credential
//! is a reader here; tokens see the public timelines (never looser than
//! legacy).

use gitvault_api::shared::request::allowed;
use gitvault_api_activity::gitvault_activity::filters::{FilterContext, Viewer};
use gitvault_api_activity::gitvault_activity::memory::MemEventStore;
use gitvault_api_activity::gitvault_activity::ports::FilterFacts;
use gitvault_api_activity::gitvault_activity::event::Event;
use gitvault_api_activity::gitvault_activity::{ActivityError, OrgId, RepoId, UserId};
use gitvault_api_activity::{ActivityBackend, ActivityLookups, OrgInfo, RepoVisibility, UserInfo};
use gitvault_core::auth::{Action, Principal};
use gitvault_repos::model::AccountKind;
use gitvault_repos::store::{AccountLookup, RepoStore};

use super::{now_or_never, repo_row};
use crate::state::Full;

impl ActivityLookups for Full {
    fn user(&self, id: UserId) -> Option<UserInfo> {
        let a = self.core.accounts.by_id(id.0).filter(|a| a.kind != AccountKind::Organization)?;
        Some(UserInfo { id, login: a.login, private_profile: false })
    }
    fn org(&self, id: OrgId) -> Option<OrgInfo> {
        let a = self.core.accounts.by_id(id.0).filter(|a| a.kind == AccountKind::Organization)?;
        Some(OrgInfo { id, login: a.login })
    }
    fn org_by_login(&self, login: &str) -> Option<OrgInfo> {
        let a = self.core.accounts.by_login(login).filter(|a| a.kind == AccountKind::Organization)?;
        Some(OrgInfo { id: OrgId(a.id), login: a.login })
    }
    fn repo_by_nwo(&self, owner: &str, name: &str) -> Option<RepoId> {
        let owner = self.core.accounts.by_login(owner)?;
        let r = now_or_never(self.core.repos.find_by_name(owner.id, name))?.ok()??;
        r.active.then_some(r.id)
    }
    fn repository(&self, repo: RepoId) -> Option<RepoVisibility> {
        let r = repo_row(self, repo)?;
        Some(RepoVisibility {
            public: allowed(self, &Principal::Anonymous, Action::ReadRefs, repo),
            network_id: r.network_id.0,
        })
    }
    fn event_reader(&self, p: &Principal, user: UserId) -> bool {
        p.user_id() == Some(user.0)
    }
    fn user_org_event_reader(&self, p: &Principal, user: UserId, _org: OrgId) -> bool {
        p.user_id() == Some(user.0)
    }
}

/// The filters' facts from the stores: repositories and actors that still
/// exist, and which repositories are public. Blocks, spam flags, private
/// profiles and organization policies are not modelled.
impl FilterFacts for Full {
    async fn context<'a>(&'a self, _viewer: &'a Viewer, events: &'a [Event]) -> Result<FilterContext, ActivityError> {
        let mut ctx = FilterContext::default();
        for e in events {
            if let Some(r) = &e.repo {
                if repo_row(self, r.id).is_some_and(|row| row.active) {
                    ctx.existing_repos.insert(r.id);
                    if allowed(self, &Principal::Anonymous, Action::ReadRefs, r.id) {
                        ctx.public_repos.insert(r.id);
                    }
                }
            }
            if self.core.accounts.by_id(e.actor.id.0).is_some() {
                ctx.existing_actors.insert(e.actor.id);
            }
        }
        Ok(ctx)
    }
}

impl ActivityBackend for Full {
    type Api = Full;
    type Store = MemEventStore;
    type Facts = Full;
    type Lookups = Full;

    fn api(&self) -> &Full {
        self
    }
    fn store(&self) -> &MemEventStore {
        &self.collab.events
    }
    fn facts(&self) -> &Full {
        self
    }
    fn lookups(&self) -> &Full {
        self
    }
    fn avatars_base(&self) -> &str {
        &self.core.config.avatars_base
    }
}
