//! The issue store as the issue endpoints write it ([`OutboxIssues`]): the
//! shared [`AnyIssues`] plus, in the call that writes a row, its outbox
//! event (`issue.event` for opened / edited / closed / reopened,
//! `issue.changed` for labels, assignees, milestone, lock, sub-issues and
//! deletion). Timestamps and the comment counter are the store's own. Pull request writes
//! go through `super::pulls`, comments and reactions through
//! `super::timeline`; reads anywhere may use the shared store directly.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use gitvault_core::ids::RepoId;
use gitvault_core::outbox::{IssueAction, IssueChange, OutboxPayload};
use gitvault_issues::ids::{IssueId, IssueNumber, LabelId, MilestoneId, UserId};
use gitvault_issues::{
    Issue, IssueError, IssueState, IssueStore, Label, LabelSpec, Milestone, MilestoneSpec, NewIssue,
    SubIssueGraph,
};

use super::outbox::Outbox;
use super::recorder::Recorder;
use crate::stores::AnyIssues;

/// `issue.event` for `issue`.
pub fn issue_event(outbox: &Outbox, issue: &Issue, action: IssueAction, actor: Option<u64>, previous_body: Option<String>) {
    let payload = OutboxPayload::IssueEvent {
        issue_id: issue.id.0,
        pull_request: issue.is_pull_request(),
        action,
        body: issue.body.clone(),
        previous_body,
    };
    outbox.emit(issue.repo, actor, payload);
}

/// `issue.changed` for `issue`.
pub fn issue_changed(outbox: &Outbox, issue: &Issue, change: IssueChange) {
    let payload = OutboxPayload::IssueChanged { issue_id: issue.id.0, pull_request: issue.is_pull_request(), change };
    outbox.emit(issue.repo, None, payload);
}

/// See the module docs.
pub struct OutboxIssues {
    pub inner: Arc<AnyIssues>,
    pub outbox: Arc<Outbox>,
    /// The repository of each label and milestone seen, so a deletion (by
    /// id only) can name the issues it changes. Every endpoint looks a
    /// label or milestone up by repository before it changes it.
    owners: Mutex<HashMap<(bool, u64), RepoId>>,
    /// Issue events and cross references.
    recorder: Recorder,
}

impl OutboxIssues {
    pub fn new(inner: Arc<AnyIssues>, outbox: Arc<Outbox>, recorder: Recorder) -> Self {
        Self { inner, outbox, owners: Mutex::default(), recorder }
    }

    fn changed(&self, issue: &Issue, change: IssueChange) {
        issue_changed(&self.outbox, issue, change);
    }

    /// `issue.changed` for every issue of `repo` that `touches` matches.
    async fn changed_where(&self, repo: RepoId, change: IssueChange, touches: impl Fn(&Issue) -> bool) -> Result<(), IssueError> {
        for issue in self.inner.list_issues(repo).await?.iter().filter(|i| touches(i)) {
            self.changed(issue, change);
        }
        Ok(())
    }

    /// The issues of the label's or milestone's repository that `touches`
    /// matches (empty when its repository was never seen).
    async fn carrying(&self, owner: (bool, u64), touches: impl Fn(&Issue) -> bool) -> Result<Vec<Issue>, IssueError> {
        let repo = self.owners.lock().unwrap().get(&owner).copied();
        match repo {
            Some(r) => Ok(self.inner.list_issues(r).await?.into_iter().filter(|i| touches(i)).collect()),
            None => Ok(Vec::new()),
        }
    }

    fn seen_label(&self, l: &Label) {
        self.owners.lock().unwrap().insert((true, l.id.0), l.repo);
    }

    fn seen_milestone(&self, m: &Milestone) {
        self.owners.lock().unwrap().insert((false, m.id.0), m.repo);
    }

    async fn sub_issues_changed(&self, ids: &[IssueId]) -> Result<(), IssueError> {
        for id in ids {
            if let Some(issue) = self.inner.issue_by_id(*id).await? {
                self.changed(&issue, IssueChange::SubIssues);
            }
        }
        Ok(())
    }
}

impl IssueStore for OutboxIssues {
    async fn allocate_number(&self, repo: RepoId) -> Result<IssueNumber, IssueError> {
        self.inner.allocate_number(repo).await
    }
    async fn current_number(&self, repo: RepoId) -> Result<u64, IssueError> {
        self.inner.current_number(repo).await
    }
    async fn create_issue(&self, new: NewIssue, assignee_limit: usize) -> Result<Issue, IssueError> {
        let issue = self.inner.create_issue(new, assignee_limit).await?;
        issue_event(&self.outbox, &issue, IssueAction::Opened, Some(issue.author.0), None);
        if let Some(body) = &issue.body {
            self.recorder.mentions(&issue, body);
        }
        Ok(issue)
    }
    async fn issue(&self, repo: RepoId, number: IssueNumber) -> Result<Option<Issue>, IssueError> {
        self.inner.issue(repo, number).await
    }
    async fn issue_by_id(&self, id: IssueId) -> Result<Option<Issue>, IssueError> {
        self.inner.issue_by_id(id).await
    }
    async fn save_issue(&self, issue: &Issue) -> Result<(), IssueError> {
        let before = self.inner.issue_by_id(issue.id).await?;
        self.inner.save_issue(issue).await?;
        let Some(old) = before else {
            self.changed(issue, IssueChange::Other);
            return Ok(());
        };
        self.recorder.issue_saved(&old, issue);
        let mut same = issue.clone();
        same.created_at = old.created_at;
        same.updated_at = old.updated_at;
        same.closed_at = old.closed_at;
        same.comments = old.comments;
        if same == old {
            return Ok(());
        }
        let closed = match (old.state, issue.state) {
            (IssueState::Open, IssueState::Closed) => Some(true),
            (IssueState::Closed, IssueState::Open) => Some(false),
            _ => None,
        };
        let mut any = closed.is_some();
        if old.title != issue.title || old.body != issue.body {
            issue_event(&self.outbox, issue, IssueAction::Edited, None, old.body.clone());
            any = true;
        }
        match closed {
            Some(true) => issue_event(&self.outbox, issue, IssueAction::Closed, issue.closed_by.map(|u| u.0), None),
            Some(false) => issue_event(&self.outbox, issue, IssueAction::Reopened, None, None),
            None => {}
        }
        for (differs, change) in [
            (old.labels != issue.labels, IssueChange::Labels),
            (old.assignees != issue.assignees, IssueChange::Assignees),
            (old.milestone != issue.milestone, IssueChange::Milestone),
            (old.locked != issue.locked || old.lock_reason != issue.lock_reason, IssueChange::Lock),
        ] {
            if differs {
                self.changed(issue, change);
                any = true;
            }
        }
        if !any {
            self.changed(issue, IssueChange::Other);
        }
        Ok(())
    }
    async fn update_comment_count(&self, id: IssueId, count: u64) -> Result<(), IssueError> {
        self.inner.update_comment_count(id, count).await
    }
    async fn list_issues(&self, repo: RepoId) -> Result<Vec<Issue>, IssueError> {
        self.inner.list_issues(repo).await
    }
    async fn open_issue_count(&self, repo: RepoId) -> Result<u64, IssueError> {
        self.inner.open_issue_count(repo).await
    }
    async fn delete_issue(&self, id: IssueId) -> Result<(), IssueError> {
        let before = self.inner.issue_by_id(id).await?;
        self.inner.delete_issue(id).await?;
        if let Some(issue) = before {
            self.changed(&issue, IssueChange::Deleted);
        }
        Ok(())
    }
    async fn create_label(&self, repo: RepoId, spec: LabelSpec) -> Result<Label, IssueError> {
        let l = self.inner.create_label(repo, spec).await?;
        self.seen_label(&l);
        Ok(l)
    }
    async fn update_label(&self, id: LabelId, spec: LabelSpec) -> Result<Label, IssueError> {
        let l = self.inner.update_label(id, spec).await?;
        self.seen_label(&l);
        self.changed_where(l.repo, IssueChange::Labels, |i| i.labels.contains(&id)).await?;
        Ok(l)
    }
    async fn delete_label(&self, id: LabelId) -> Result<(), IssueError> {
        let carrying = self.carrying((true, id.0), |i| i.labels.contains(&id)).await?;
        self.inner.delete_label(id).await?;
        for issue in &carrying {
            self.changed(issue, IssueChange::Labels);
        }
        Ok(())
    }
    async fn label_by_name<'a>(&'a self, repo: RepoId, name: &'a str) -> Result<Option<Label>, IssueError> {
        let l = self.inner.label_by_name(repo, name).await?;
        if let Some(l) = &l {
            self.seen_label(l);
        }
        Ok(l)
    }
    async fn list_labels(&self, repo: RepoId) -> Result<Vec<Label>, IssueError> {
        let ls = self.inner.list_labels(repo).await?;
        ls.iter().for_each(|l| self.seen_label(l));
        Ok(ls)
    }
    async fn create_default_labels(&self, repo: RepoId) -> Result<Vec<Label>, IssueError> {
        let ls = self.inner.create_default_labels(repo).await?;
        ls.iter().for_each(|l| self.seen_label(l));
        Ok(ls)
    }
    async fn create_milestone(&self, repo: RepoId, spec: MilestoneSpec, by: UserId) -> Result<Milestone, IssueError> {
        let m = self.inner.create_milestone(repo, spec, by).await?;
        self.seen_milestone(&m);
        Ok(m)
    }
    async fn update_milestone(&self, id: MilestoneId, spec: MilestoneSpec) -> Result<Milestone, IssueError> {
        let m = self.inner.update_milestone(id, spec).await?;
        self.seen_milestone(&m);
        self.changed_where(m.repo, IssueChange::Milestone, |i| i.milestone == Some(id)).await?;
        Ok(m)
    }
    async fn delete_milestone(&self, id: MilestoneId) -> Result<(), IssueError> {
        let carrying = self.carrying((false, id.0), |i| i.milestone == Some(id)).await?;
        self.inner.delete_milestone(id).await?;
        for issue in &carrying {
            self.changed(issue, IssueChange::Milestone);
        }
        Ok(())
    }
    async fn milestone(&self, repo: RepoId, number: u64) -> Result<Option<Milestone>, IssueError> {
        let m = self.inner.milestone(repo, number).await?;
        if let Some(m) = &m {
            self.seen_milestone(m);
        }
        Ok(m)
    }
    async fn list_milestones(&self, repo: RepoId) -> Result<Vec<Milestone>, IssueError> {
        let ms = self.inner.list_milestones(repo).await?;
        ms.iter().for_each(|m| self.seen_milestone(m));
        Ok(ms)
    }
    async fn pin(&self, issue: IssueId) -> Result<bool, IssueError> {
        self.inner.pin(issue).await
    }
    async fn unpin(&self, issue: IssueId) -> Result<bool, IssueError> {
        self.inner.unpin(issue).await
    }
    async fn pinned(&self, repo: RepoId) -> Result<Vec<IssueId>, IssueError> {
        self.inner.pinned(repo).await
    }
    async fn add_sub_issue(&self, parent: IssueId, child: IssueId) -> Result<(), IssueError> {
        self.inner.add_sub_issue(parent, child).await?;
        self.sub_issues_changed(&[parent, child]).await
    }
    async fn remove_sub_issue(&self, parent: IssueId, child: IssueId) -> Result<bool, IssueError> {
        let removed = self.inner.remove_sub_issue(parent, child).await?;
        if removed {
            self.sub_issues_changed(&[parent, child]).await?;
        }
        Ok(removed)
    }
    async fn sub_issue_graph(&self) -> Result<SubIssueGraph, IssueError> {
        self.inner.sub_issue_graph().await
    }
}
