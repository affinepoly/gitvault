//! Legacy enum values, discriminators and key formats, each with its
//! definition (paths relative to `/work/decoded`), plus the pure row -> model
//! decoders. Unknown values are storage errors, never guesses.

use std::collections::BTreeSet;

use gitvault_core::StorageError;
use gitvault_notify::delivery::{ActionsChannels, Channels, DeliverySettings};
use gitvault_notify::reason::Reason;
use gitvault_notify::subscription::{RepositorySubscription, ThreadEvent, ThreadSubscription};
use gitvault_notify::thread::{EntryState, NotificationEntry, SummaryId};
use gitvault_notify::{RepoId, ThreadRef, ThreadType, UnixTime, UserId};

use crate::notify::bad_data;

/// `list_type` for repositories: `Newsies::List#type` is the Ruby class name,
/// and every newsies table defaults to it (`DEFAULT 'Repository'`,
/// db/mysql2-structure.sql:77,91,112; db/notifications-entries-structure.sql:6).
/// Other list types (Team, ...) are not read by this adapter.
pub const LIST_TYPE_REPOSITORY: &str = "Repository";

/// `notification_subscription_events.subscription_type`: the polymorphic
/// `belongs_to :subscription` (packages/notifications/app/models/newsies/subscription_event.rb:9)
/// owned through `has_many :subscription_events, as: :subscription` on
/// `Newsies::ThreadSubscription` (packages/notifications/app/models/newsies/thread_subscription.rb:17),
/// so Rails stores that class name.
pub const SUBSCRIPTION_TYPE_THREAD: &str = "Newsies::ThreadSubscription";

/// `Newsies::Object::KEY_SEPARATOR` (lib/newsies/object.rb:26).
pub const KEY_SEPARATOR: char = ';';

/// `enum :unread, { inbox_read: 0, inbox_unread: 1, archived: 2 }`
/// (packages/notifications/app/models/newsies/notification_entry.rb:14-18).
pub mod unread {
    pub const INBOX_READ: i16 = 0;
    pub const INBOX_UNREAD: i16 = 1;
    pub const ARCHIVED: i16 = 2;
}

pub fn entry_state(v: Option<i16>) -> Result<EntryState, StorageError> {
    match v {
        Some(unread::INBOX_READ) => Ok(EntryState::Read),
        Some(unread::INBOX_UNREAD) => Ok(EntryState::Unread),
        Some(unread::ARCHIVED) => Ok(EntryState::Done),
        Some(other) => Err(bad_data(format!("notification_entries.unread: unknown value {other}"))),
        None => Err(bad_data("notification_entries.unread: NULL")),
    }
}

pub fn entry_state_value(s: EntryState) -> i16 {
    match s {
        EntryState::Read => unread::INBOX_READ,
        EntryState::Unread => unread::INBOX_UNREAD,
        EntryState::Done => unread::ARCHIVED,
    }
}

/// `notification_thread_subscriptions.thread_key` is `Newsies::Object#key`,
/// `"<type>;<id>"` (lib/newsies/object.rb:121-123, written by
/// thread_subscription.rb:230 `thread_key: newsies_thread.key`). The list id is
/// a separate column. Note this differs from `notification_entries.thread_key`.
pub fn subscription_thread_key(t: &ThreadRef) -> String {
    format!("{}{KEY_SEPARATOR}{}", t.thread_type.as_str(), t.id)
}

/// `notification_entries.thread_key` is `Newsies::Thread#list_id_key`,
/// `"<list_id>;<type>;<id>"` (lib/newsies/objects/thread.rb:116-119,
/// notification_entry.rb:134 and `to_thread_key` :680). Same as `ThreadRef::key`.
pub fn entry_thread_key(t: &ThreadRef) -> String {
    t.key()
}

fn repo_id(list_id: u64, col: &str) -> Result<RepoId, StorageError> {
    RepoId::new(list_id).ok_or_else(|| bad_data(format!("{col}: list_id 0")))
}

fn parse_type_and_id(s: &str, col: &str) -> Result<(ThreadType, u64), StorageError> {
    let (ty, id) = s.split_once(KEY_SEPARATOR).ok_or_else(|| bad_data(format!("{col}: malformed thread_key {s:?}")))?;
    let id = id.parse::<u64>().map_err(|_| bad_data(format!("{col}: non-numeric thread id in {s:?}")))?;
    if ty.is_empty() {
        return Err(bad_data(format!("{col}: empty thread type in {s:?}")));
    }
    Ok((ThreadType::parse(ty), id))
}

/// Decodes a subscription `thread_key` with its `list_id`.
pub fn parse_subscription_thread(list_id: u64, key: &str) -> Result<ThreadRef, StorageError> {
    let col = "notification_thread_subscriptions.thread_key";
    let (thread_type, id) = parse_type_and_id(key, col)?;
    Ok(ThreadRef { repo: repo_id(list_id, col)?, thread_type, id })
}

/// Decodes an entry `thread_key`; its list-id prefix must agree with `list_id`.
pub fn parse_entry_thread(list_id: u64, key: &str) -> Result<ThreadRef, StorageError> {
    let col = "notification_entries.thread_key";
    let (prefix, rest) = key.split_once(KEY_SEPARATOR).ok_or_else(|| bad_data(format!("{col}: malformed {key:?}")))?;
    if prefix.parse::<u64>().ok() != Some(list_id) {
        return Err(bad_data(format!("{col}: prefix of {key:?} does not match list_id {list_id}")));
    }
    let (thread_type, id) = parse_type_and_id(rest, col)?;
    Ok(ThreadRef { repo: repo_id(list_id, col)?, thread_type, id })
}

/// `notification_entries.reason`. NULL and blank are "no reason" (serialized
/// as "subscribed", app/api/serializer/notifications_dependency.rb:51-73).
/// Any other value must be a stored reason (`Reason::parse`,
/// app/platform/enums/notification_reason.rb).
pub fn entry_reason(v: Option<&str>) -> Result<Option<Reason>, StorageError> {
    match v {
        None | Some("") => Ok(None),
        Some(s) => Reason::parse(s)
            .map(Some)
            .ok_or_else(|| bad_data(format!("notification_entries.reason: unknown value {s:?}"))),
    }
}

/// `notification_subscription_events.event_name`: the
/// `SUPPORTED_THREAD_SUBSCRIPTION_EVENTS` (app/controllers/notifications_controller.rb:146-158).
pub fn thread_event(s: &str) -> Result<ThreadEvent, StorageError> {
    ThreadEvent::parse(s).ok_or_else(|| bad_data(format!("notification_subscription_events.event_name: unknown value {s:?}")))
}

pub fn thread_event_name(e: ThreadEvent) -> &'static str {
    match e {
        ThreadEvent::Closed => "closed",
        ThreadEvent::Reopened => "reopened",
        ThreadEvent::Merged => "merged",
    }
}

/// Seconds since the epoch -> `UnixTime`. Datetimes are read with
/// `TIMESTAMPDIFF(SECOND, '1970-01-01 00:00:00', col)`, so they are
/// independent of the session time zone; legacy writes UTC
/// (`utc_datetime_columns`, `to_formatted_s(:db_utc)`).
pub fn time(v: Option<i64>, col: &str) -> Result<UnixTime, StorageError> {
    v.map(UnixTime).ok_or_else(|| bad_data(format!("{col}: NULL")))
}

/// One `notification_thread_subscriptions` row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThreadSubscriptionRow {
    pub id: i64,
    pub user_id: u64,
    pub list_id: u64,
    pub thread_key: String,
    pub reason: Option<String>,
    pub ignored: bool,
    pub created_at: Option<i64>,
}

/// Row + its subscription events -> model. `created_at` is nullable in the
/// dump; legacy always writes it (thread_subscription.rb:232), so NULL is
/// bad data.
pub fn thread_subscription(row: ThreadSubscriptionRow, events: &[String]) -> Result<ThreadSubscription, StorageError> {
    let events = events.iter().map(|e| thread_event(e)).collect::<Result<BTreeSet<_>, _>>()?;
    Ok(ThreadSubscription {
        user: UserId(row.user_id),
        thread: parse_subscription_thread(row.list_id, &row.thread_key)?,
        reason: row.reason,
        ignored: row.ignored,
        events,
        created_at: time(row.created_at, "notification_thread_subscriptions.created_at")?,
    })
}

/// `notification_subscriptions` row (`ignored`, `created_at`) and the
/// `notification_thread_type_subscriptions` rows (`thread_type`, `created_at`)
/// of one user and repository -> `RepositorySubscription`
/// (`ListSubscription.status` + `ThreadTypeSubscription.subscribed_thread_types`,
/// lib/newsies/service.rb:285-287; struct at
/// packages/notifications/app/models/notifications/subscriptions.rb:21-26).
pub fn repository_subscription(
    list: Option<(bool, Option<i64>)>,
    thread_types: &[(String, Option<i64>)],
) -> Result<RepositorySubscription, StorageError> {
    let mut out = RepositorySubscription::default();
    if let Some((ignored, created_at)) = list {
        out.muted = ignored;
        out.subscribed = !ignored;
        out.created_at = created_at.map(UnixTime);
    }
    for (t, created_at) in thread_types {
        if t.is_empty() {
            return Err(bad_data("notification_thread_type_subscriptions.thread_type: empty"));
        }
        out.thread_types.insert(ThreadType::parse(t));
        if out.created_at.is_none() {
            out.created_at = Some(time(*created_at, "notification_thread_type_subscriptions.created_at")?);
        }
    }
    Ok(out)
}

/// What `put_repository_subscription` writes. Mirrors the service calls:
/// `subscribe_to_list` (upsert `ignored = 0`, drop thread types,
/// lib/newsies/service.rb:227-239), `ignore_list` (upsert `ignored = 1`,
/// drop thread types, :496-509), `subscribe_to_thread_types` (delete the list
/// row, replace thread types, :249-263), and unwatch (delete both).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RepoWrite {
    List { ignored: bool },
    ThreadTypes(Vec<String>),
    Unwatch,
}

pub fn repo_write(sub: &RepositorySubscription) -> RepoWrite {
    if sub.muted {
        RepoWrite::List { ignored: true }
    } else if sub.subscribed {
        RepoWrite::List { ignored: false }
    } else if !sub.thread_types.is_empty() {
        RepoWrite::ThreadTypes(sub.thread_types.iter().map(|t| t.as_str().to_owned()).collect())
    } else {
        RepoWrite::Unwatch
    }
}

/// One `notification_entries` row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EntryRow {
    pub user_id: u64,
    pub summary_id: u64,
    pub list_id: u64,
    pub thread_key: String,
    pub unread: Option<i16>,
    pub reason: Option<String>,
    pub updated_at: Option<i64>,
    pub last_read_at: Option<i64>,
    pub owner_id: Option<u64>,
    pub author_id: Option<u64>,
}

/// `updated_at` is nullable in the dump but always written by
/// `NotificationEntry.insert` (notification_entry.rb:257-300).
pub fn entry(row: EntryRow) -> Result<NotificationEntry, StorageError> {
    Ok(NotificationEntry {
        user: UserId(row.user_id),
        summary: SummaryId(row.summary_id),
        thread: parse_entry_thread(row.list_id, &row.thread_key)?,
        owner: row.owner_id.map(UserId),
        author: row.author_id.map(UserId),
        reason: entry_reason(row.reason.as_deref())?,
        state: entry_state(row.unread)?,
        updated_at: time(row.updated_at, "notification_entries.updated_at")?,
        last_read_at: row.last_read_at.map(UnixTime),
    })
}

/// The `notification_user_settings` columns `SettingsSerializer.load_from_record`
/// reads (lib/newsies/settings_serializer.rb:62-83). `raw_data` only carries
/// per-org email routing (`load_emails`), which `DeliverySettings` does not model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SettingsRow {
    pub notify_own_via_email: bool,
    pub participating_web: bool,
    pub participating_email: bool,
    pub subscribed_web: bool,
    pub subscribed_email: bool,
    pub notify_comment_email: bool,
    pub notify_pull_request_review_email: bool,
    pub notify_pull_request_push_email: bool,
    pub vulnerability_web: bool,
    pub vulnerability_email: bool,
    pub continuous_integration_email: bool,
    pub continuous_integration_web: bool,
    pub continuous_integration_failures_only: bool,
}

/// Row -> settings. `participating_*` is the participant group and
/// `subscribed_*` the watcher group (`load_subscribed_and_participating_settings`,
/// settings_serializer.rb:120-128). A missing row is the caller's default.
pub fn settings(r: SettingsRow) -> DeliverySettings {
    DeliverySettings {
        watcher: Some(Channels { email: r.subscribed_email, web: r.subscribed_web }),
        participant: Some(Channels { email: r.participating_email, web: r.participating_web }),
        vulnerability: Some(Channels { email: r.vulnerability_email, web: r.vulnerability_web }),
        actions: Some(ActionsChannels {
            email: r.continuous_integration_email,
            web: r.continuous_integration_web,
            failures: r.continuous_integration_failures_only,
        }),
        issue_comment_email: r.notify_comment_email,
        pull_request_review_email: r.notify_pull_request_review_email,
        pull_request_push_email: r.notify_pull_request_push_email,
        own_email: r.notify_own_via_email,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo(n: u64) -> RepoId {
        RepoId::new(n).unwrap()
    }

    #[test]
    fn unread_round_trip_and_unknowns() {
        for s in [EntryState::Read, EntryState::Unread, EntryState::Done] {
            assert_eq!(entry_state(Some(entry_state_value(s))).unwrap(), s);
        }
        assert_eq!(entry_state_value(EntryState::Done), 2);
        assert!(matches!(entry_state(Some(3)), Err(StorageError::Other(_))));
        assert!(entry_state(None).is_err());
    }

    #[test]
    fn thread_keys() {
        let t = ThreadRef { repo: repo(42), thread_type: ThreadType::Issue, id: 7 };
        assert_eq!(subscription_thread_key(&t), "Issue;7");
        assert_eq!(entry_thread_key(&t), "42;Issue;7");
        assert_eq!(parse_subscription_thread(42, "Issue;7").unwrap(), t);
        assert_eq!(parse_entry_thread(42, "42;Issue;7").unwrap(), t);
        let other = parse_subscription_thread(1, "RepositoryVulnerabilityAlert;3").unwrap();
        assert_eq!(other.thread_type, ThreadType::Other("RepositoryVulnerabilityAlert".into()));
        assert!(parse_entry_thread(41, "42;Issue;7").is_err());
        assert!(parse_subscription_thread(42, "Issue").is_err());
        assert!(parse_subscription_thread(42, "Issue;x").is_err());
        assert!(parse_subscription_thread(0, "Issue;1").is_err());
        assert!(parse_subscription_thread(1, ";1").is_err());
    }

    #[test]
    fn reasons_and_events() {
        assert_eq!(entry_reason(None).unwrap(), None);
        assert_eq!(entry_reason(Some("")).unwrap(), None);
        assert_eq!(entry_reason(Some("team_mention")).unwrap(), Some(Reason::TeamMention));
        assert!(entry_reason(Some("list")).is_err());
        for e in [ThreadEvent::Closed, ThreadEvent::Reopened, ThreadEvent::Merged] {
            assert_eq!(thread_event(thread_event_name(e)).unwrap(), e);
        }
        assert!(thread_event("labeled").is_err());
    }

    #[test]
    fn thread_subscription_row() {
        let row = ThreadSubscriptionRow {
            id: 9,
            user_id: 5,
            list_id: 42,
            thread_key: "PullRequest;3".into(),
            reason: Some("thread".into()),
            ignored: false,
            created_at: Some(100),
        };
        let s = thread_subscription(row.clone(), &["merged".into(), "closed".into()]).unwrap();
        assert_eq!(s.user, UserId(5));
        assert_eq!(s.thread.thread_type, ThreadType::PullRequest);
        assert_eq!(s.reason.as_deref(), Some("thread"));
        assert_eq!(s.events, [ThreadEvent::Closed, ThreadEvent::Merged].into_iter().collect());
        assert_eq!(s.created_at, UnixTime(100));
        assert!(thread_subscription(ThreadSubscriptionRow { created_at: None, ..row.clone() }, &[]).is_err());
        assert!(thread_subscription(row, &["nope".into()]).is_err());
    }

    #[test]
    fn repository_subscription_rows() {
        assert_eq!(repository_subscription(None, &[]).unwrap(), RepositorySubscription::default());
        let w = repository_subscription(Some((false, Some(5))), &[]).unwrap();
        assert!(w.subscribed && !w.muted && w.created_at == Some(UnixTime(5)));
        let m = repository_subscription(Some((true, None)), &[]).unwrap();
        assert!(m.muted && !m.subscribed);
        let c = repository_subscription(None, &[("Release".into(), Some(7)), ("Issue".into(), Some(8))]).unwrap();
        assert_eq!(c.thread_types, [ThreadType::Release, ThreadType::Issue].into_iter().collect());
        assert_eq!(c.created_at, Some(UnixTime(7)));
        assert!(repository_subscription(None, &[("Issue".into(), None)]).is_err());
        assert!(repository_subscription(None, &[("".into(), Some(1))]).is_err());
    }

    #[test]
    fn repo_writes_follow_service_calls() {
        let mut s = RepositorySubscription { muted: true, subscribed: true, ..Default::default() };
        assert_eq!(repo_write(&s), RepoWrite::List { ignored: true });
        s.muted = false;
        assert_eq!(repo_write(&s), RepoWrite::List { ignored: false });
        s.subscribed = false;
        assert_eq!(repo_write(&s), RepoWrite::Unwatch);
        s.thread_types.insert(ThreadType::Release);
        assert_eq!(repo_write(&s), RepoWrite::ThreadTypes(vec!["Release".into()]));
    }

    #[test]
    fn entry_row() {
        let row = EntryRow {
            user_id: 1,
            summary_id: 2,
            list_id: 42,
            thread_key: "42;Issue;7".into(),
            unread: Some(1),
            reason: Some("mention".into()),
            updated_at: Some(10),
            last_read_at: None,
            owner_id: Some(3),
            author_id: None,
        };
        let e = entry(row.clone()).unwrap();
        assert_eq!(e.state, EntryState::Unread);
        assert_eq!(e.reason, Some(Reason::Mention));
        assert_eq!(e.owner, Some(UserId(3)));
        assert_eq!(e.summary, SummaryId(2));
        assert!(entry(EntryRow { unread: Some(9), ..row.clone() }).is_err());
        assert!(entry(EntryRow { updated_at: None, ..row }).is_err());
    }

    #[test]
    fn settings_row_column_defaults() {
        // The column defaults of the dump (db/mysql2-structure.sql:120-138).
        let r = SettingsRow {
            notify_own_via_email: false,
            participating_web: false,
            participating_email: true,
            subscribed_web: false,
            subscribed_email: true,
            notify_comment_email: true,
            notify_pull_request_review_email: true,
            notify_pull_request_push_email: true,
            vulnerability_web: false,
            vulnerability_email: false,
            continuous_integration_email: true,
            continuous_integration_web: false,
            continuous_integration_failures_only: true,
        };
        let s = settings(r);
        assert_eq!(s.participant, Some(Channels { email: true, web: false }));
        assert_eq!(s.watcher, Some(Channels { email: true, web: false }));
        assert_eq!(s.vulnerability, Some(Channels { email: false, web: false }));
        assert_eq!(s.actions, Some(ActionsChannels { email: true, web: false, failures: true }));
        assert!(!s.own_email && s.issue_comment_email);
        let s = settings(SettingsRow { subscribed_web: true, participating_email: false, ..r });
        assert_eq!(s.watcher, Some(Channels { email: true, web: true }));
        assert_eq!(s.participant, Some(Channels { email: false, web: false }));
    }
}
