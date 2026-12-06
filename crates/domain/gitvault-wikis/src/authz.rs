//! The core [`Authorizer`] the write path uses for a wiki repository.
//!
//! The wiki has its own `RepoId`, but its permissions are the parent's,
//! bent by the wiki rules (`wiki_writable_by?`): with an open wiki, readers
//! (and on a public repository any signed-in user) may write; with a closed
//! wiki, pushers. `UpdateRefService` asks for `WriteRef` on the wiki id and
//! this adapter answers from the parent's decisions, so a narrowing
//! credential narrows wiki writes too.

use gitvault_core::auth::{Action, Authorizer, Credential, Decision, Principal};
use gitvault_core::ids::RepoId;

use crate::policy::{wiki_writable_by, WikiAccess, WikiSettings};
use crate::ports::WikiRepo;

pub struct WikiRefAuthorizer<'a, A: ?Sized> {
    pub base: &'a A,
    pub repo: WikiRepo,
    pub settings: WikiSettings,
    pub repo_public: bool,
}

impl<A: Authorizer + ?Sized> WikiRefAuthorizer<'_, A> {
    /// The caller's [`WikiAccess`] on the parent repository. Only a user
    /// with a full credential counts as "a signed-in user" for open wikis;
    /// tokens and installations need the parent's read or write decision.
    pub fn access(&self, p: &Principal) -> WikiAccess {
        let allow = |a| self.base.decide(p, a, self.repo.parent) == Decision::Allow;
        WikiAccess {
            signed_in_user: matches!(p, Principal::Actor { credential: Credential::Full, .. }),
            can_pull: allow(Action::ReadRefs),
            can_push: allow(Action::WriteRef),
        }
    }

    pub fn writable(&self, p: &Principal) -> bool {
        wiki_writable_by(&self.settings, self.repo_public, &self.access(p))
    }
}

impl<A: Authorizer + ?Sized> Authorizer for WikiRefAuthorizer<'_, A> {
    fn decide(&self, p: &Principal, action: Action, repo: RepoId) -> Decision {
        if repo != self.repo.wiki {
            return self.base.decide(p, action, repo);
        }
        match action {
            Action::ReadRefs => self.base.decide(p, Action::ReadRefs, self.repo.parent),
            Action::WriteRef if self.writable(p) => Decision::Allow,
            // Workflow files mean nothing in a wiki; keep the parent's rule.
            Action::WriteWorkflowRef if self.writable(p) => self.base.decide(p, Action::WriteWorkflowRef, self.repo.parent),
            Action::AdminRepo => self.base.decide(p, Action::AdminRepo, self.repo.parent),
            // Wikis have no protected branches to bypass.
            _ => Decision::Deny,
        }
    }
}
