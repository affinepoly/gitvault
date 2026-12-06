//! Timeline keys (`lib/stratocaster/timeline_types.rb`, `events_key` in
//! `packages/stratocaster/app/models/user/stratocaster_dependency.rb:27-42`,
//! `Organization#events_key`, `Stratocasters::Domain#repo_event_key`) and
//! fanout (`lib/stratocaster/fanout.rb`).

use std::fmt;

use crate::event::{EventType, NewEvent};
use crate::{OrgId, RepoId, UserId};

/// A timeline. The string form ([`fmt::Display`]) is the legacy index key,
/// which is also the prefix of the ETag fingerprint.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum TimelineKey {
    /// `public`: every public event.
    Public,
    /// `actor:N`: everything user N did.
    Actor(UserId),
    /// `actor:N:public`.
    ActorPublic(UserId),
    /// `user:N`: private events user N receives (homepage_all).
    User(UserId),
    /// `user:N:public`: public events user N receives (homepage_public).
    UserPublic(UserId),
    /// `user:N:received_events`: read-only key, merged from `user:N` and
    /// `user:N:public` (`user_received_events_timeline.rb`).
    UserReceivedEvents(UserId),
    /// `repo:N`.
    Repo(RepoId),
    /// `repo:N:issues`: issue and pull request events.
    RepoIssues(RepoId),
    /// `network:N:public`, N the network (`source_id`).
    Network(u64),
    /// `org:N:public`.
    OrgPublic(OrgId),
    /// `org:N`: the organization dashboard (org_all).
    OrgAll(OrgId),
}

impl fmt::Display for TimelineKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TimelineKey::Public => write!(f, "public"),
            TimelineKey::Actor(u) => write!(f, "actor:{}", u.0),
            TimelineKey::ActorPublic(u) => write!(f, "actor:{}:public", u.0),
            TimelineKey::User(u) => write!(f, "user:{}", u.0),
            TimelineKey::UserPublic(u) => write!(f, "user:{}:public", u.0),
            TimelineKey::UserReceivedEvents(u) => write!(f, "user:{}:received_events", u.0),
            TimelineKey::Repo(r) => write!(f, "repo:{}", r.get()),
            TimelineKey::RepoIssues(r) => write!(f, "repo:{}:issues", r.get()),
            TimelineKey::Network(n) => write!(f, "network:{n}:public"),
            TimelineKey::OrgPublic(o) => write!(f, "org:{}:public", o.0),
            TimelineKey::OrgAll(o) => write!(f, "org:{}", o.0),
        }
    }
}

/// How a timeline is read (`Timeline.for`, `timeline.rb:59-77`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Strategy {
    /// `Stratocaster::Timeline`.
    Rest,
    /// `OrgAllTimeline`.
    OrgAll,
    /// `UserReceivedEventsTimeline`.
    ReceivedEvents,
    /// `HomepageAllTimeline`.
    HomepageAll,
}

impl TimelineKey {
    pub fn strategy(&self) -> Strategy {
        match self {
            TimelineKey::OrgAll(_) => Strategy::OrgAll,
            TimelineKey::UserReceivedEvents(_) => Strategy::ReceivedEvents,
            TimelineKey::User(_) => Strategy::HomepageAll,
            _ => Strategy::Rest,
        }
    }

    /// `Timeline#public?` (`timeline.rb:115-117`).
    pub fn is_public(&self) -> bool {
        self.to_string().ends_with("public")
    }
}

/// The index keys an event is inserted into (`Fanout#perform`, the
/// `keys_for_*` methods in `ELIGIBLE_FOR_FANOUT` order, `fanout.rb:15-41,84-127`).
///
/// `targets` are the users whose homepage receives the event (the
/// `Attributes#targets`); the sender is removed (`fanout.rb:72-74`).
pub fn fanout_keys(event: &NewEvent, targets: &[UserId]) -> Vec<TimelineKey> {
    let public = event.public || event.event_type.is_user_event();
    let mut keys = Vec::new();
    // keys_for_public
    if public {
        keys.push(TimelineKey::Public);
    }
    // keys_for_actor
    keys.push(TimelineKey::Actor(event.actor.id));
    if public {
        keys.push(TimelineKey::ActorPublic(event.actor.id));
    }
    // keys_for_repo
    if let Some(repo) = &event.repo {
        keys.push(TimelineKey::Repo(repo.id));
        if event.event_type.is_pull_request_or_issues() {
            keys.push(TimelineKey::RepoIssues(repo.id));
        }
        // keys_for_network
        if public {
            keys.push(TimelineKey::Network(repo.network_id));
        }
    }
    if let Some(org) = &event.org {
        // keys_for_org
        if public {
            keys.push(TimelineKey::OrgPublic(org.id));
        }
        // keys_for_org_all
        if event.event_type != EventType::Watch {
            keys.push(TimelineKey::OrgAll(org.id));
        }
    }
    // keys_for_homepage_public / keys_for_homepage_all
    let mut seen = std::collections::HashSet::new();
    for t in targets {
        if *t == event.actor.id || !seen.insert(*t) {
            continue;
        }
        keys.push(if public { TimelineKey::UserPublic(*t) } else { TimelineKey::User(*t) });
    }
    keys
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::{ActorRef, OrgRef, RepoRef};
    use crate::payload::Payload;
    use crate::UnixTime;

    fn ev(public: bool, t: EventType, org: bool) -> NewEvent {
        NewEvent {
            event_type: t,
            actor: ActorRef { id: UserId(1), login: "mona".into(), display_login: "mona".into() },
            repo: Some(RepoRef { id: RepoId::new(5).unwrap(), name: "r".into(), owner_login: "o".into(), network_id: 4 }),
            org: org.then(|| OrgRef { id: OrgId(3), login: "o".into() }),
            public,
            created_at: UnixTime(0),
            payload: Payload::Public,
            team_members: vec![],
        }
    }

    fn keys(e: &NewEvent, targets: &[u64]) -> Vec<String> {
        let t: Vec<UserId> = targets.iter().map(|&i| UserId(i)).collect();
        fanout_keys(e, &t).iter().map(ToString::to_string).collect()
    }

    #[test]
    fn public_push_in_org() {
        assert_eq!(
            keys(&ev(true, EventType::Push, true), &[1, 2, 2, 3]),
            [
                "public",
                "actor:1",
                "actor:1:public",
                "repo:5",
                "network:4:public",
                "org:3:public",
                "org:3",
                "user:2:public",
                "user:3:public"
            ]
        );
    }

    #[test]
    fn private_issue_event_stays_out_of_public_indexes() {
        assert_eq!(
            keys(&ev(false, EventType::Issues, true), &[2]),
            ["actor:1", "repo:5", "repo:5:issues", "org:3", "user:2"]
        );
    }

    #[test]
    fn watch_skips_org_all() {
        assert_eq!(keys(&ev(true, EventType::Watch, true), &[]), [
            "public",
            "actor:1",
            "actor:1:public",
            "repo:5",
            "network:4:public",
            "org:3:public"
        ]);
    }

    #[test]
    fn key_strings_and_strategies() {
        assert_eq!(TimelineKey::UserReceivedEvents(UserId(9)).to_string(), "user:9:received_events");
        assert_eq!(TimelineKey::OrgAll(OrgId(2)).strategy(), Strategy::OrgAll);
        assert!(TimelineKey::Network(1).is_public());
        assert!(!TimelineKey::Repo(RepoId::new(1).unwrap()).is_public());
    }
}
