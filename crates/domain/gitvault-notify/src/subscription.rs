//! Thread subscriptions, repository watching and subscriber computation.
//!
//! Sources:
//! - `packages/notifications/app/models/newsies/thread_subscription.rb`
//!   (`subscribe` 200-235, `ignore` 374-404, `unsubscribe_thread` 361,
//!   `VALID_THREAD_TYPES` 22, `default_reason` "thread" 481).
//! - `lib/newsies/service.rb:152-177` (refuses to subscribe when the repo is
//!   muted; `force` from `forced_reason?`).
//! - `packages/notifications/app/models/notifications/subscriptions.rb`
//!   (`RepositorySubscription` 13-26, `subscribers` 605-660).
//! - `packages/notifications/app/models/thread_subscription_calculator.rb`
//!   (`status`, `form_action`).
//! - `app/controllers/notifications_controller.rb:146-158`
//!   (`SUPPORTED_THREAD_SUBSCRIPTION_EVENTS`, `SUPPORTED_SUBSCRIPTION_THREAD_TYPES`).

use std::collections::{BTreeMap, BTreeSet};

use crate::reason::Reason;
use crate::{ThreadRef, ThreadType, UnixTime, UserId};

/// Thread types a repository can be custom-watched for
/// (`SUPPORTED_SUBSCRIPTION_THREAD_TYPES`).
pub const SUPPORTED_SUBSCRIPTION_THREAD_TYPES: [ThreadType; 5] = [
    ThreadType::Discussion,
    ThreadType::Issue,
    ThreadType::PullRequest,
    ThreadType::Release,
    ThreadType::SecurityAlert,
];

/// Events a user can subscribe to on one thread ("custom" thread subscription).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ThreadEvent {
    Closed,
    Reopened,
    /// Only for pull requests (`valid_thread_subscription_events`).
    Merged,
}

impl ThreadEvent {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "closed" => Some(Self::Closed),
            "reopened" => Some(Self::Reopened),
            "merged" => Some(Self::Merged),
            _ => None,
        }
    }

    /// `valid_thread_subscription_events`: drops unknown events and `merged`
    /// on threads that are not pull requests.
    pub fn valid_for(events: &[&str], is_pull_request: bool) -> Vec<ThreadEvent> {
        events
            .iter()
            .filter_map(|e| Self::parse(e))
            .filter(|e| is_pull_request || *e != ThreadEvent::Merged)
            .collect()
    }
}

/// One row of `notification_thread_subscriptions`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThreadSubscription {
    pub user: UserId,
    pub thread: ThreadRef,
    /// `NULL` for ignore rows. Stored as the normalized string because legacy
    /// also stores reasons outside `Reason` (for example "thread").
    pub reason: Option<String>,
    pub ignored: bool,
    /// Event-only ("custom") subscription when non-empty.
    pub events: BTreeSet<ThreadEvent>,
    pub created_at: UnixTime,
}

impl ThreadSubscription {
    pub fn subscribed(&self) -> bool {
        !self.ignored && self.events.is_empty()
    }

    pub fn events_only(&self) -> bool {
        !self.ignored && !self.events.is_empty()
    }
}

/// Upsert semantics of `ThreadSubscription.subscribe` (thread_subscription.rb:200-235):
/// insert with `ignored = 0`; on conflict set `ignored = 0` and replace the
/// reason only when forced, otherwise keep the existing non-null reason
/// (`IFNULL(reason, VALUES(reason))`). Events, when given, replace the set.
pub fn apply_subscribe(
    existing: Option<ThreadSubscription>,
    user: UserId,
    thread: ThreadRef,
    reason: &str,
    force: bool,
    events: &[ThreadEvent],
    now: UnixTime,
) -> ThreadSubscription {
    match existing {
        None => ThreadSubscription {
            user,
            thread,
            reason: Some(reason.to_owned()),
            ignored: false,
            events: events.iter().copied().collect(),
            created_at: now,
        },
        Some(mut s) => {
            s.ignored = false;
            if force || s.reason.is_none() {
                s.reason = Some(reason.to_owned());
            }
            s.events = events.iter().copied().collect();
            s
        }
    }
}

/// `ThreadSubscribeOptions` resolution in `Service#subscribe_to_thread`
/// (service.rb:168-170): the reason is normalized and `force` is derived from
/// it unless the caller passed an explicit hash (`explicit_force`).
pub fn subscribe_options(reason: &str, explicit_force: Option<bool>) -> (String, bool) {
    match Reason::valid_reason_from(reason) {
        Some(r) => (r.as_str().to_owned(), explicit_force.unwrap_or(r.is_forced())),
        // forced_reason?(nil) is true: nil is not in LowPriority.
        None => (reason.to_owned(), explicit_force.unwrap_or(true)),
    }
}

/// `ThreadSubscription.ignore` (thread_subscription.rb:374-404): upsert with
/// `ignored = 1, reason = NULL`, and delete the subscription events.
pub fn apply_ignore(existing: Option<ThreadSubscription>, user: UserId, thread: ThreadRef, now: UnixTime) -> ThreadSubscription {
    let created_at = existing.as_ref().map(|s| s.created_at).unwrap_or(now);
    ThreadSubscription { user, thread, reason: None, ignored: true, events: BTreeSet::new(), created_at }
}

/// Repository watch level as the UI and API present it
/// (`RepositorySubscriptionType` plus "participating and @mentions", which is
/// the absence of any repository subscription).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WatchLevel {
    /// "Participating and @mentions": no list subscription.
    Participating,
    /// All activity (`subscribed = true`).
    Watching,
    /// Only the listed thread types (`thread_types` non-empty).
    Custom(BTreeSet<ThreadType>),
    /// Muted (`muted = true`).
    Ignoring,
}

/// `Notifications::Subscriptions::RepositorySubscription` (subscriptions.rb:21-26).
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct RepositorySubscription {
    pub subscribed: bool,
    pub muted: bool,
    pub thread_types: BTreeSet<ThreadType>,
    pub created_at: Option<UnixTime>,
}

impl RepositorySubscription {
    pub fn level(&self) -> WatchLevel {
        if self.muted {
            WatchLevel::Ignoring
        } else if self.subscribed {
            WatchLevel::Watching
        } else if !self.thread_types.is_empty() {
            WatchLevel::Custom(self.thread_types.clone())
        } else {
            WatchLevel::Participating
        }
    }

    /// Builds the stored state for a level. Custom types are filtered to
    /// `SUPPORTED_SUBSCRIPTION_THREAD_TYPES`, and an empty custom set is an
    /// unwatch (`subscribe_to_thread_types` with no types, subscriptions.rb:276).
    pub fn from_level(level: &WatchLevel, now: UnixTime) -> Self {
        match level {
            WatchLevel::Participating => Self::default(),
            WatchLevel::Watching => Self { subscribed: true, created_at: Some(now), ..Self::default() },
            WatchLevel::Ignoring => Self { muted: true, created_at: Some(now), ..Self::default() },
            WatchLevel::Custom(types) => {
                let thread_types: BTreeSet<ThreadType> = types
                    .iter()
                    .filter(|t| SUPPORTED_SUBSCRIPTION_THREAD_TYPES.contains(t))
                    .cloned()
                    .collect();
                let created_at = (!thread_types.is_empty()).then_some(now);
                Self { thread_types, created_at, ..Self::default() }
            }
        }
    }
}

/// `ThreadSubscriptionCalculator#status`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SubscriptionStatus {
    Unavailable,
    IgnoringList,
    SubscribedToThreadEvents,
    IgnoringThread,
    SubscribedToList,
    SubscribedToThreadType,
    SubscribedToThread,
    None,
}

/// Input to the status calculator. `None` means the lookup failed
/// (`:unavailable`); a missing thread row is `Some(None)`.
pub struct StatusInput<'a> {
    /// `None` when the thread's list is not a repository.
    pub repository: Option<Option<&'a RepositorySubscription>>,
    pub thread: Option<Option<&'a ThreadSubscription>>,
    /// Subscription type of the thread: "PullRequest" for a PR's issue.
    pub subscription_type: &'a ThreadType,
}

/// `ThreadSubscriptionCalculator#status` (thread_subscription_calculator.rb:28-63).
pub fn subscription_status(input: &StatusInput<'_>) -> SubscriptionStatus {
    use SubscriptionStatus as S;
    let thread_status = |t: Option<&ThreadSubscription>| -> Option<S> {
        match t {
            Some(t) if t.events_only() => Some(S::SubscribedToThreadEvents),
            Some(t) if t.ignored => Some(S::IgnoringThread),
            _ => None,
        }
    };
    match input.repository {
        Some(repo) => {
            let Some(repo) = repo else { return S::Unavailable };
            if repo.muted {
                return S::IgnoringList;
            }
            let Some(thread) = input.thread else { return S::Unavailable };
            if let Some(s) = thread_status(thread) {
                return s;
            }
            if repo.subscribed {
                S::SubscribedToList
            } else if repo.thread_types.contains(input.subscription_type) {
                S::SubscribedToThreadType
            } else if thread.is_some_and(|t| t.subscribed()) {
                S::SubscribedToThread
            } else {
                S::None
            }
        }
        None => {
            let Some(thread) = input.thread else { return S::Unavailable };
            if let Some(s) = thread_status(thread) {
                return s;
            }
            if thread.is_some_and(|t| t.subscribed()) {
                S::SubscribedToThread
            } else {
                S::None
            }
        }
    }
}

/// `ThreadSubscriptionCalculator#form_action`: what the subscribe button does.
pub fn form_action(status: SubscriptionStatus) -> &'static str {
    match status {
        SubscriptionStatus::IgnoringList | SubscriptionStatus::IgnoringThread | SubscriptionStatus::None => "subscribe",
        _ => "unsubscribe",
    }
}

/// A user subscribed to a thread, with the reason they are subscribed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Subscriber {
    pub user: UserId,
    /// Stored reason string: a thread subscription's reason, "thread_type" or "list".
    pub reason: String,
}

/// `ListSubscription.default_reason`.
pub const LIST_REASON: &str = "list";
/// `ThreadTypeSubscription::DEFAULT_REASON`.
pub const THREAD_TYPE_REASON: &str = "thread_type";
/// `ThreadSubscription.default_reason`.
pub const THREAD_REASON: &str = "thread";

/// A repository subscription row for subscriber computation
/// (`Newsies::ListSubscription.each`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListSubscriber {
    pub user: UserId,
    pub ignored: bool,
}

/// `Notifications::Subscriptions.subscribers` (subscriptions.rb:605-660):
/// thread subscribers first, then thread-type subscribers, then list
/// subscribers. The first reason seen per user wins (`||=`). Ignoring the
/// thread or muting the repository removes the user entirely.
///
/// Inputs are in storage order. `thread_type_watchers` are users with a
/// thread-type subscription matching the thread's subscription type.
pub fn subscribers(
    thread_subs: &[ThreadSubscription],
    thread_type_watchers: &[UserId],
    list_subs: &[ListSubscriber],
) -> Vec<Subscriber> {
    let mut ignored: BTreeSet<UserId> = BTreeSet::new();
    let mut order: Vec<UserId> = Vec::new();
    let mut subscribed: BTreeMap<UserId, String> = BTreeMap::new();
    let mut add = |user: UserId, reason: &str, ignored: &BTreeSet<UserId>, subscribed: &mut BTreeMap<UserId, String>| {
        if ignored.contains(&user) || subscribed.contains_key(&user) {
            return;
        }
        subscribed.insert(user, reason.to_owned());
        order.push(user);
    };

    for s in thread_subs {
        if s.ignored {
            ignored.insert(s.user);
            subscribed.remove(&s.user);
            continue;
        }
        let reason = s.reason.as_deref().unwrap_or(THREAD_REASON);
        add(s.user, reason, &ignored, &mut subscribed);
    }
    for u in thread_type_watchers {
        add(*u, THREAD_TYPE_REASON, &ignored, &mut subscribed);
    }
    for l in list_subs {
        if l.ignored {
            ignored.insert(l.user);
            subscribed.remove(&l.user);
        } else {
            add(l.user, LIST_REASON, &ignored, &mut subscribed);
        }
    }
    order
        .into_iter()
        .filter(|u| !ignored.contains(u))
        .filter_map(|u| subscribed.remove(&u).map(|reason| Subscriber { user: u, reason }))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RepoId;

    fn thread() -> ThreadRef {
        ThreadRef { repo: RepoId::new(1).unwrap(), thread_type: ThreadType::Issue, id: 7 }
    }

    fn sub(user: u64, reason: Option<&str>, ignored: bool) -> ThreadSubscription {
        ThreadSubscription {
            user: UserId(user),
            thread: thread(),
            reason: reason.map(str::to_owned),
            ignored,
            events: BTreeSet::new(),
            created_at: UnixTime(0),
        }
    }

    #[test]
    fn subscribe_keeps_reason_unless_forced() {
        let s = apply_subscribe(None, UserId(1), thread(), "comment", false, &[], UnixTime(1));
        let (r, f) = subscribe_options("mention", None);
        assert!(f);
        let s = apply_subscribe(Some(s), UserId(1), thread(), &r, f, &[], UnixTime(2));
        assert_eq!(s.reason.as_deref(), Some("mention"));
        let (r, f) = subscribe_options("comment", None);
        assert!(!f);
        let s = apply_subscribe(Some(s), UserId(1), thread(), &r, f, &[], UnixTime(3));
        assert_eq!(s.reason.as_deref(), Some("mention"));
        assert_eq!(s.created_at, UnixTime(1));
    }

    #[test]
    fn subscribe_clears_ignore_and_fills_null_reason() {
        let s = apply_ignore(None, UserId(1), thread(), UnixTime(1));
        assert!(s.ignored && s.reason.is_none());
        let s = apply_subscribe(Some(s), UserId(1), thread(), "comment", false, &[], UnixTime(2));
        assert!(!s.ignored);
        assert_eq!(s.reason.as_deref(), Some("comment"));
    }

    #[test]
    fn watch_levels() {
        let custom = WatchLevel::Custom([ThreadType::Release, ThreadType::Commit].into_iter().collect());
        let r = RepositorySubscription::from_level(&custom, UnixTime(1));
        assert_eq!(r.level(), WatchLevel::Custom([ThreadType::Release].into_iter().collect()));
        let empty = RepositorySubscription::from_level(&WatchLevel::Custom(BTreeSet::new()), UnixTime(1));
        assert_eq!(empty.level(), WatchLevel::Participating);
        assert_eq!(RepositorySubscription::from_level(&WatchLevel::Ignoring, UnixTime(1)).level(), WatchLevel::Ignoring);
    }

    #[test]
    fn status_calculator() {
        let repo = RepositorySubscription { thread_types: [ThreadType::PullRequest].into_iter().collect(), ..Default::default() };
        let pr = ThreadType::PullRequest;
        let st = subscription_status(&StatusInput { repository: Some(Some(&repo)), thread: Some(None), subscription_type: &pr });
        assert_eq!(st, SubscriptionStatus::SubscribedToThreadType);
        assert_eq!(form_action(st), "unsubscribe");
        let ign = sub(1, None, true);
        let st = subscription_status(&StatusInput { repository: Some(Some(&repo)), thread: Some(Some(&ign)), subscription_type: &pr });
        assert_eq!(st, SubscriptionStatus::IgnoringThread);
        let muted = RepositorySubscription { muted: true, ..Default::default() };
        let st = subscription_status(&StatusInput { repository: Some(Some(&muted)), thread: None, subscription_type: &pr });
        assert_eq!(st, SubscriptionStatus::IgnoringList);
        let st = subscription_status(&StatusInput { repository: Some(None), thread: None, subscription_type: &pr });
        assert_eq!(st, SubscriptionStatus::Unavailable);
        let mut ev = sub(1, Some("manual"), false);
        ev.events.insert(ThreadEvent::Closed);
        let st = subscription_status(&StatusInput { repository: None, thread: Some(Some(&ev)), subscription_type: &pr });
        assert_eq!(st, SubscriptionStatus::SubscribedToThreadEvents);
    }

    #[test]
    fn subscriber_merge() {
        let t = [sub(1, Some("mention"), false), sub(2, None, true), sub(3, Some("comment"), false)];
        let lists = [
            ListSubscriber { user: UserId(1), ignored: false },
            ListSubscriber { user: UserId(2), ignored: false },
            ListSubscriber { user: UserId(3), ignored: true },
            ListSubscriber { user: UserId(5), ignored: false },
        ];
        let got = subscribers(&t, &[UserId(4), UserId(1)], &lists);
        let pairs: Vec<(u64, &str)> = got.iter().map(|s| (s.user.0, s.reason.as_str())).collect();
        assert_eq!(pairs, vec![(1, "mention"), (4, "thread_type"), (5, "list")]);
    }

    #[test]
    fn merged_event_only_for_prs() {
        assert_eq!(ThreadEvent::valid_for(&["closed", "merged", "x"], false), vec![ThreadEvent::Closed]);
        assert_eq!(ThreadEvent::valid_for(&["merged"], true), vec![ThreadEvent::Merged]);
    }
}
