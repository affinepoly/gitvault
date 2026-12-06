//! `gitvault-api-activity`: the events timelines.
//!
//! The store is the domain's in-memory one. Events are recorded by the
//! domain's outbox consumer (`gitvault_activity::consumer`), which the
//! in-process relay runs (`super::outbox`) with `Full` as its
//! [`ActivityDirectory`]: pushes (`PushEvent`, `CreateEvent`,
//! `DeleteEvent`) from the ref-update outbox, issues and pull requests
//! (`IssuesEvent`, `PullRequestEvent`) and comments (`IssueCommentEvent`).
//!
//! The private timelines need `event_reader` / `user_org_event_reader`
//! (`roles.rb:3171-3191`): the user themselves with classic scope `repo`,
//! or a granular credential that can read the user's (organization's)
//! events. A credential's scopes and resource grants are not visible from
//! the principal, so only a signed-in user without a narrowing credential
//! is a reader here; tokens see the public timelines (never looser than
//! legacy).

use gitvault_api::shared::request::allowed;
use gitvault_activity::filters::{FilterContext, Viewer};
use gitvault_activity::memory::MemEventStore;
use gitvault_activity::json::Json;
use gitvault_activity::ports::{
    ActivityDirectory, CommitFacts, FilterFacts, IssueFacts, PullFacts, PushCommits, RepoFacts, UserFacts,
};
use gitvault_activity::event::Event;
use gitvault_activity::{ActivityError, OrgId, RepoId, UserId};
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

/// What the activity consumer (`gitvault_activity::consumer`) reads when
/// it turns an outbox row into an event: the stores as they are when it
/// runs. Payload bodies are rendered for an anonymous reader; the event's
/// visibility follows the repository's (`public`), as legacy's does.
impl ActivityDirectory for Full {
    async fn repository(&self, repo: RepoId) -> Result<Option<RepoFacts>, ActivityError> {
        let Some(r) = repo_row(self, repo).filter(|r| r.active) else { return Ok(None) };
        Ok(Some(RepoFacts {
            id: r.id,
            name: r.name,
            owner_id: UserId(r.owner_id),
            owner_login: r.owner_login,
            owner_is_org: r.owner_kind == AccountKind::Organization,
            public: allowed(self, &Principal::Anonymous, Action::ReadRefs, repo),
            network_id: r.network_id.0,
            default_branch: r.default_branch,
            description: r.description,
            created_by: None,
        }))
    }

    async fn user(&self, user: UserId) -> Result<Option<UserFacts>, ActivityError> {
        Ok(self
            .core
            .accounts
            .by_id(user.0)
            .filter(|a| a.kind != AccountKind::Organization)
            .map(|a| UserFacts { id: user, display_login: a.login.clone(), login: a.login }))
    }

    async fn subscribers(&self, repo: RepoId) -> Result<Vec<UserId>, ActivityError> {
        use gitvault_notify::ports::SubscriptionStore as _;
        let list = self.collab.notify.subscriptions.list_subscribers(repo).await.unwrap_or_default();
        Ok(list.into_iter().filter(|s| !s.ignored).map(|s| UserId(s.user.0)).collect())
    }

    async fn readers(&self, repo: RepoId, candidates: Vec<UserId>) -> Result<Vec<UserId>, ActivityError> {
        Ok(candidates.into_iter().filter(|u| allowed(self, &Principal::actor(u.0), Action::ReadRefs, repo)).collect())
    }

    async fn org_members(&self, org: UserId) -> Result<Vec<UserId>, ActivityError> {
        use gitvault_orgs::OrgStore as _;
        Ok(match self.core.orgs.get_org(gitvault_orgs::OrgId(org.0)).await {
            Ok(o) => o.members().map(|(u, _)| UserId(u.0)).collect(),
            Err(_) => Vec::new(),
        })
    }

    /// The commits `before..after`, oldest first. Every commit counts as
    /// distinct: the in-memory application keeps no record of which
    /// commits earlier pushes brought in.
    async fn push_commits<'a>(&'a self, repo: RepoId, before: &'a str, after: &'a str) -> Result<PushCommits, ActivityError> {
        use gitvault_core::refs::Oid;
        use gitvault_git::compare::CompareReader as _;
        let (Some(before), Some(after)) = (Oid::new(before), Oid::new(after)) else { return Ok(PushCommits::default()) };
        let oids = self.core.git.rev_list(repo, &before, &after).await.unwrap_or_default();
        let skip = oids.len().saturating_sub(gitvault_activity::payload::COMMITS_LOADED);
        let summaries = self.core.git.commit_summaries(repo, &oids[skip..]).await.unwrap_or_default();
        Ok(PushCommits {
            total: oids.len() as u64,
            distinct: oids.len() as u64,
            commits: summaries
                .into_iter()
                .map(|c| CommitFacts {
                    sha: c.oid.as_str().to_owned(),
                    author_email: c.author.email,
                    author_name: c.author.name,
                    message: c.message,
                    distinct: true,
                })
                .collect(),
        })
    }

    async fn issue(&self, issue_id: u64) -> Result<Option<IssueFacts>, ActivityError> {
        use gitvault_issues::IssueStore as _;
        let Some(issue) = self.collab.issues.issue_by_id(gitvault_issues::ids::IssueId(issue_id)).await.ok().flatten()
        else {
            return Ok(None);
        };
        let Some(json) = gitvault_api_issues::issue_search_json(self, &Principal::Anonymous, &issue).await else {
            return Ok(None);
        };
        Ok(Json::parse(json).map(|json| IssueFacts { number: issue.number.0, author: UserId(issue.author.0), json }))
    }

    async fn pull_request(&self, issue_id: u64) -> Result<Option<PullFacts>, ActivityError> {
        use gitvault_core::ports::RepoDirectory as _;
        use gitvault_issues::IssueStore as _;
        use gitvault_pulls::ports::PullStore as _;
        let Some(issue) = self.collab.issues.issue_by_id(gitvault_issues::ids::IssueId(issue_id)).await.ok().flatten()
        else {
            return Ok(None);
        };
        let Some(pull) = self.collab.pulls.get(issue.repo, issue.number).await.ok().flatten() else { return Ok(None) };
        let Some(repo) = self.core.directory.get(issue.repo).await else { return Ok(None) };
        let Some(body) = gitvault_api_pulls::PullJson::full(self, &Principal::Anonymous, &repo, pull).await else {
            return Ok(None);
        };
        Ok(Json::parse(body).map(|json| PullFacts { number: issue.number.0, json }))
    }

    async fn comment(&self, comment_id: u64) -> Result<Option<Json>, ActivityError> {
        use gitvault_core::ports::RepoDirectory as _;
        use gitvault_issues::IssueStore as _;
        use gitvault_timeline::ports::CommentStore as _;
        let Ok(c) = self.collab.timeline.comments.get(gitvault_timeline::ids::CommentId(comment_id)).await else {
            return Ok(None);
        };
        let Some(issue) = self.collab.issues.issue_by_id(c.issue_id).await.ok().flatten() else { return Ok(None) };
        let Some(repo) = self.core.directory.get(issue.repo).await else { return Ok(None) };
        Ok(gitvault_api_timeline::CommentJson::rest(self, &repo, &issue, &c).await.and_then(Json::parse))
    }
}
