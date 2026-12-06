//! Notification threads: one entry per user and thread, its state, and the
//! list/summary model behind the REST API.
//!
//! Sources:
//! - `packages/notifications/app/models/newsies/notification_entry.rb`
//!   (`unread` enum 15-19, `insert` upsert 257-300, `mark_scope_as` 373-391,
//!   `mark_all` 347-363, `scope_from_options` 588-640, `participating` 143,
//!   `updated_before`/`updated_since` 171-179, ordering 412, `LIMIT_PER_USER` 45).
//! - `lib/newsies/managers/web.rb` (`all`, `mark_summary_read` 465,
//!   `mark_summary_archived` 482, `mark_all_notifications_as_read` 404).
//! - `lib/newsies.rb:35` (`NOTIFICATIONS_PER_PAGE = 50`).
//! - `app/api/notifications.rb` (filters `all`, `participating`, `since`,
//!   `before`; PATCH thread = read, DELETE thread = done).
//! - `app/api/serializer/notifications_dependency.rb:51-73` (summary JSON;
//!   blank reason serialized as "subscribed").

use crate::reason::Reason;
use crate::{RepoId, ThreadRef, UnixTime, UserId};

/// `notification_entries.unread`: `inbox_read` 0, `inbox_unread` 1, `archived` 2.
/// The API calls archived "done".
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EntryState {
    Read,
    Unread,
    Done,
}

impl EntryState {
    pub fn db_value(self) -> u8 {
        match self {
            EntryState::Read => 0,
            EntryState::Unread => 1,
            EntryState::Done => 2,
        }
    }

    pub fn from_db(v: u8) -> Option<Self> {
        match v {
            0 => Some(EntryState::Read),
            1 => Some(EntryState::Unread),
            2 => Some(EntryState::Done),
            _ => None,
        }
    }
}

/// Max entries per user (`LIMIT_PER_USER`), enforced asynchronously in legacy.
pub const LIMIT_PER_USER: usize = 5_000;
/// Default page size (`Newsies::NOTIFICATIONS_PER_PAGE`).
pub const PER_PAGE: usize = 50;

/// Id of a notification summary (one per thread; the API's thread id).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SummaryId(pub u64);

/// One row of `notification_entries`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotificationEntry {
    pub user: UserId,
    pub summary: SummaryId,
    pub thread: ThreadRef,
    pub owner: Option<UserId>,
    pub author: Option<UserId>,
    pub reason: Option<Reason>,
    pub state: EntryState,
    pub updated_at: UnixTime,
    pub last_read_at: Option<UnixTime>,
}

/// One delivery to one user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Delivery {
    pub user: UserId,
    pub summary: SummaryId,
    pub thread: ThreadRef,
    pub owner: Option<UserId>,
    pub author: Option<UserId>,
    pub reason: Option<Reason>,
    /// When the triggering event happened (`event_time`, defaults to now).
    pub event_time: UnixTime,
}

/// `NotificationEntry.insert` upsert (notification_entry.rb:257-300):
/// a new row is unread. On conflict the reason is always replaced, and the
/// row becomes unread with `updated_at = now` only if it is older than the
/// event (`updated_at < event_time`); a late, stale delivery keeps the state.
/// Note that legacy compares against `event_time` but writes `now`.
pub fn apply_delivery(existing: Option<NotificationEntry>, d: &Delivery, now: UnixTime) -> NotificationEntry {
    match existing {
        None => NotificationEntry {
            user: d.user,
            summary: d.summary,
            thread: d.thread.clone(),
            owner: d.owner,
            author: d.author,
            reason: d.reason,
            state: EntryState::Unread,
            updated_at: now,
            last_read_at: None,
        },
        Some(mut e) => {
            e.reason = d.reason;
            if e.updated_at < d.event_time {
                e.state = EntryState::Unread;
                e.updated_at = now;
            }
            e
        }
    }
}

/// `mark_scope_as` operations. Read sets `last_read_at`; unread and done do not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Read,
    Unread,
    Done,
}

pub fn apply_mark(e: &mut NotificationEntry, op: Mark, at: UnixTime) {
    match op {
        Mark::Read => {
            e.state = EntryState::Read;
            e.last_read_at = Some(at);
        }
        Mark::Unread => e.state = EntryState::Unread,
        Mark::Done => e.state = EntryState::Done,
    }
}

/// `NotificationEntry.mark_all` (347-363): unread entries strictly updated
/// before `before` (optionally in one repository) become read with
/// `last_read_at = now`. Returns how many changed.
pub fn mark_all_read(entries: &mut [NotificationEntry], user: UserId, before: UnixTime, repo: Option<RepoId>, now: UnixTime) -> usize {
    let mut n = 0;
    for e in entries.iter_mut() {
        if e.user == user
            && e.state == EntryState::Unread
            && e.updated_at < before
            && repo.is_none_or(|r| e.thread.repo == r)
        {
            apply_mark(e, Mark::Read, now);
            n += 1;
        }
    }
    n
}

/// List filter (`Newsies::Web::FilterOptions`, the subset the REST API uses).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListFilter {
    /// `!all`: only unread entries. With `all`, read and done entries are listed too.
    pub unread_only: bool,
    /// Reason in `PARTICIPATING_REASONS`.
    pub participating: bool,
    /// `updated_at > since`.
    pub since: Option<UnixTime>,
    /// `updated_at < before`.
    pub before: Option<UnixTime>,
    pub repo: Option<RepoId>,
    pub page: usize,
    pub per_page: usize,
}

impl Default for ListFilter {
    fn default() -> Self {
        ListFilter { unread_only: true, participating: false, since: None, before: None, repo: None, page: 1, per_page: PER_PAGE }
    }
}

impl ListFilter {
    pub fn matches(&self, e: &NotificationEntry) -> bool {
        (!self.unread_only || e.state == EntryState::Unread)
            && (!self.participating || e.reason.is_some_and(Reason::is_participating_entry))
            && self.since.is_none_or(|t| e.updated_at > t)
            && self.before.is_none_or(|t| e.updated_at < t)
            && self.repo.is_none_or(|r| e.thread.repo == r)
    }
}

/// `for_user_with_options`: filter, order by `updated_at` descending, page.
/// Ties keep the input order (storage order is unspecified in legacy).
pub fn list<'a>(entries: &'a [NotificationEntry], user: UserId, f: &ListFilter) -> Vec<&'a NotificationEntry> {
    let mut v: Vec<&NotificationEntry> = entries.iter().filter(|e| e.user == user && f.matches(e)).collect();
    v.sort_by_key(|e| std::cmp::Reverse(e.updated_at));
    let page = f.page.max(1);
    v.into_iter().skip((page - 1) * f.per_page).take(f.per_page).collect()
}

/// Subject of a summary, as the caller's issue/PR lookup provides it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Subject {
    pub title: String,
    /// "Issue", "PullRequest", "Release", ...
    pub kind: String,
    pub url: Option<String>,
    pub latest_comment_url: Option<String>,
}

/// The API's thread representation (`rollup_summary_hash`), without URLs and
/// the repository body, which the API layer adds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThreadSummary {
    pub id: SummaryId,
    pub unread: bool,
    /// Blank reasons are reported as "subscribed".
    pub reason: &'static str,
    pub updated_at: UnixTime,
    pub last_read_at: Option<UnixTime>,
    pub subject: Subject,
    pub repo: RepoId,
}

pub fn summarize(e: &NotificationEntry, subject: Subject) -> ThreadSummary {
    ThreadSummary {
        id: e.summary,
        unread: e.state == EntryState::Unread,
        reason: e.reason.map(Reason::as_str).unwrap_or("subscribed"),
        updated_at: e.updated_at,
        last_read_at: e.last_read_at,
        subject,
        repo: e.thread.repo,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ThreadType;

    fn repo(n: u64) -> RepoId {
        RepoId::new(n).unwrap()
    }

    fn delivery(user: u64, reason: Reason, at: i64) -> Delivery {
        Delivery {
            user: UserId(user),
            summary: SummaryId(1),
            thread: ThreadRef { repo: repo(1), thread_type: ThreadType::Issue, id: 3 },
            owner: None,
            author: None,
            reason: Some(reason),
            event_time: UnixTime(at),
        }
    }

    #[test]
    fn delivery_upsert_and_stale_events() {
        let e = apply_delivery(None, &delivery(1, Reason::Comment, 10), UnixTime(10));
        assert_eq!(e.state, EntryState::Unread);
        let mut e = e;
        apply_mark(&mut e, Mark::Read, UnixTime(20));
        assert_eq!(e.last_read_at, Some(UnixTime(20)));
        // stale event: reason replaced, state kept
        let e = apply_delivery(Some(e), &delivery(1, Reason::Mention, 5), UnixTime(30));
        assert_eq!((e.state, e.reason, e.updated_at), (EntryState::Read, Some(Reason::Mention), UnixTime(10)));
        let e = apply_delivery(Some(e), &delivery(1, Reason::Author, 25), UnixTime(31));
        assert_eq!((e.state, e.updated_at), (EntryState::Unread, UnixTime(31)));
        assert_eq!(e.last_read_at, Some(UnixTime(20)));
    }

    #[test]
    fn filters_and_mark_all() {
        let mut es = vec![
            apply_delivery(None, &delivery(1, Reason::Subscribed, 0), UnixTime(10)),
            apply_delivery(None, &delivery(1, Reason::Mention, 0), UnixTime(20)),
            apply_delivery(None, &delivery(1, Reason::Comment, 0), UnixTime(30)),
        ];
        es[1].summary = SummaryId(2);
        es[2].summary = SummaryId(3);
        apply_mark(&mut es[2], Mark::Done, UnixTime(31));
        let ids = |v: Vec<&NotificationEntry>| v.iter().map(|e| e.summary.0).collect::<Vec<_>>();
        assert_eq!(ids(list(&es, UserId(1), &ListFilter::default())), vec![2, 1]);
        let all = ListFilter { unread_only: false, ..Default::default() };
        assert_eq!(ids(list(&es, UserId(1), &all)), vec![3, 2, 1]);
        let part = ListFilter { participating: true, ..Default::default() };
        assert_eq!(ids(list(&es, UserId(1), &part)), vec![2]);
        let since = ListFilter { since: Some(UnixTime(10)), ..Default::default() };
        assert_eq!(ids(list(&es, UserId(1), &since)), vec![2]);
        let paged = ListFilter { unread_only: false, per_page: 2, page: 2, ..Default::default() };
        assert_eq!(ids(list(&es, UserId(1), &paged)), vec![1]);
        assert_eq!(mark_all_read(&mut es, UserId(1), UnixTime(20), None, UnixTime(40)), 1);
        assert_eq!(es[0].state, EntryState::Read);
        assert_eq!(es[1].state, EntryState::Unread);
    }

    #[test]
    fn summary_blank_reason() {
        let mut e = apply_delivery(None, &delivery(1, Reason::Mention, 0), UnixTime(1));
        e.reason = None;
        let s = summarize(&e, Subject { title: "t".into(), kind: "Issue".into(), url: None, latest_comment_url: None });
        assert_eq!(s.reason, "subscribed");
        assert!(s.unread);
        assert_eq!(EntryState::from_db(2), Some(EntryState::Done));
    }
}
