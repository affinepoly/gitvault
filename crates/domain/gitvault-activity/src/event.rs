//! Event types and the stored event (`lib/stratocaster/event.rb`).

use crate::payload::Payload;
use crate::{EventId, OrgId, RepoId, UnixTime, UserId};

/// `Stratocaster::Event::*_EVENT` (`event.rb:11-27`), each the
/// `EVENT_TYPE` of its `Attributes` class.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EventType {
    CommitComment,
    Create,
    Delete,
    Follow,
    Fork,
    Gollum,
    IssueComment,
    Issues,
    Member,
    Public,
    PullRequest,
    PullRequestReview,
    PullRequestReviewComment,
    Push,
    Release,
    Watch,
    Sponsor,
}

impl EventType {
    pub const ALL: [EventType; 17] = [
        EventType::CommitComment,
        EventType::Create,
        EventType::Delete,
        EventType::Follow,
        EventType::Fork,
        EventType::Gollum,
        EventType::IssueComment,
        EventType::Issues,
        EventType::Member,
        EventType::Public,
        EventType::PullRequest,
        EventType::PullRequestReview,
        EventType::PullRequestReviewComment,
        EventType::Push,
        EventType::Release,
        EventType::Watch,
        EventType::Sponsor,
    ];

    /// The `type` field of the API body.
    pub fn as_str(self) -> &'static str {
        match self {
            EventType::CommitComment => "CommitCommentEvent",
            EventType::Create => "CreateEvent",
            EventType::Delete => "DeleteEvent",
            EventType::Follow => "FollowEvent",
            EventType::Fork => "ForkEvent",
            EventType::Gollum => "GollumEvent",
            EventType::IssueComment => "IssueCommentEvent",
            EventType::Issues => "IssuesEvent",
            EventType::Member => "MemberEvent",
            EventType::Public => "PublicEvent",
            EventType::PullRequest => "PullRequestEvent",
            EventType::PullRequestReview => "PullRequestReviewEvent",
            EventType::PullRequestReviewComment => "PullRequestReviewCommentEvent",
            EventType::Push => "PushEvent",
            EventType::Release => "ReleaseEvent",
            EventType::Watch => "WatchEvent",
            EventType::Sponsor => "SponsorEvent",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|t| t.as_str() == s)
    }

    /// `WORKFLOW_EVENT_TYPES` (`event.rb:29-34`).
    pub fn is_workflow(self) -> bool {
        matches!(
            self,
            EventType::CommitComment | EventType::Delete | EventType::IssueComment | EventType::PullRequestReviewComment
        )
    }

    /// `pull_request_or_issues_event?` (`event.rb:561-563`).
    pub fn is_pull_request_or_issues(self) -> bool {
        matches!(self, EventType::PullRequest | EventType::Issues)
    }

    /// `user_event?` (`event.rb:509-511`): about a user, not a repository.
    pub fn is_user_event(self) -> bool {
        matches!(self, EventType::Follow | EventType::Sponsor)
    }
}

/// `Stratocaster::RefType` (`ref_type.rb`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RefType {
    Repository,
    Branch,
    Tag,
    Unknown,
}

impl RefType {
    pub fn as_str(self) -> &'static str {
        match self {
            RefType::Repository => "repository",
            RefType::Branch => "branch",
            RefType::Tag => "tag",
            RefType::Unknown => "unknown",
        }
    }

    /// `RefType.from_ref` (`ref_type.rb:10-14`): any ref containing
    /// `refs/tags` is a tag, every other ref a branch; no ref is `default`.
    pub fn from_ref(full_ref: Option<&str>, default: RefType) -> RefType {
        match full_ref {
            None => default,
            Some(r) if r.contains("refs/tags") => RefType::Tag,
            Some(_) => RefType::Branch,
        }
    }

    /// `RefType#path_segment` (`ref_type.rb:16-21`).
    pub fn path_segment(self) -> Option<&'static str> {
        match self {
            RefType::Branch => Some("compare"),
            RefType::Tag => Some("tree"),
            _ => None,
        }
    }
}

/// `Attributes#parse_ref` (`attributes.rb:71-73`): `ref.split("/", 3).last`,
/// so `refs/heads/feature/x` is `feature/x`.
pub fn parse_ref(full_ref: &str) -> String {
    full_ref.splitn(3, '/').last().unwrap_or(full_ref).to_owned()
}

/// Who pushed (`Attributes#set_actor_from_pusher`, `attributes.rb:85-92`):
/// a user, or a deploy key, in which case the actor is the repository's
/// creator or owner.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PusherType {
    User,
    DeployKey,
}

impl PusherType {
    pub fn as_str(self) -> &'static str {
        match self {
            PusherType::User => "user",
            PusherType::DeployKey => "deploy_key",
        }
    }
}

/// The event's `sender` hash (`Event#sender=`, `event.rb:196-213`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActorRef {
    pub id: UserId,
    pub login: String,
    pub display_login: String,
}

/// The event's `repo` hash (`Event#repo=`, `event.rb:233-252`), with the
/// owner's login (the `user` hash) the API joins into `name`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepoRef {
    pub id: RepoId,
    pub name: String,
    pub owner_login: String,
    /// `source_id`, the network id (`fanout.rb:105-108`).
    pub network_id: u64,
}

/// The event's `org` hash (`Event#org=`, `event.rb:215-231`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OrgRef {
    pub id: OrgId,
    pub login: String,
}

/// An event before it is stored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewEvent {
    pub event_type: EventType,
    pub actor: ActorRef,
    pub repo: Option<RepoRef>,
    /// The repository owner when the owner is an organization.
    pub org: Option<OrgRef>,
    /// The repository was public at dispatch time (`self.public =
    /// value.public?`, `event.rb:245`).
    pub public: bool,
    pub created_at: UnixTime,
    pub payload: Payload,
    /// The users who may see the event in the organization dashboard
    /// (`org:N`), fixed at dispatch time (`dispatcher.rb:36-41`).
    pub team_members: Vec<UserId>,
}

/// A stored event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Event {
    pub id: EventId,
    pub event_type: EventType,
    pub actor: ActorRef,
    pub repo: Option<RepoRef>,
    pub org: Option<OrgRef>,
    pub public: bool,
    pub created_at: UnixTime,
    pub updated_at: UnixTime,
    pub payload: Payload,
    pub team_members: Vec<UserId>,
}

impl Event {
    pub fn from_new(id: EventId, e: NewEvent) -> Self {
        Self {
            id,
            event_type: e.event_type,
            actor: e.actor,
            repo: e.repo,
            org: e.org,
            public: e.public,
            created_at: e.created_at,
            updated_at: e.created_at,
            payload: e.payload,
            team_members: e.team_members,
        }
    }

    /// `Event#public?` (`event.rb:264-266`): follow and sponsor events are
    /// always public.
    pub fn is_public(&self) -> bool {
        self.public || self.event_type.is_user_event()
    }

    /// `has_labeled_action?` (`event.rb:553-555`).
    pub fn has_labeled_action(&self) -> bool {
        self.payload.action() == Some("labeled")
    }

    /// `target_id` (`event.rb:361-364`): the followed or sponsored user.
    pub fn target(&self) -> Option<(UserId, &str)> {
        self.payload.target()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ref_rules() {
        assert_eq!(parse_ref("refs/heads/feature/x"), "feature/x");
        assert_eq!(parse_ref("refs/tags/v1"), "v1");
        assert_eq!(RefType::from_ref(Some("refs/tags/v1"), RefType::Unknown), RefType::Tag);
        assert_eq!(RefType::from_ref(Some("refs/heads/main"), RefType::Unknown), RefType::Branch);
        assert_eq!(RefType::from_ref(None, RefType::Repository), RefType::Repository);
        assert_eq!(RefType::Branch.path_segment(), Some("compare"));
    }

    #[test]
    fn type_names_round_trip() {
        for t in EventType::ALL {
            assert_eq!(EventType::parse(t.as_str()), Some(t));
        }
        assert!(EventType::Delete.is_workflow());
        assert!(!EventType::Push.is_workflow());
    }
}
