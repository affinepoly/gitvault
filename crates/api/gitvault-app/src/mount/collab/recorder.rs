//! Issue events, cross references and closing references, recorded by the
//! store wrappers in the call that writes the row (as legacy's model
//! callbacks write `issue_events` in the change's transaction).
//!
//! - [`Recorder::issue_saved`]: the events of a save
//!   (`gitvault_timeline::record::IssueSave::events`): renamed,
//!   closed/reopened, labeled/unlabeled, assigned/unassigned,
//!   milestoned/demilestoned, locked/unlocked. Called by the issue
//!   endpoints' store (`issue_writes`) and by the pull request store when
//!   it mirrors a pull request onto its issue (`pulls`).
//! - [`Recorder::event`]: one event (merged, review_requested, ...).
//! - [`Recorder::mentions`]: cross references from an issue, pull request
//!   or comment body to the issues it mentions
//!   (`gitvault_issues::references`), unique per pair.
//! - [`Recorder::close_referenced`]: on a merge into the default branch,
//!   closes the issues the pull request's body and commit messages close
//!   with a keyword (`close_issues_on_merge`,
//!   close_issue_references_dependency.rb:26-44).
//!
//! The actor is the request's user (`crate::actor`).

use std::sync::Arc;

use gitvault_api::shared::request::allowed;
use gitvault_core::auth::{Action, Principal};
use gitvault_core::ids::RepoId;
use gitvault_core::outbox::IssueAction;
use gitvault_core::refs::Oid;
use gitvault_git::compare::CompareReader;
use gitvault_issues::ids::{IssueNumber, LabelId, MilestoneId, UserId};
use gitvault_issues::references::IssueReference;
use gitvault_issues::{Issue, IssueState, IssueStore, MemIssueStore};
use gitvault_repos::store::{AccountLookup, RepoStore};
use gitvault_timeline::event::{EventPayload, EventType, NewEvent};
use gitvault_timeline::ids::Timestamp;
use gitvault_timeline::memory::MemEvents;
use gitvault_timeline::ports::EventStore;
use gitvault_timeline::record::{CrossReferenceStore, IssueSave, LabelSnapshot, MemCrossReferences, NewCrossReference};

use super::issue_writes::issue_event;
use super::now_or_never;
use super::outbox::Outbox;
use crate::state::Core;

/// Records issue events and cross references (see the module docs).
///
/// # Note
/// Cheap to clone: every field is shared.
#[derive(Clone)]
pub struct Recorder {
    /// Repositories, accounts and git.
    pub core: Arc<Core>,
    /// The shared issue store.
    pub issues: Arc<MemIssueStore>,
    /// The application outbox (closes record `issue.event`).
    pub outbox: Arc<Outbox>,
    /// The issue events the timeline reads.
    pub events: Arc<MemEvents>,
    /// The cross references the timeline reads.
    pub xrefs: Arc<MemCrossReferences>,
}

impl Recorder {
    /// Microseconds now.
    fn now() -> Timestamp {
        let micros =
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_micros() as i64);
        Timestamp(micros)
    }

    fn actor(&self) -> Option<UserId> {
        crate::actor::RequestActor::current().map(UserId)
    }

    fn append(&self, e: &NewEvent) {
        let _ = now_or_never(self.events.append(e));
    }

    /// Records the issue events of a save (see the module docs).
    ///
    /// # Parameters:
    /// - `old`: the issue as it was stored.
    /// - `new`: the issue as it is saved.
    pub fn issue_saved(&self, old: &Issue, new: &Issue) {
        let labels = now_or_never(self.issues.list_labels(new.repo)).and_then(Result::ok).unwrap_or_default();
        let milestones = now_or_never(self.issues.list_milestones(new.repo)).and_then(Result::ok).unwrap_or_default();
        let label = |id: LabelId| {
            labels.iter().find(|l| l.id == id).map(|l| LabelSnapshot { name: l.name.clone(), color: l.color.clone() })
        };
        let milestone = |id: MilestoneId| milestones.iter().find(|m| m.id == id).map(|m| m.title.clone());
        for e in (IssueSave { old, new }).events(self.actor(), Self::now(), &label, &milestone) {
            self.append(&e);
        }
        if old.body != new.body {
            if let Some(body) = &new.body {
                self.mentions(new, body);
            }
        }
    }

    /// Records one issue event.
    ///
    /// # Parameters:
    /// - `issue`: the issue the event is on.
    /// - `event`: the event type.
    /// - `actor`: who did it; the request's user when `None`.
    /// - `commit_id`: the commit, for `merged`, `closed`, `referenced`.
    /// - `payload`: the event's details, fitting `event`.
    pub fn event(&self, issue: &Issue, event: EventType, actor: Option<UserId>, commit_id: Option<String>, payload: EventPayload) {
        self.append(&NewEvent {
            issue_id: issue.id,
            repo_id: issue.repo,
            actor_id: actor.or_else(|| self.actor()),
            event,
            commit_id,
            commit_repo_id: None,
            at: Self::now(),
            payload,
        });
    }

    /// The issue a reference names, seen from `from` (`find_repository`:
    /// `owner/repo`, the owner's repository named like `from` for
    /// `owner#N`, else `from` itself).
    fn resolve(&self, from: &Issue, r: &IssueReference) -> Option<Issue> {
        let repo = match (&r.owner, &r.repo) {
            (None, _) => from.repo,
            (Some(owner), repo) => {
                let account = self.core.accounts.by_login(owner)?;
                let name = match repo {
                    Some(n) => n.clone(),
                    None => now_or_never(self.core.repos.get(from.repo))?.ok()??.name,
                };
                now_or_never(self.core.repos.find_by_name(account.id, &name))?.ok()??.id
            }
        };
        now_or_never(self.issues.issue(repo, IssueNumber(r.number)))?.ok()?
    }

    /// Records cross references to every other issue a text mentions.
    ///
    /// # Parameters:
    /// - `source`: the issue (or pull request) the text belongs to.
    /// - `text`: its body, or one of its comments.
    ///
    /// # Note
    /// Visibility is checked when the target's timeline is read.
    pub fn mentions(&self, source: &Issue, text: &str) {
        let actor = self.actor().or(Some(source.author));
        for r in IssueReference::parse_all(text) {
            let Some(target) = self.resolve(source, &r) else { continue };
            if target.id == source.id {
                continue;
            }
            let x = NewCrossReference {
                source: source.id,
                source_repo: source.repo,
                target: target.id,
                target_repo: target.repo,
                actor,
                at: Self::now(),
            };
            let _ = now_or_never(self.xrefs.add(&x));
        }
    }

    /// Closes the issues a merged pull request closes.
    ///
    /// # Parameters:
    /// - `pr_issue`: the pull request's backing issue.
    /// - `base_ref`: the branch it was merged into.
    /// - `body`: its body.
    /// - `commits`: the repository and `(base, head)` of its commits.
    /// - `actor`: who merged.
    ///
    /// # Note
    /// Only merges into the default branch close issues
    /// (`close_issues_on_merge_permitted?`). Closing references come from
    /// the body and the commit messages. The merging actor must be able to
    /// read the issue's repository (`can_access_repo?`); legacy's
    /// cross-repository write check is off by default
    /// (`issues_require_write_access_for_cross_repo_close`) and not
    /// applied. Pull requests are not closed this way.
    pub async fn close_referenced(
        &self,
        pr_issue: &Issue,
        base_ref: &str,
        body: Option<&str>,
        commits: Option<(RepoId, Oid, Oid)>,
        actor: UserId,
    ) {
        let Some(repo) = now_or_never(self.core.repos.get(pr_issue.repo)).and_then(Result::ok).flatten() else { return };
        if base_ref != repo.default_branch {
            return;
        }
        let mut texts: Vec<String> = body.map(str::to_owned).into_iter().collect();
        if let Some((repo_id, base, head)) = commits {
            if let Ok(oids) = self.core.git.rev_list(repo_id, &base, &head).await {
                if let Ok(summaries) = self.core.git.commit_summaries(repo_id, &oids).await {
                    texts.extend(summaries.into_iter().map(|s| s.message));
                }
            }
        }
        let principal = Principal::actor(actor.0);
        let mut done = Vec::new();
        for r in texts.iter().flat_map(|t| IssueReference::parse_all(t)).filter(|r| r.close) {
            let Some(mut target) = self.resolve(pr_issue, &r) else { continue };
            if target.is_pull_request() || target.state != IssueState::Open || done.contains(&target.id) {
                continue;
            }
            if !allowed(&*self.core, &principal, Action::ReadRefs, target.repo) {
                continue;
            }
            let old = target.clone();
            if !matches!(target.close(actor, None), Ok(true)) {
                continue;
            }
            if now_or_never(self.issues.save_issue(&target)).and_then(Result::ok).is_none() {
                continue;
            }
            done.push(target.id);
            let saved = now_or_never(self.issues.issue_by_id(target.id)).and_then(Result::ok).flatten().unwrap_or(target);
            self.issue_saved(&old, &saved);
            issue_event(&self.outbox, &saved, IssueAction::Closed, Some(actor.0), None);
        }
    }
}
