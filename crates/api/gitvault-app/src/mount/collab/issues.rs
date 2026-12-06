//! `gitvault-api-issues`: issues, labels, milestones, assignees, sub-issues.
//!
//! The store is [`Stores::issues`](super::Stores), whose number sequence
//! pull requests (`super::pulls::IssueBacked`) and discussions
//! (`IssueSequence`) share, as legacy numbers all three from one counter.
//!
//! The crate's own rules (`gitvault_issues::permissions`) take the caller's
//! role from [`IssuesBackend::repo_role`], which here is the full role
//! ladder (triage and maintain included) from the ability store; the
//! credential layer is [`super::access`] (`Perm::Issues`), applied to every
//! route. The endpoints write through [`OutboxIssues`] (outbox events).

use gitvault_api::repos::body::{repository_hash, HashOptions};
use gitvault_api::repos::ReposBackend;
use gitvault_issues::ids::UserId;
use gitvault_issues::{Issue, IssueKind};
use gitvault_api_pulls::PullQueries;
use gitvault_timeline::association::Associable;
use gitvault_api_issues::IssuesBackend;
use gitvault_authz::RepoRole;
use gitvault_core::auth::{CredentialKind, Principal};
use gitvault_core::ids::RepoId;
use gitvault_core::ports::RepoInfo;
use gitvault_repos::model::AccountKind;
use gitvault_repos::store::AccountLookup;
use serde_json::Value;

use super::issue_writes::OutboxIssues;
use super::{association, now_or_never, repo_row, user_role};
use crate::mount::people::simple_user_json;
use crate::state::Full;

impl IssuesBackend for Full {
    type Issues = OutboxIssues;

    fn issues(&self) -> &OutboxIssues {
        &self.collab.issue_writes
    }

    fn web_base(&self) -> String {
        self.core.config.web_base.clone()
    }

    /// The user's role from the ability store. Installations and app user
    /// tokens hold none (their grants cannot be read here); the credential
    /// of a token user was checked by `access::guard` before the handler.
    fn repo_role(&self, p: &Principal, repo: RepoId) -> Option<RepoRole> {
        match p {
            Principal::Anonymous | Principal::Installation { .. } => None,
            Principal::Actor { id, .. } => {
                if p.grant().is_some_and(|g| g.kind() == CredentialKind::App) {
                    return None;
                }
                user_role(self, *id, repo)
            }
        }
    }

    /// `CommentAuthorAssociation` over the application's stores
    /// ([`association`] documents what is approximated).
    fn author_association(&self, repo: &RepoInfo, issue: &Issue, viewer: &Principal) -> &'static str {
        let on = Associable::Issue { has_pull_request: issue.is_pull_request() };
        association::badge(self, on, repo.id, Some(issue.author.0), viewer.actor_id())
    }

    /// The pull request's `merged_at`.
    fn merged_at(&self, issue: &Issue) -> Option<i64> {
        let IssueKind::PullRequest(id) = issue.kind else { return None };
        let meta = now_or_never(self.collab.pulls.inner.meta(id)).and_then(Result::ok)?;
        meta.merged_at.map(|t| t as i64)
    }

    fn user_json(&self, user: UserId) -> Value {
        simple_user_json(self, user.0)
    }

    fn user_by_login(&self, login: &str) -> Option<UserId> {
        self.core.accounts.by_login(login).filter(|a| a.kind != AccountKind::Organization).map(|a| UserId(a.id))
    }

    /// Users with push access. Only the owner of a user-owned repository is
    /// known here: the ability store cannot list a repository's grants.
    fn assignable_users(&self, repo: RepoId) -> Vec<UserId> {
        match repo_row(self, repo) {
            Some(r) if r.owner_kind == AccountKind::User => vec![UserId(r.owner_id)],
            _ => Vec::new(),
        }
    }

    fn repository_json(&self, repo: &RepoInfo) -> Value {
        match repo_row(self, repo.id) {
            Some(r) => {
                let h = repository_hash(<Full as ReposBackend>::repos_config(self), &r, HashOptions::default());
                serde_json::to_value(&h).unwrap_or(Value::Null)
            }
            None => Value::Null,
        }
    }
}
