//! `gitvault-api-timeline`: issue comments, reactions, issue events and the
//! issue timeline, over the shared issue store.
//!
//! The crate's default [`TimelineBackend::permits`] refuses writes to every
//! credential, classic tokens included, because core has no issue action
//! to narrow by. Here the credential layer is `access` (`Perm::Issues`),
//! which runs before every route, so `permits` keeps the user layer only:
//! reads need repository read access, writes a signed-in reader (legacy
//! `create_issue_comment` and friends). Installations and app user tokens
//! are refused writes (their grants cannot be read).

use gitvault_api::shared::request::allowed;
use gitvault_issues::MemIssueStore;
use gitvault_timeline::ids::{Timestamp, UserId};
use gitvault_timeline::memory::{MemEvents, MemReactions};
use gitvault_api_timeline::memory::MemCommentStore;
use gitvault_api_timeline::{IssueAccess, RepoSettings, TimelineBackend, UserKind, UserView};
use gitvault_authz::RepoRole;
use gitvault_core::auth::{Action, CredentialKind, Principal};
use gitvault_core::ids::RepoId;
use gitvault_core::ports::RepoInfo;
use gitvault_repos::model::AccountKind;
use gitvault_repos::store::AccountLookup;

use gitvault_timeline::association::AssociationFacts;

use super::{association, is_spammy, repo_row, user_role};
use crate::state::Full;

/// The timeline stores (the issues are the shared issue store).
#[derive(Default)]
pub struct Stores {
    pub comments: MemCommentStore,
    pub reactions: MemReactions,
    pub events: MemEvents,
}

impl TimelineBackend for Full {
    type Api = Full;
    type Issues = MemIssueStore;
    type Comments = MemCommentStore;
    type Reactions = MemReactions;
    type Events = MemEvents;

    fn api(&self) -> &Full {
        self
    }
    fn issues(&self) -> &MemIssueStore {
        &self.collab.issues
    }
    fn comments(&self) -> &MemCommentStore {
        &self.collab.timeline.comments
    }
    fn reactions(&self) -> &MemReactions {
        &self.collab.timeline.reactions
    }
    fn events(&self) -> &MemEvents {
        &self.collab.timeline.events
    }
    fn now(&self) -> Timestamp {
        let micros = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_micros() as i64);
        Timestamp(micros)
    }

    fn repo_settings(&self, repo: RepoId) -> RepoSettings {
        match repo_row(self, repo) {
            Some(r) => RepoSettings {
                public: allowed(self, &Principal::Anonymous, Action::ReadRefs, repo),
                has_issues: r.has_issues,
                has_pull_requests: true,
                owner_id: r.owner_id,
            },
            None => RepoSettings::default(),
        }
    }

    fn user(&self, id: UserId) -> Option<UserView> {
        let a = self.core.accounts.by_id(id.0)?;
        let kind = match a.kind {
            AccountKind::Organization => UserKind::Organization,
            _ => UserKind::User,
        };
        Some(UserView { id: a.id, login: a.login, kind })
    }

    fn role(&self, user: UserId, repo: RepoId) -> Option<RepoRole> {
        user_role(self, user.0, repo)
    }

    fn is_spammy(&self, user: UserId) -> bool {
        is_spammy(self, user.0)
    }

    fn association_facts(&self, repo: &RepoInfo, author: Option<UserId>, viewer: Option<UserId>) -> AssociationFacts {
        association::facts(self, repo.id, author.map(|u| u.0), viewer.map(|u| u.0))
    }

    fn avatars_base(&self) -> String {
        self.core.config.avatars_base.clone()
    }

    fn permits(&self, p: &Principal, access: IssueAccess, repo: &RepoInfo, _pull_request: bool) -> bool {
        let readable = allowed(self, p, Action::ReadRefs, repo.id);
        match access {
            IssueAccess::Read => readable,
            IssueAccess::Write => {
                readable
                    && matches!(p, Principal::Actor { .. })
                    && !p.grant().is_some_and(|g| g.kind() == CredentialKind::App)
            }
        }
    }
}
