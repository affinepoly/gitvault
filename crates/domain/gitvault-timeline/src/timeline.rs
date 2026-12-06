//! Timeline assembly: placeholders, filtering, sorting and pagination.
//!
//! Legacy: packages/pull_requests/app/models/timeline/{placeholder,
//! base_timeline, issue_timeline}.rb, the placeholder loaders in
//! app/platform/loaders/timeline/placeholders/{issue_comment,issue_event}.rb
//! and packages/issues/app/public/issues/timeline/timeline_page.rb.
//!
//! A timeline is built from light placeholders (id, kind, timestamp), sorted,
//! filtered and sliced; the caller loads the full rows for the page only.

use std::cmp::Ordering;
use std::collections::HashSet;

use crate::comment::IssueComment;
use crate::cursor::{self, CursorKey};
use crate::error::TimelineError;
use crate::event::{EventType, IssueEvent};
use crate::ids::{CommentId, CrossReferenceId, IssueEventId, RepoId, Timestamp, UserId};

/// What a placeholder stands for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ItemKind {
    /// placeholder.rb:114-125, priority 0.
    Comment,
    /// placeholder.rb:127-147, priority 1.
    Event { event: EventType, commit_oid: Option<String> },
    /// placeholder.rb:150-163, priority 2.
    CrossReference,
}

impl ItemKind {
    /// `sort_priority`: the tie-breaker after the timestamp.
    pub fn priority(&self) -> i64 {
        match self {
            ItemKind::Comment => 0,
            ItemKind::Event { .. } => 1,
            ItemKind::CrossReference => 2,
        }
    }

    /// The GraphQL type name of the item (placeholder.rb:117, :145, :155).
    pub fn type_name(&self) -> String {
        match self {
            ItemKind::Comment => "IssueComment".to_owned(),
            ItemKind::Event { event, .. } => event.platform_type_name(),
            ItemKind::CrossReference => "CrossReferencedEvent".to_owned(),
        }
    }
}

/// A timeline placeholder (`Timeline::Placeholder::Base`, placeholder.rb:16).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placeholder {
    /// Database id of the comment / event / cross reference.
    pub id: u64,
    pub kind: ItemKind,
    /// `sort_datetimes.first`: always the row's `created_at` for issues.
    pub at: Timestamp,
}

/// The item a placeholder names, typed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ItemRef {
    Comment(CommentId),
    Event(IssueEventId),
    CrossReference(CrossReferenceId),
}

impl Placeholder {
    pub fn comment(id: CommentId, at: Timestamp) -> Self {
        Self { id: id.0, kind: ItemKind::Comment, at }
    }

    pub fn event(e: &IssueEvent) -> Self {
        Self { id: e.id.0, kind: ItemKind::Event { event: e.event, commit_oid: e.commit_id.clone() }, at: e.created_at }
    }

    pub fn cross_reference(id: CrossReferenceId, at: Timestamp) -> Self {
        Self { id: id.0, kind: ItemKind::CrossReference, at }
    }

    pub fn item(&self) -> ItemRef {
        match self.kind {
            ItemKind::Comment => ItemRef::Comment(CommentId(self.id)),
            ItemKind::Event { .. } => ItemRef::Event(IssueEventId(self.id)),
            ItemKind::CrossReference => ItemRef::CrossReference(CrossReferenceId(self.id)),
        }
    }

    /// `sort_key` = `[sort_datetimes, sort_priority, id]` (placeholder.rb:73-79),
    /// full timestamp precision, integer id.
    pub fn sort_cmp(&self, other: &Self) -> Ordering {
        (self.at, self.kind.priority(), self.id).cmp(&(other.at, other.kind.priority(), other.id))
    }

    /// `cursor_key` = `[ms, priority, id.to_s]` (placeholder.rb:87-93).
    pub fn cursor_key(&self) -> CursorKey {
        CursorKey { millis: self.at.millis(), priority: self.kind.priority(), id: self.id.to_string() }
    }

    pub fn cursor(&self) -> String {
        cursor::encode(&self.cursor_key())
    }
}

/// Feature flags that change which event types an issue timeline loads
/// (issue_timeline.rb:236-256). All default off, as in legacy.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TimelineFlags {
    pub archive_pull_request: bool,
    pub pull_request_stacks_timeline_events: bool,
    pub issues_relates_to_timeline_events: bool,
}

/// Viewer-dependent facts the placeholder loaders consult. The caller
/// resolves them with batch loaders; this module only applies them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Visibility {
    /// `UserSpammyCheck` true for these actors/authors (relative to the viewer).
    pub spammy_users: HashSet<UserId>,
    /// Users the viewer has blocked (`UserBlockedCheck(viewer, actor)`).
    pub blocked_by_viewer: HashSet<UserId>,
    /// Users the issue's repository owner has blocked.
    pub blocked_by_owner: HashSet<UserId>,
    /// Comments `filter_spam_for(viewer)` drops beyond spammy authors.
    pub hidden_comments: HashSet<CommentId>,
    /// Events whose type-specific check failed for the viewer: project
    /// (classic/v2), cross-issue subject, `user_blocked`, issue type/field and
    /// comment-pin checks (issue_event.rb loader, `async_event_visible?`).
    pub hidden_events: HashSet<IssueEventId>,
    /// Repositories whose contents the viewer can read (or that are unlocked).
    /// A `referenced` event from another repository is shown only if its
    /// commit repository is here (loader `async_event_visible?`, "referenced").
    pub readable_commit_repos: HashSet<RepoId>,
}

/// Options for building the placeholder list (`filter_options`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TimelineQuery {
    /// Requested GraphQL item type names (`item_types`); `None` = all.
    pub item_types: Option<Vec<String>>,
    /// `exclude_item_types` (base_timeline.rb:117-120).
    pub exclude_item_types: Vec<String>,
    /// `visible_events_only`: drop `INVISIBLE_EVENTS`.
    pub visible_events_only: bool,
    /// `exclude_event_types` (event column names).
    pub exclude_event_types: Vec<EventType>,
    /// `since`: keep items created strictly after (base_timeline.rb:38-47).
    pub since: Option<Timestamp>,
    pub flags: TimelineFlags,
}

impl TimelineQuery {
    fn wants(&self, type_name: &str) -> bool {
        let requested = self.item_types.as_ref().is_none_or(|t| t.iter().any(|n| n == type_name));
        requested && !self.exclude_item_types.iter().any(|n| n == type_name)
    }

    /// Event types removed from issue timelines regardless of request
    /// (issue_timeline.rb:240-252).
    fn event_type_allowed(&self, ty: EventType) -> bool {
        if ty.is_project_classic() {
            return false;
        }
        if !self.flags.archive_pull_request && matches!(ty, EventType::Archived | EventType::Unarchived) {
            return false;
        }
        if !self.flags.pull_request_stacks_timeline_events
            && matches!(ty, EventType::AddedToStack | EventType::RemovedFromStack)
        {
            return false;
        }
        if !self.flags.issues_relates_to_timeline_events && ty.is_relates_to() {
            return false;
        }
        if self.visible_events_only && ty.is_invisible() {
            return false;
        }
        !self.exclude_event_types.contains(&ty)
    }
}

/// Builds the sorted, filtered placeholder list for one issue
/// (`async_filtered_placeholders`, base_timeline.rb:38-47 over
/// issue_timeline.rb:212-229).
///
/// `cross_references` are already permission-checked by the caller (the
/// legacy cross-reference loader does that itself).
pub fn assemble(
    comments: &[IssueComment],
    events: &[IssueEvent],
    cross_references: &[(CrossReferenceId, Timestamp)],
    vis: &Visibility,
    q: &TimelineQuery,
) -> Timeline {
    let mut out = Vec::new();

    if q.wants("IssueComment") {
        // issue_comment.rb loader:29-44, filter_spam_for(viewer).
        for c in comments {
            if c.user_id.is_some_and(|u| vis.spammy_users.contains(&u)) || vis.hidden_comments.contains(&c.id) {
                continue;
            }
            out.push(Placeholder::comment(c.id, c.created_at));
        }
    }

    if q.wants("CrossReferencedEvent") {
        out.extend(cross_references.iter().map(|(id, at)| Placeholder::cross_reference(*id, *at)));
    }

    for e in events {
        if !q.event_type_allowed(e.event) || !q.wants(&e.event.platform_type_name()) {
            continue;
        }
        // issue_event.rb loader:87-107.
        if let Some(actor) = e.actor_id {
            if vis.spammy_users.contains(&actor) && !e.event.shown_for_spammy_actor() {
                continue;
            }
            if vis.blocked_by_viewer.contains(&actor) || vis.blocked_by_owner.contains(&actor) {
                continue;
            }
        }
        if vis.hidden_events.contains(&e.id) {
            continue;
        }
        if e.event == EventType::Referenced {
            if let Some(repo) = e.commit_repo_id {
                if !vis.readable_commit_repos.contains(&repo) {
                    continue;
                }
            }
        }
        out.push(Placeholder::event(e));
    }

    // base_timeline.rb:99: `sort_by(&:sort_key)`. Ruby's sort_by is not
    // stable, but keys are unique per (kind, id) so order is total.
    out.sort_by(Placeholder::sort_cmp);
    let total_count = out.len();
    if let Some(since) = q.since {
        out.retain(|p| p.at > since);
    }
    Timeline { placeholders: out, total_count }
}

/// An assembled timeline.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Timeline {
    /// Sorted and filtered (`async_filtered_placeholders`).
    pub placeholders: Vec<Placeholder>,
    /// `async_total_count` (base_timeline.rb:51-65) counts placeholders
    /// *before* the `since` filter, as legacy does.
    pub total_count: usize,
}

/// Page request (`Issues::Timeline::Timeline#get_page`, timeline.rb:43-48).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PageRequest {
    pub before: Option<String>,
    pub after: Option<String>,
    pub first: Option<usize>,
    pub last: Option<usize>,
    pub skip: Option<usize>,
    pub max_page_size: Option<usize>,
    /// Focus on one item (and `focus_neighbor_count` items either side).
    pub focus: Option<ItemRef>,
    /// The client is loading around a focus elsewhere: an unbounded page
    /// without cursors is returned empty (timeline_page.rb:179-181).
    pub has_focus: bool,
    pub focus_neighbor_count: usize,
}

/// A page of placeholders with Relay page info.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Page {
    pub items: Vec<Placeholder>,
    pub has_next_page: bool,
    pub has_previous_page: bool,
    pub start_cursor: Option<String>,
    pub end_cursor: Option<String>,
    /// See [`Timeline::total_count`].
    pub total_count: usize,
    /// Items between the cursors (`async_filtered_count`).
    pub filtered_count: usize,
    /// Only with focus: items before/after the page within the slice.
    pub before_focus_count: usize,
    pub after_focus_count: usize,
}

/// `TimelinePage` (timeline_page.rb) over the output of [`assemble`].
pub fn page(tl: &Timeline, req: &PageRequest) -> Result<Page, TimelineError> {
    let all = &tl.placeholders[..];
    let before = req.before.as_deref().map(cursor::decode).transpose()?;
    let after = req.after.as_deref().map(cursor::decode).transpose()?;

    // async_sliced_placeholders (:188-205).
    let sliced: Vec<&Placeholder> = all
        .iter()
        .filter(|p| before.as_ref().is_none_or(|b| p.cursor_key() < *b))
        .filter(|p| after.as_ref().is_none_or(|a| p.cursor_key() > *a))
        .collect();

    // async_paged_placeholders (:153-185).
    let paged: Vec<&Placeholder> = if let Some(focus) = req.focus {
        // Focus searches the whole filtered list, not the slice (:156).
        match all.iter().position(|p| p.item() == focus) {
            Some(i) => {
                let lo = i.saturating_sub(req.focus_neighbor_count);
                let hi = (i + req.focus_neighbor_count).min(all.len() - 1);
                all[lo..=hi].iter().collect()
            }
            None => Vec::new(),
        }
    } else {
        let mut v: Vec<&Placeholder> = sliced.clone();
        if let Some(s) = req.skip {
            v = v.into_iter().skip(s).collect();
        }
        if let Some(f) = req.first {
            v.truncate(f);
        }
        if let Some(l) = req.last {
            let n = v.len();
            v = v.split_off(n.saturating_sub(l));
        }
        if let Some(m) = req.max_page_size {
            if req.first.is_none() && req.last.is_none() {
                v.truncate(m);
            }
        }
        if req.has_focus && req.after.is_none() && req.before.is_none() {
            v.clear();
        }
        v
    };

    // async_has_next_page / async_has_previous_page (:95-119). Comparisons
    // of `paged.last != sliced.last` are by value, so two empties are equal.
    let has_next_page = match (req.first, req.focus) {
        (Some(f), None) => sliced.len() > req.skip.unwrap_or(0) + f,
        _ => paged.last() != sliced.last(),
    };
    let has_previous_page = match (req.last, req.focus) {
        (Some(l), None) => sliced.len() > l,
        _ => paged.first() != sliced.first(),
    };

    // before/after focus counts (:67-93).
    let (before_focus_count, after_focus_count) = if req.focus.is_some() {
        let b = paged.first().and_then(|f| sliced.iter().position(|p| p == f)).unwrap_or(0);
        let a = paged
            .last()
            .and_then(|l| sliced.iter().position(|p| p == l))
            .map(|i| sliced.len() - i - 1)
            .unwrap_or(0);
        (b, a)
    } else {
        (0, 0)
    };

    Ok(Page {
        start_cursor: paged.first().map(|p| p.cursor()),
        end_cursor: paged.last().map(|p| p.cursor()),
        items: paged.into_iter().cloned().collect(),
        has_next_page,
        has_previous_page,
        total_count: tl.total_count,
        filtered_count: sliced.len(),
        before_focus_count,
        after_focus_count,
    })
}

/// `async_count_between` (timeline.rb:24-33): items strictly between two cursors.
pub fn count_between(all: &[Placeholder], before: &str, after: &str) -> Result<usize, TimelineError> {
    let b = cursor::decode(before)?;
    let a = cursor::decode(after)?;
    Ok(all.iter().filter(|p| p.cursor_key() > b && p.cursor_key() < a).count())
}

/// `async_updated_at` (timeline.rb:36-40): the *last* item's timestamp
/// (legacy reads `last.sort_datetimes.first`), else the fallback.
pub fn updated_at(all: &[Placeholder], fallback: Timestamp) -> Timestamp {
    all.last().map(|p| p.at).unwrap_or(fallback)
}
