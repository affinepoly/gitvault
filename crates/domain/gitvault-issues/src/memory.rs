//! In-memory `IssueStore`. One `Mutex` over all state makes every method atomic.

use std::collections::{BTreeMap, HashMap};
use std::future::{ready, Future};
use std::sync::Mutex;

use crate::error::IssueError;
use crate::ids::{IssueId, IssueNumber, LabelId, MilestoneId, RepoId, UserId};
use crate::issue::{Issue, IssueState, NewIssue, PINNED_ISSUES_LIMIT};
use crate::label::{default_labels, Label, LabelSpec};
use crate::milestone::{Milestone, MilestoneSpec, MilestoneState};
use crate::store::IssueStore;
use crate::sub_issue::SubIssueGraph;

#[derive(Default)]
struct State {
    next_id: u64,
    issue_seq: HashMap<RepoId, u64>,
    milestone_seq: HashMap<RepoId, u64>,
    issues: BTreeMap<IssueId, Issue>,
    labels: BTreeMap<LabelId, Label>,
    milestones: BTreeMap<MilestoneId, Milestone>,
    pins: Vec<(RepoId, IssueId)>,
    graph: SubIssueGraph,
}

impl State {
    fn id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    fn next_number(&mut self, repo: RepoId) -> IssueNumber {
        let n = self.issue_seq.entry(repo).or_insert(0);
        *n += 1;
        IssueNumber(*n)
    }

    fn number_taken(&self, repo: RepoId, n: IssueNumber) -> bool {
        self.issues.values().any(|i| i.repo == repo && i.number == n)
    }

    fn check_refs(&self, repo: RepoId, labels: &[LabelId], milestone: Option<MilestoneId>) -> Result<(), IssueError> {
        if labels.iter().any(|l| self.labels.get(l).is_none_or(|x| x.repo != repo)) {
            return Err(IssueError::invalid("labels", "must be valid"));
        }
        if let Some(m) = milestone {
            // ensure_valid_milestone (issue.rb:2338-2343)
            if self.milestones.get(&m).is_none_or(|x| x.repo != repo) {
                return Err(IssueError::invalid("milestone", "must be valid"));
            }
        }
        Ok(())
    }

    fn label_name_taken(&self, repo: RepoId, name: &str, except: Option<LabelId>) -> bool {
        let lower = name.to_lowercase();
        self.labels.values().any(|l| l.repo == repo && Some(l.id) != except && l.lowercase_name() == lower)
    }

    fn insert_label(&mut self, repo: RepoId, spec: LabelSpec) -> Result<Label, IssueError> {
        let spec = spec.normalize_and_validate(true)?;
        if self.label_name_taken(repo, &spec.name, None) {
            return Err(IssueError::invalid("name", "has already been taken"));
        }
        let label = Label {
            id: LabelId(self.id()),
            repo,
            name: spec.name,
            color: spec.color.unwrap_or_default(),
            description: spec.description,
        };
        self.labels.insert(label.id, label.clone());
        Ok(label)
    }

    fn with_counts(&self, m: &Milestone) -> Milestone {
        let mut m = m.clone();
        let of = |s| self.issues.values().filter(|i| i.milestone == Some(m.id) && i.state == s).count() as u64;
        m.open_issues = of(IssueState::Open);
        m.closed_issues = of(IssueState::Closed);
        m
    }

    fn milestone_title_taken(&self, repo: RepoId, title: &str, except: Option<MilestoneId>) -> bool {
        self.milestones.values().any(|m| m.repo == repo && Some(m.id) != except && m.title == title)
    }

    fn create_issue(&mut self, new: NewIssue, limit: usize, now: i64) -> Result<Issue, IssueError> {
        new.validate(limit)?;
        self.check_refs(new.repo, &new.labels, new.milestone)?;
        let number = match new.number {
            Some(n) if n.0 > 0 && !self.number_taken(new.repo, n) => {
                let seq = self.issue_seq.entry(new.repo).or_insert(0);
                if n.0 > *seq {
                    *seq = n.0;
                }
                n
            }
            _ => self.next_number(new.repo),
        };
        let mut issue = Issue {
            id: IssueId(self.id()),
            repo: new.repo,
            number,
            kind: new.kind,
            author: new.author,
            title: new.title,
            body: new.body,
            state: IssueState::Open,
            state_reason: None,
            closed_by: None,
            locked: false,
            lock_reason: None,
            labels: Vec::new(),
            assignees: Vec::new(),
            milestone: new.milestone,
            created_at: now,
            updated_at: now,
            closed_at: None,
            comments: 0,
        };
        issue.set_labels(new.labels)?;
        issue.set_assignees(new.assignees, limit)?;
        self.issues.insert(issue.id, issue.clone());
        Ok(issue)
    }
}

/// In-memory adapter for tests and local runs. Timestamps come from the
/// wall clock unless [`MemIssueStore::set_now`] pins them.
#[derive(Default)]
pub struct MemIssueStore {
    state: Mutex<State>,
    fixed_now: Mutex<Option<i64>>,
}

impl MemIssueStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// Pins the store's clock to `now` (unix seconds); `None` returns to
    /// the wall clock.
    pub fn set_now(&self, now: Option<i64>) {
        *self.fixed_now.lock().expect("issue store clock poisoned") = now;
    }

    /// Unix seconds: the pinned time or the wall clock.
    fn now(&self) -> i64 {
        if let Some(t) = *self.fixed_now.lock().expect("issue store clock poisoned") {
            return t;
        }
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
    }

    fn with<T>(&self, f: impl FnOnce(&mut State) -> Result<T, IssueError>) -> Result<T, IssueError> {
        let mut s = self.state.lock().expect("issue store poisoned");
        f(&mut s)
    }
}

macro_rules! fut {
    ($self:ident, |$s:ident| $body:expr) => {
        ready($self.with(|$s| $body))
    };
}

impl IssueStore for MemIssueStore {
    fn allocate_number<'a>(&'a self, repo: RepoId) -> impl Future<Output = Result<IssueNumber, IssueError>> + Send + 'a {
        fut!(self, |s| Ok(s.next_number(repo)))
    }

    fn current_number<'a>(&'a self, repo: RepoId) -> impl Future<Output = Result<u64, IssueError>> + Send + 'a {
        fut!(self, |s| Ok(s.issue_seq.get(&repo).copied().unwrap_or(0)))
    }

    fn create_issue<'a>(&'a self, new: NewIssue, assignee_limit: usize) -> impl Future<Output = Result<Issue, IssueError>> + Send + 'a {
        let now = self.now();
        fut!(self, |s| s.create_issue(new, assignee_limit, now))
    }

    fn issue<'a>(&'a self, repo: RepoId, number: IssueNumber) -> impl Future<Output = Result<Option<Issue>, IssueError>> + Send + 'a {
        fut!(self, |s| Ok(s.issues.values().find(|i| i.repo == repo && i.number == number).cloned()))
    }

    fn issue_by_id<'a>(&'a self, id: IssueId) -> impl Future<Output = Result<Option<Issue>, IssueError>> + Send + 'a {
        fut!(self, |s| Ok(s.issues.get(&id).cloned()))
    }

    fn save_issue<'a>(&'a self, issue: &'a Issue) -> impl Future<Output = Result<(), IssueError>> + Send + 'a {
        let now = self.now();
        fut!(self, |s| {
            let old = s.issues.get(&issue.id).ok_or(IssueError::NotFound)?;
            if old.repo != issue.repo || old.number != issue.number {
                return Err(IssueError::invalid("number", "is invalid"));
            }
            s.check_refs(issue.repo, &issue.labels, issue.milestone)?;
            let mut row = issue.clone();
            row.created_at = old.created_at;
            row.comments = old.comments;
            row.updated_at = old.updated_at;
            // `set_state` (issue/state.rb:485-493): `closed_at ||= now` on
            // close, nil on reopen.
            row.closed_at = match row.state {
                IssueState::Closed => old.closed_at.or(Some(now)),
                IssueState::Open => None,
            };
            if row != *old {
                row.updated_at = now;
            }
            s.issues.insert(issue.id, row);
            Ok(())
        })
    }

    fn update_comment_count<'a>(&'a self, id: IssueId, count: u64) -> impl Future<Output = Result<(), IssueError>> + Send + 'a {
        let now = self.now();
        fut!(self, |s| {
            let row = s.issues.get_mut(&id).ok_or(IssueError::NotFound)?;
            if row.comments != count {
                row.comments = count;
                row.updated_at = now;
            }
            Ok(())
        })
    }

    fn list_issues<'a>(&'a self, repo: RepoId) -> impl Future<Output = Result<Vec<Issue>, IssueError>> + Send + 'a {
        fut!(self, |s| {
            let mut v: Vec<Issue> = s.issues.values().filter(|i| i.repo == repo).cloned().collect();
            v.sort_by_key(|i| i.number);
            Ok(v)
        })
    }

    fn delete_issue<'a>(&'a self, id: IssueId) -> impl Future<Output = Result<(), IssueError>> + Send + 'a {
        fut!(self, |s| {
            let issue = s.issues.get(&id).ok_or(IssueError::NotFound)?;
            if issue.is_pull_request() {
                return Err(IssueError::invalid("base", "pull requests cannot be deleted"));
            }
            s.issues.remove(&id);
            s.pins.retain(|(_, i)| *i != id);
            if let Some(p) = s.graph.parent(id) {
                s.graph.remove(p, id);
            }
            for c in s.graph.children(id) {
                s.graph.remove(id, c);
            }
            Ok(())
        })
    }

    fn create_label<'a>(&'a self, repo: RepoId, spec: LabelSpec) -> impl Future<Output = Result<Label, IssueError>> + Send + 'a {
        fut!(self, |s| s.insert_label(repo, spec))
    }

    fn update_label<'a>(&'a self, id: LabelId, spec: LabelSpec) -> impl Future<Output = Result<Label, IssueError>> + Send + 'a {
        fut!(self, |s| {
            let old = s.labels.get(&id).cloned().ok_or(IssueError::NotFound)?;
            let spec = spec.normalize_and_validate(false)?;
            // uniqueness only when the name changed (labelable.rb:190)
            if spec.name != old.name && s.label_name_taken(old.repo, &spec.name, Some(id)) {
                return Err(IssueError::invalid("name", "has already been taken"));
            }
            let label = Label { name: spec.name, color: spec.color.unwrap_or_default(), description: spec.description, ..old };
            s.labels.insert(id, label.clone());
            Ok(label)
        })
    }

    fn delete_label<'a>(&'a self, id: LabelId) -> impl Future<Output = Result<(), IssueError>> + Send + 'a {
        fut!(self, |s| {
            s.labels.remove(&id).ok_or(IssueError::NotFound)?;
            for i in s.issues.values_mut() {
                i.labels.retain(|l| *l != id);
            }
            Ok(())
        })
    }

    fn label_by_name<'a>(&'a self, repo: RepoId, name: &'a str) -> impl Future<Output = Result<Option<Label>, IssueError>> + Send + 'a {
        fut!(self, |s| {
            let lower = name.to_lowercase();
            Ok(s.labels.values().find(|l| l.repo == repo && l.lowercase_name() == lower).cloned())
        })
    }

    fn list_labels<'a>(&'a self, repo: RepoId) -> impl Future<Output = Result<Vec<Label>, IssueError>> + Send + 'a {
        fut!(self, |s| {
            let mut v: Vec<Label> = s.labels.values().filter(|l| l.repo == repo).cloned().collect();
            v.sort_by_key(|l| l.lowercase_name());
            Ok(v)
        })
    }

    fn create_default_labels<'a>(&'a self, repo: RepoId) -> impl Future<Output = Result<Vec<Label>, IssueError>> + Send + 'a {
        fut!(self, |s| {
            let mut out = Vec::new();
            for spec in default_labels() {
                if !s.label_name_taken(repo, &spec.name, None) {
                    out.push(s.insert_label(repo, spec)?);
                }
            }
            Ok(out)
        })
    }

    fn create_milestone<'a>(&'a self, repo: RepoId, spec: MilestoneSpec, by: UserId) -> impl Future<Output = Result<Milestone, IssueError>> + Send + 'a {
        fut!(self, |s| {
            spec.validate()?;
            if s.milestone_title_taken(repo, &spec.title, None) {
                return Err(IssueError::invalid("title", "has already been taken"));
            }
            let seq = s.milestone_seq.entry(repo).or_insert(0);
            *seq += 1;
            let number = *seq;
            let m = Milestone {
                id: MilestoneId(s.id()),
                repo,
                number,
                title: spec.title,
                description: spec.description,
                state: spec.state.unwrap_or(MilestoneState::Open),
                due_on: spec.due_on,
                created_by: by,
                open_issues: 0,
                closed_issues: 0,
            };
            s.milestones.insert(m.id, m.clone());
            Ok(m)
        })
    }

    fn update_milestone<'a>(&'a self, id: MilestoneId, spec: MilestoneSpec) -> impl Future<Output = Result<Milestone, IssueError>> + Send + 'a {
        fut!(self, |s| {
            let old = s.milestones.get(&id).cloned().ok_or(IssueError::NotFound)?;
            spec.validate()?;
            if s.milestone_title_taken(old.repo, &spec.title, Some(id)) {
                return Err(IssueError::invalid("title", "has already been taken"));
            }
            let m = Milestone {
                title: spec.title,
                description: spec.description,
                state: spec.state.unwrap_or(old.state),
                due_on: spec.due_on,
                ..old
            };
            s.milestones.insert(id, m.clone());
            Ok(s.with_counts(&m))
        })
    }

    fn delete_milestone<'a>(&'a self, id: MilestoneId) -> impl Future<Output = Result<(), IssueError>> + Send + 'a {
        fut!(self, |s| {
            s.milestones.remove(&id).ok_or(IssueError::NotFound)?;
            for i in s.issues.values_mut() {
                if i.milestone == Some(id) {
                    i.milestone = None;
                }
            }
            Ok(())
        })
    }

    fn milestone<'a>(&'a self, repo: RepoId, number: u64) -> impl Future<Output = Result<Option<Milestone>, IssueError>> + Send + 'a {
        fut!(self, |s| Ok(s.milestones.values().find(|m| m.repo == repo && m.number == number).map(|m| s.with_counts(m))))
    }

    fn list_milestones<'a>(&'a self, repo: RepoId) -> impl Future<Output = Result<Vec<Milestone>, IssueError>> + Send + 'a {
        fut!(self, |s| {
            let mut v: Vec<Milestone> = s.milestones.values().filter(|m| m.repo == repo).map(|m| s.with_counts(m)).collect();
            v.sort_by_key(|m| m.number);
            Ok(v)
        })
    }

    fn pin<'a>(&'a self, issue: IssueId) -> impl Future<Output = Result<bool, IssueError>> + Send + 'a {
        fut!(self, |s| {
            let i = s.issues.get(&issue).ok_or(IssueError::NotFound)?;
            if i.is_pull_request() {
                return Err(IssueError::invalid("issue", "pull requests cannot be pinned"));
            }
            let repo = i.repo;
            if s.pins.iter().any(|(_, x)| *x == issue) || s.pins.iter().filter(|(r, _)| *r == repo).count() >= PINNED_ISSUES_LIMIT {
                return Ok(false);
            }
            s.pins.push((repo, issue));
            Ok(true)
        })
    }

    fn unpin<'a>(&'a self, issue: IssueId) -> impl Future<Output = Result<bool, IssueError>> + Send + 'a {
        fut!(self, |s| {
            let before = s.pins.len();
            s.pins.retain(|(_, i)| *i != issue);
            Ok(s.pins.len() != before)
        })
    }

    fn pinned<'a>(&'a self, repo: RepoId) -> impl Future<Output = Result<Vec<IssueId>, IssueError>> + Send + 'a {
        fut!(self, |s| Ok(s.pins.iter().filter(|(r, _)| *r == repo).map(|(_, i)| *i).collect()))
    }

    fn add_sub_issue<'a>(&'a self, parent: IssueId, child: IssueId) -> impl Future<Output = Result<(), IssueError>> + Send + 'a {
        fut!(self, |s| {
            let p = s.issues.get(&parent).ok_or(IssueError::NotFound)?.is_pull_request();
            let c = s.issues.get(&child).ok_or(IssueError::NotFound)?.is_pull_request();
            s.graph.check_add(parent, child, p, c)?;
            s.graph.add(parent, child);
            Ok(())
        })
    }

    fn remove_sub_issue<'a>(&'a self, parent: IssueId, child: IssueId) -> impl Future<Output = Result<bool, IssueError>> + Send + 'a {
        fut!(self, |s| Ok(s.graph.remove(parent, child)))
    }

    fn sub_issue_graph<'a>(&'a self) -> impl Future<Output = Result<SubIssueGraph, IssueError>> + Send + 'a {
        fut!(self, |s| Ok(s.graph.clone()))
    }
}
