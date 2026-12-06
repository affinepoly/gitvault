//! The Issue model (legacy packages/issues/app/models/issue.rb and
//! issue/state.rb, issue/state_reason_dependency.rb).
//!
//! Every pull request is backed by an issue row, so [`Issue`] carries an
//! [`IssueKind`]; rules that differ for PRs are noted per method.

use crate::error::{Errors, IssueError};
use crate::ids::{IssueId, IssueNumber, LabelId, MilestoneId, PullRequestId, RepoId, UserId};
use crate::validation::{bytesize_message, is_blank, length_message, MYSQL_UNICODE_BLOB_LIMIT};

/// `TITLE_BYTESIZE_LIMIT = 1024` (issue.rb:123).
pub const TITLE_BYTESIZE_LIMIT: usize = 1024;
/// `LABEL_LIMIT = 100` (issue.rb:124).
pub const LABEL_LIMIT: usize = 100;
/// Body byte limit, `MYSQL_UNICODE_BLOB_LIMIT` (issue.rb:141).
pub const BODY_BYTESIZE_LIMIT: usize = MYSQL_UNICODE_BLOB_LIMIT;
/// Body character limit on create, `MYSQL_UNICODE_BLOB_LIMIT / 4` (issue.rb:142).
pub const BODY_CHAR_LIMIT: usize = MYSQL_UNICODE_BLOB_LIMIT / 4;
/// `DEFAULT_ASSIGNEE_LIMIT = 10` (issue/assignment_dependency.rb:14). Legacy
/// reads `repository.plan_limit(:issue_pr_assignees)` first (:123); plan
/// limits are not ported, so callers may pass their own limit.
pub const ASSIGNEE_LIMIT: usize = 10;
/// `PINNED_ISSUES_LIMIT = 3` (repository/pinned_issues_dependency.rb:11).
pub const PINNED_ISSUES_LIMIT: usize = 3;

/// `States = %w(open closed)` (issue/state.rb:11).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum IssueState {
    Open,
    Closed,
}

impl IssueState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Closed => "closed",
        }
    }
}

/// `state_reason` (issue/state_reason_dependency.rb:22-26). `Completed` is
/// never stored: legacy keeps it as NULL (`COMPLETED = nil`, :55; state.rb:111).
/// In an [`Issue`] it is therefore `None` + `Closed`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StateReason {
    Completed,
    NotPlanned,
    Reopened,
    Duplicate,
}

impl StateReason {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "completed" => Some(Self::Completed),
            "not_planned" => Some(Self::NotPlanned),
            "reopened" => Some(Self::Reopened),
            "duplicate" => Some(Self::Duplicate),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Completed => "completed",
            Self::NotPlanned => "not_planned",
            Self::Reopened => "reopened",
            Self::Duplicate => "duplicate",
        }
    }

    /// Stored form: `completed` is NULL (state.rb:108-112).
    fn stored(r: Option<Self>) -> Option<Self> {
        match r {
            Some(Self::Completed) => None,
            other => other,
        }
    }
}

/// `LOCK_REASONS = ["off-topic", "too heated", "resolved", "spam"]` (issue.rb:133).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LockReason {
    OffTopic,
    TooHeated,
    Resolved,
    Spam,
}

impl LockReason {
    /// Case-insensitive, as `Issue#lock` downcases before checking (issue.rb:1827).
    pub fn parse(s: &str) -> Option<Self> {
        match s.to_lowercase().as_str() {
            "off-topic" => Some(Self::OffTopic),
            "too heated" => Some(Self::TooHeated),
            "resolved" => Some(Self::Resolved),
            "spam" => Some(Self::Spam),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::OffTopic => "off-topic",
            Self::TooHeated => "too heated",
            Self::Resolved => "resolved",
            Self::Spam => "spam",
        }
    }
}

/// Whether the row is a plain issue or backs a pull request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IssueKind {
    Issue,
    PullRequest(PullRequestId),
}

/// Input for creating an issue (or a PR's backing issue).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewIssue {
    pub repo: RepoId,
    pub author: UserId,
    pub title: String,
    pub body: Option<String>,
    pub kind: IssueKind,
    pub labels: Vec<LabelId>,
    pub assignees: Vec<UserId>,
    pub milestone: Option<MilestoneId>,
    /// Explicit number (imports/transfers). Used only when non-zero and free;
    /// otherwise the next sequence number is allocated (issue.rb:3167-3176, 3188-3198).
    pub number: Option<IssueNumber>,
}

impl NewIssue {
    pub fn new(repo: RepoId, author: UserId, title: impl Into<String>) -> Self {
        Self {
            repo,
            author,
            title: title.into(),
            body: None,
            kind: IssueKind::Issue,
            labels: Vec::new(),
            assignees: Vec::new(),
            milestone: None,
            number: None,
        }
    }

    /// Create-time validations (issue.rb:139-151 and assignment_dependency.rb:512-514).
    pub fn validate(&self, assignee_limit: usize) -> Result<(), IssueError> {
        let mut e = Errors::default();
        title_errors(&self.title, &mut e);
        body_errors(self.body.as_deref(), true, &mut e);
        labels_errors(self.labels.len(), &mut e);
        assignees_errors(self.assignees.len(), assignee_limit, &mut e);
        e.finish()
    }
}

fn title_errors(title: &str, e: &mut Errors) {
    // validates_presence_of :title (issue.rb:139)
    if is_blank(title) {
        e.add("title", "can't be blank");
    }
    // bytesize: { maximum: TITLE_BYTESIZE_LIMIT } (issue.rb:146)
    if title.len() > TITLE_BYTESIZE_LIMIT {
        e.add("title", bytesize_message(TITLE_BYTESIZE_LIMIT));
    }
}

fn body_errors(body: Option<&str>, new_record: bool, e: &mut Errors) {
    let Some(body) = body else { return };
    // bytesize maximum with message "is too long" (issue.rb:141)
    if body.len() > BODY_BYTESIZE_LIMIT {
        e.add("body", "is too long");
    }
    // length maximum on create only (issue.rb:142)
    if new_record && body.chars().count() > BODY_CHAR_LIMIT {
        e.add("body", length_message(BODY_CHAR_LIMIT));
    }
}

fn labels_errors(n: usize, e: &mut Errors) {
    // issue.rb:151
    if n > LABEL_LIMIT {
        e.add("labels", format!("can have a maximum of {LABEL_LIMIT} labels"));
    }
}

fn assignees_errors(n: usize, limit: usize, e: &mut Errors) {
    // assignment_dependency.rb:512-514
    if n > limit {
        e.add("assignees", format!("You may not add more than {limit} assignee(s)"));
    }
}

/// Removes runs of four or more combining marks, as `strip_spammy_unicode_from`
/// does (issue.rb:3162-3164).
pub fn strip_spammy_unicode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut run: Vec<char> = Vec::new();
    let flush = |run: &mut Vec<char>, out: &mut String| {
        if run.len() < 4 {
            out.extend(run.iter());
        }
        run.clear();
    };
    for c in input.chars() {
        if is_combining_mark(c) {
            run.push(c);
        } else {
            flush(&mut run, &mut out);
            out.push(c);
        }
    }
    flush(&mut run, &mut out);
    out
}

/// Approximates `\p{M}` with the main combining-mark blocks.
fn is_combining_mark(c: char) -> bool {
    matches!(c as u32,
        0x0300..=0x036F | 0x0483..=0x0489 | 0x0591..=0x05BD | 0x0610..=0x061A | 0x064B..=0x065F
        | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x20D0..=0x20FF | 0xFE20..=0xFE2F)
}

/// An issue row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Issue {
    pub id: IssueId,
    pub repo: RepoId,
    pub number: IssueNumber,
    pub kind: IssueKind,
    pub author: UserId,
    pub title: String,
    pub body: Option<String>,
    pub state: IssueState,
    /// Stored reason; `None` while closed means completed.
    pub state_reason: Option<StateReason>,
    /// The actor of the last close (legacy derives it from the last `closed`
    /// event, state.rb:390-401). Needed by the author close rule.
    pub closed_by: Option<UserId>,
    pub locked: bool,
    /// Reason of the active lock (legacy reads the last `locked` event, issue.rb:1765-1770).
    pub lock_reason: Option<LockReason>,
    pub labels: Vec<LabelId>,
    pub assignees: Vec<UserId>,
    pub milestone: Option<MilestoneId>,
    /// `created_at`, unix seconds (UTC). Set by the store on insert.
    pub created_at: i64,
    /// `updated_at`, unix seconds. The store bumps it whenever a save
    /// changes the row (ActiveRecord timestamps, plus the `touch` calls on
    /// label changes, issue.rb:1168-1309) and when the comment counter
    /// changes (`update_attribute(:issue_comments_count)`, issue.rb:2884).
    pub updated_at: i64,
    /// `closed_at`, unix seconds: set on the first close and cleared on
    /// reopen by the store (`set_state`, issue/state.rb:485-493).
    pub closed_at: Option<i64>,
    /// `issue_comments_count`: the counter cache of the issue's non-spammy
    /// comments (issue.rb:2884-2886). Written only through
    /// [`IssueStore::update_comment_count`](crate::IssueStore::update_comment_count);
    /// `save_issue` keeps the stored value.
    pub comments: u64,
}

impl Issue {
    pub fn is_pull_request(&self) -> bool {
        matches!(self.kind, IssueKind::PullRequest(_))
    }

    /// The reason as the API reports it: `completed` for a closed issue with a
    /// NULL reason; always `None` for PRs.
    pub fn effective_state_reason(&self) -> Option<StateReason> {
        if self.is_pull_request() {
            return None;
        }
        match (self.state, self.state_reason) {
            (IssueState::Closed, None) => Some(StateReason::Completed),
            (_, r) => r,
        }
    }

    /// `unplanned?` (state.rb:23-25).
    pub fn is_unplanned(&self) -> bool {
        matches!(self.state_reason, Some(StateReason::NotPlanned | StateReason::Duplicate))
    }

    /// Validates a title/body edit (update path: body char limit does not apply).
    pub fn validate_edit(title: Option<&str>, body: Option<&str>) -> Result<(), IssueError> {
        let mut e = Errors::default();
        if let Some(t) = title {
            title_errors(t, &mut e);
        }
        body_errors(body, false, &mut e);
        e.finish()
    }

    /// Closes with `reason` (`completed` when `None`). PRs ignore the reason
    /// (state.rb:108-113). Returns `Ok(false)` when already closed with the same
    /// stored reason (state.rb:115-120), `Invalid` when the transition is not
    /// permitted (state_reason_dependency.rb:66-83).
    pub fn close(&mut self, by: UserId, reason: Option<StateReason>) -> Result<bool, IssueError> {
        let new_reason = if self.is_pull_request() { None } else { StateReason::stored(reason) };
        if self.state == IssueState::Closed && new_reason == self.state_reason {
            return Ok(false);
        }
        self.transition(IssueState::Closed, new_reason)?;
        self.closed_by = Some(by);
        Ok(true)
    }

    /// `reopen!` (state.rb:31-33): opens with reason `reopened` (none for PRs).
    pub fn reopen(&mut self) -> Result<bool, IssueError> {
        self.open_with(Some(StateReason::Reopened))
    }

    /// `open(opener, state_reason:)` (state.rb:44-60). No-op when already open
    /// with the same reason. Note `closed(not_planned) -> open(None)` is not a
    /// permitted transition; use [`Issue::reopen`].
    pub fn open_with(&mut self, reason: Option<StateReason>) -> Result<bool, IssueError> {
        let new_reason = if self.is_pull_request() { None } else { StateReason::stored(reason) };
        if self.state == IssueState::Open && new_reason == self.state_reason {
            return Ok(false);
        }
        self.transition(IssueState::Open, new_reason)?;
        Ok(true)
    }

    fn transition(&mut self, to: IssueState, reason: Option<StateReason>) -> Result<(), IssueError> {
        if !self.is_pull_request() && !transition_permitted(self.state, self.state_reason, to, reason) {
            return Err(IssueError::invalid("state_reason", "Cannot transition to this state"));
        }
        self.state = to;
        self.state_reason = reason;
        Ok(())
    }

    /// `Issue#lock` (issue.rb:1824-1845). `Ok(false)` when already locked.
    /// Legacy silently ignores an unknown reason; here it is `Invalid`.
    pub fn lock(&mut self, reason: Option<&str>) -> Result<bool, IssueError> {
        let reason = match reason {
            None => None,
            Some(r) => Some(
                LockReason::parse(r).ok_or_else(|| IssueError::invalid("lock_reason", "is not included in the list"))?,
            ),
        };
        if self.locked {
            return Ok(false);
        }
        self.locked = true;
        self.lock_reason = reason;
        Ok(true)
    }

    /// `Issue#unlock` (issue.rb:1847-1867). `Ok(false)` when not locked.
    pub fn unlock(&mut self) -> bool {
        if !self.locked {
            return false;
        }
        self.locked = false;
        self.lock_reason = None;
        true
    }

    /// Replaces the label set (deduplicated, order kept). Enforces `LABEL_LIMIT`.
    pub fn set_labels(&mut self, labels: Vec<LabelId>) -> Result<(), IssueError> {
        let labels = dedup(labels);
        let mut e = Errors::default();
        labels_errors(labels.len(), &mut e);
        e.finish()?;
        self.labels = labels;
        Ok(())
    }

    /// Replaces the assignees (deduplicated). Legacy's `replace_assignees`
    /// silently keeps the first `limit` (assignment_dependency.rb:80-84) while
    /// the validation path errors (:512-514); this errors.
    pub fn set_assignees(&mut self, assignees: Vec<UserId>, limit: usize) -> Result<(), IssueError> {
        let assignees = dedup(assignees);
        let mut e = Errors::default();
        assignees_errors(assignees.len(), limit, &mut e);
        e.finish()?;
        self.assignees = assignees;
        Ok(())
    }
}

fn dedup<T: PartialEq + Copy>(v: Vec<T>) -> Vec<T> {
    let mut out: Vec<T> = Vec::with_capacity(v.len());
    for x in v {
        if !out.contains(&x) {
            out.push(x);
        }
    }
    out
}

/// `PermittedTransitions` (state_reason_dependency.rb:56-63). Reasons are in
/// stored form (`None` = completed / no reason).
pub fn transition_permitted(
    from: IssueState,
    from_reason: Option<StateReason>,
    to: IssueState,
    to_reason: Option<StateReason>,
) -> bool {
    use IssueState::*;
    use StateReason::*;
    match (from, to) {
        (Open, Closed) => matches!(to_reason, None | Some(NotPlanned) | Some(Duplicate))
            && matches!(from_reason, None | Some(Reopened) | Some(NotPlanned) | Some(Duplicate)),
        (Closed, Open) => match to_reason {
            None => from_reason.is_none(),
            Some(Reopened) => matches!(from_reason, None | Some(NotPlanned) | Some(Duplicate)),
            _ => false,
        },
        (Closed, Closed) => match from_reason {
            None => matches!(to_reason, Some(NotPlanned) | Some(Duplicate)),
            Some(NotPlanned) => matches!(to_reason, None | Some(Duplicate)),
            Some(Duplicate) => matches!(to_reason, None | Some(NotPlanned)),
            _ => false,
        },
        (Open, Open) => false,
    }
}
