//! Which issue events a change records, and cross references.
//!
//! Legacy writes `issue_events` rows from the model callbacks of the change
//! itself (packages/issues/app/models/issue.rb, issue/state.rb,
//! labelable/assignable dependencies): one row per label added or removed,
//! per assignee added or removed, a `demilestoned`/`milestoned` pair for a
//! milestone change, `renamed` for a title change, `closed`/`reopened` for
//! a state change and `locked`/`unlocked`. [`IssueSave::events`] derives
//! the same rows from the issue before and after a save.
//!
//! Cross references (`cross_references` table, packages/issues
//! CrossReference): an issue, pull request or comment whose text mentions
//! another issue records one reference from its issue (the source) to the
//! mentioned one (the target), unique per pair, shown on the target's
//! timeline as `cross-referenced`.

use std::collections::BTreeMap;
use std::future::{ready, Future};
use std::sync::Mutex;

use gitvault_issues::ids::{LabelId, MilestoneId};
use gitvault_issues::{Issue, IssueState, StateReason};

use crate::error::TimelineError;
use crate::event::{EventPayload, EventType, NewEvent};
use crate::ids::{CrossReferenceId, IssueId, RepoId, Timestamp, UserId};

/// A label as an event snapshots it (`issue_event_details` label columns).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LabelSnapshot {
    /// The label's name when the event was recorded.
    pub name: String,
    /// The label's color (six hex digits) when the event was recorded.
    pub color: String,
}

/// One save of an issue: the row before and after it.
#[derive(Clone, Copy, Debug)]
pub struct IssueSave<'a> {
    /// The issue as it was stored.
    pub old: &'a Issue,
    /// The issue as it is saved.
    pub new: &'a Issue,
}

impl IssueSave<'_> {
    /// The `state_reason` a closed/reopened event stores: the issue's
    /// stored reason (`completed` is stored as none, issue/state.rb:93-98).
    fn state_reason(issue: &Issue) -> Option<String> {
        match issue.state_reason {
            None | Some(StateReason::Completed) => None,
            Some(r) => Some(r.as_str().to_owned()),
        }
    }

    /// The issue events this save records (see the module docs).
    ///
    /// # Parameters:
    /// - `actor`: the user who saved, the actor of every event (a close
    ///   without one falls back to the issue's closer).
    /// - `at`: when the events happen.
    /// - `label`: resolves a label id to its snapshot.
    /// - `milestone`: resolves a milestone id to its title.
    ///
    /// # Note
    /// An unknown label or milestone (deleted meanwhile) records an empty
    /// name.
    ///
    /// # Returns
    /// The events in recording order: renamed, closed/reopened, labeled,
    /// unlabeled, assigned, unassigned, demilestoned, milestoned,
    /// locked/unlocked. Empty when nothing visible changed.
    pub fn events(
        &self,
        actor: Option<UserId>,
        at: Timestamp,
        label: &dyn Fn(LabelId) -> Option<LabelSnapshot>,
        milestone: &dyn Fn(MilestoneId) -> Option<String>,
    ) -> Vec<NewEvent> {
        let mut out = Vec::new();
        let mut push = |event: EventType, actor: Option<UserId>, payload: EventPayload| {
            out.push(NewEvent {
                issue_id: self.new.id,
                repo_id: self.new.repo,
                actor_id: actor,
                event,
                commit_id: None,
                commit_repo_id: None,
                at,
                payload,
            })
        };
        if self.old.title != self.new.title {
            push(EventType::Renamed, actor, EventPayload::Rename { from: self.old.title.clone(), to: self.new.title.clone() });
        }
        match (self.old.state, self.new.state) {
            (IssueState::Open, IssueState::Closed) => {
                push(EventType::Closed, actor.or(self.new.closed_by), EventPayload::State { state_reason: Self::state_reason(self.new) })
            }
            (IssueState::Closed, IssueState::Open) => {
                push(EventType::Reopened, actor, EventPayload::State { state_reason: Self::state_reason(self.new) })
            }
            _ => {}
        }
        let snapshot = |id: LabelId| {
            let l = label(id).unwrap_or(LabelSnapshot { name: String::new(), color: String::new() });
            EventPayload::Label { label_id: Some(id), name: l.name, color: l.color, text_color: None }
        };
        for id in self.new.labels.iter().filter(|l| !self.old.labels.contains(l)) {
            push(EventType::Labeled, actor, snapshot(*id));
        }
        for id in self.old.labels.iter().filter(|l| !self.new.labels.contains(l)) {
            push(EventType::Unlabeled, actor, snapshot(*id));
        }
        for u in self.new.assignees.iter().filter(|u| !self.old.assignees.contains(u)) {
            push(EventType::Assigned, actor, EventPayload::Assignment { assignee: *u, assigner: actor });
        }
        for u in self.old.assignees.iter().filter(|u| !self.new.assignees.contains(u)) {
            push(EventType::Unassigned, actor, EventPayload::Assignment { assignee: *u, assigner: actor });
        }
        if self.old.milestone != self.new.milestone {
            if let Some(m) = self.old.milestone {
                let title = milestone(m).unwrap_or_default();
                push(EventType::Demilestoned, actor, EventPayload::Milestone { milestone_id: Some(m), title });
            }
            if let Some(m) = self.new.milestone {
                let title = milestone(m).unwrap_or_default();
                push(EventType::Milestoned, actor, EventPayload::Milestone { milestone_id: Some(m), title });
            }
        }
        match (self.old.locked, self.new.locked) {
            (false, true) => push(
                EventType::Locked,
                actor,
                EventPayload::Locked { lock_reason: self.new.lock_reason.map(|r| r.as_str().to_owned()) },
            ),
            (true, false) => push(EventType::Unlocked, actor, EventPayload::None),
            _ => {}
        }
        out
    }
}

/// A `cross_references` row: `source` mentions `target`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CrossReference {
    /// The row id.
    pub id: CrossReferenceId,
    /// The issue (or pull request) whose text mentions the target.
    pub source: IssueId,
    /// The source's repository.
    pub source_repo: RepoId,
    /// The mentioned issue.
    pub target: IssueId,
    /// The target's repository.
    pub target_repo: RepoId,
    /// Who wrote the mention.
    pub actor: Option<UserId>,
    /// When it was recorded.
    pub created_at: Timestamp,
    /// When it last changed.
    pub updated_at: Timestamp,
}

/// What a caller supplies to record a cross reference.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewCrossReference {
    /// The issue whose text mentions the target.
    pub source: IssueId,
    /// The source's repository.
    pub source_repo: RepoId,
    /// The mentioned issue.
    pub target: IssueId,
    /// The target's repository.
    pub target_repo: RepoId,
    /// Who wrote the mention.
    pub actor: Option<UserId>,
    /// When it is recorded.
    pub at: Timestamp,
}

/// The `cross_references` table, unique on `(source, target)`.
pub trait CrossReferenceStore {
    /// Records a cross reference unless the pair exists.
    ///
    /// # Parameters:
    /// - `r`: the reference to record.
    ///
    /// # Returns
    /// Ok() and the new row, or Ok(None) when the pair existed.
    ///
    /// # Errors
    /// When the store fails.
    fn add<'a>(
        &'a self,
        r: &'a NewCrossReference,
    ) -> impl Future<Output = Result<Option<CrossReference>, TimelineError>> + Send + 'a;

    /// The references whose target is an issue.
    ///
    /// # Parameters:
    /// - `issue`: the target.
    ///
    /// # Returns
    /// Ok() and the rows, oldest first.
    ///
    /// # Errors
    /// When the store fails.
    fn list_for_target(&self, issue: IssueId) -> impl Future<Output = Result<Vec<CrossReference>, TimelineError>> + Send + '_;
}

#[derive(Default)]
struct XRefs {
    rows: BTreeMap<u64, CrossReference>,
    next: u64,
}

/// An in-memory [`CrossReferenceStore`].
#[derive(Default)]
pub struct MemCrossReferences(Mutex<XRefs>);

impl CrossReferenceStore for MemCrossReferences {
    fn add<'a>(
        &'a self,
        r: &'a NewCrossReference,
    ) -> impl Future<Output = Result<Option<CrossReference>, TimelineError>> + Send + 'a {
        let mut g = self.0.lock().unwrap();
        if g.rows.values().any(|x| x.source == r.source && x.target == r.target) {
            return ready(Ok(None));
        }
        g.next += 1;
        let row = CrossReference {
            id: CrossReferenceId(g.next),
            source: r.source,
            source_repo: r.source_repo,
            target: r.target,
            target_repo: r.target_repo,
            actor: r.actor,
            created_at: r.at,
            updated_at: r.at,
        };
        g.rows.insert(row.id.0, row.clone());
        ready(Ok(Some(row)))
    }

    fn list_for_target(&self, issue: IssueId) -> impl Future<Output = Result<Vec<CrossReference>, TimelineError>> + Send + '_ {
        ready(Ok(self.0.lock().unwrap().rows.values().filter(|x| x.target == issue).cloned().collect()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gitvault_issues::{IssueStore, MemIssueStore, NewIssue};

    async fn issue() -> Issue {
        let new = NewIssue::new(gitvault_core::ids::RepoId::new(1).unwrap(), UserId(1), "T");
        let mut i = MemIssueStore::new().create_issue(new, 10).await.unwrap();
        i.labels = vec![LabelId(1)];
        i
    }

    #[tokio::test]
    async fn a_save_records_one_event_per_change() {
        let old = issue().await;
        let mut new = old.clone();
        new.title = "U".into();
        new.labels = vec![LabelId(2)];
        new.assignees = vec![UserId(3)];
        new.close(UserId(9), None).unwrap();
        let label = |id: LabelId| Some(LabelSnapshot { name: format!("l{}", id.0), color: "fff".into() });
        let evs = IssueSave { old: &old, new: &new }.events(Some(UserId(9)), Timestamp(5), &label, &|_| None);
        let kinds: Vec<_> = evs.iter().map(|e| e.event.as_str()).collect();
        assert_eq!(kinds, ["renamed", "closed", "labeled", "unlabeled", "assigned"]);
        assert_eq!(evs[1].actor_id, Some(UserId(9)));
        assert_eq!(evs[1].payload, EventPayload::State { state_reason: None });
        assert!(IssueSave { old: &old, new: &old }.events(None, Timestamp(5), &label, &|_| None).is_empty());
    }

    #[tokio::test]
    async fn cross_references_are_unique_per_pair() {
        let s = MemCrossReferences::default();
        let r = gitvault_core::ids::RepoId::new(1).unwrap();
        let x = NewCrossReference { source: IssueId(1), source_repo: r, target: IssueId(2), target_repo: r, actor: None, at: Timestamp(1) };
        assert!(s.add(&x).await.unwrap().is_some());
        assert!(s.add(&x).await.unwrap().is_none());
        assert_eq!(s.list_for_target(IssueId(2)).await.unwrap().len(), 1);
    }
}
