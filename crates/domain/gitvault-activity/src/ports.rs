//! Ports: the event store with its timeline indexes, the lookups the outbox
//! consumer needs to build an event, and the facts the viewer filters read.

use std::future::Future;

use crate::event::{Event, NewEvent};
use crate::filters::{FilterContext, Viewer};
use crate::json::Json;
use crate::timeline::TimelineKey;
use crate::{ActivityError, EventId, RepoId, UserId};

/// Where an event came from: the outbox row and the event's position among
/// those the row produced. Inserting the same source twice is a no-op, which
/// makes the consumer idempotent without a separate processed-id table
/// (fundamental 08, decision 4).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SourceKey {
    pub outbox_id: u64,
    pub index: u32,
}

/// The event table and the timeline indexes (legacy `stratocaster_events`
/// and the MySQL indexer's key-value rows).
pub trait EventStore {
    /// Stores the event, assigns its id, and prepends the id to each index
    /// in `keys`, trimming each to [`crate::DEFAULT_INDEX_SIZE`]
    /// (`mysql_indexer.rb:44-49`). One transaction. Returns the existing id
    /// when `source` was already stored.
    fn insert<'a>(
        &'a self,
        source: SourceKey,
        event: NewEvent,
        keys: Vec<TimelineKey>,
    ) -> impl Future<Output = Result<EventId, ActivityError>> + Send + 'a;

    /// The index, newest first, at most [`crate::DEFAULT_INDEX_SIZE`] ids.
    fn ids<'a>(&'a self, key: &'a TimelineKey) -> impl Future<Output = Result<Vec<EventId>, ActivityError>> + Send + 'a;

    /// The events for `ids` in the given order; missing ids are dropped
    /// (`Service#ids_to_events`, `service.rb`: `get_all(*ids).compact!`).
    fn get_all<'a>(&'a self, ids: &'a [EventId]) -> impl Future<Output = Result<Vec<Event>, ActivityError>> + Send + 'a;
}

/// A repository as the consumer sees it when it runs (current state,
/// fundamental 08 decision 5).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepoFacts {
    pub id: RepoId,
    pub name: String,
    pub owner_id: UserId,
    pub owner_login: String,
    pub owner_is_org: bool,
    pub public: bool,
    /// `source_id`.
    pub network_id: u64,
    pub default_branch: String,
    pub description: Option<String>,
    /// `created_by_user`, the deploy-key actor before the owner
    /// (`attributes.rb:89`).
    pub created_by: Option<UserId>,
}

/// A user account.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserFacts {
    pub id: UserId,
    pub login: String,
    pub display_login: String,
}

/// What a push brought in (`Pushes::CommitsHelper`): the rev-list size and
/// the last [`crate::payload::COMMITS_LOADED`] commits, oldest first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PushCommits {
    pub total: u64,
    /// `distinct_commits_pushed.size`.
    pub distinct: u64,
    pub commits: Vec<CommitFacts>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitFacts {
    pub sha: String,
    pub author_email: String,
    pub author_name: String,
    pub message: String,
    /// New to the repository with this push (`distinct_commit?`).
    pub distinct: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IssueFacts {
    pub number: u64,
    pub author: UserId,
    /// `issue_hash`.
    pub json: Json,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PullFacts {
    pub number: u64,
    /// `pull_request_hash(full: true)`.
    pub json: Json,
}

/// Lookups owned by other domains. `Ok(None)` means the record is gone;
/// legacy then builds no event (`to_hash` returns `{}`).
pub trait ActivityDirectory {
    fn repository(&self, repo: RepoId) -> impl Future<Output = Result<Option<RepoFacts>, ActivityError>> + Send + '_;
    fn user(&self, user: UserId) -> impl Future<Output = Result<Option<UserFacts>, ActivityError>> + Send + '_;
    /// `Notifications::Subscriptions.repository_subscriber_ids_by_cursor`.
    fn subscribers(&self, repo: RepoId) -> impl Future<Output = Result<Vec<UserId>, ActivityError>> + Send + '_;
    /// Those of `candidates` who can read the private repository
    /// (`permitted_admin_and_member_ids`, `attributes.rb:165-182`;
    /// `repo.actor_ids(type: User)` in `team_members_filter.rb:904`).
    fn readers(
        &self,
        repo: RepoId,
        candidates: Vec<UserId>,
    ) -> impl Future<Output = Result<Vec<UserId>, ActivityError>> + Send + '_;
    /// `organization.people_ids` / `member_ids`.
    fn org_members(&self, org: UserId) -> impl Future<Output = Result<Vec<UserId>, ActivityError>> + Send + '_;
    fn push_commits<'a>(
        &'a self,
        repo: RepoId,
        before: &'a str,
        after: &'a str,
    ) -> impl Future<Output = Result<PushCommits, ActivityError>> + Send + 'a;
    fn issue(&self, issue_id: u64) -> impl Future<Output = Result<Option<IssueFacts>, ActivityError>> + Send + '_;
    /// The pull request backed by issue `issue_id`. `None` also when its head
    /// or base user is gone (`attributes/pull_request.rb:44-49`).
    fn pull_request(&self, issue_id: u64) -> impl Future<Output = Result<Option<PullFacts>, ActivityError>> + Send + '_;
    /// `issue_comment_hash`.
    fn comment(&self, comment_id: u64) -> impl Future<Output = Result<Option<Json>, ActivityError>> + Send + '_;
}

/// Gathers what the filters need for one batch of events.
pub trait FilterFacts {
    fn context<'a>(
        &'a self,
        viewer: &'a Viewer,
        events: &'a [Event],
    ) -> impl Future<Output = Result<FilterContext, ActivityError>> + Send + 'a;
}

/// A shared event store is an event store (the in-process relay borrows
/// the application's).
impl<T: EventStore + Sync + ?Sized> EventStore for &T {
    fn insert<'a>(
        &'a self,
        source: SourceKey,
        event: NewEvent,
        keys: Vec<TimelineKey>,
    ) -> impl Future<Output = Result<EventId, ActivityError>> + Send + 'a {
        (**self).insert(source, event, keys)
    }

    fn ids<'a>(&'a self, key: &'a TimelineKey) -> impl Future<Output = Result<Vec<EventId>, ActivityError>> + Send + 'a {
        (**self).ids(key)
    }

    fn get_all<'a>(&'a self, ids: &'a [EventId]) -> impl Future<Output = Result<Vec<Event>, ActivityError>> + Send + 'a {
        (**self).get_all(ids)
    }
}

/// A shared directory is a directory (the in-process relay borrows the
/// application state).
impl<T: ActivityDirectory + Sync + ?Sized> ActivityDirectory for &T {
    fn repository(&self, repo: RepoId) -> impl Future<Output = Result<Option<RepoFacts>, ActivityError>> + Send + '_ {
        (**self).repository(repo)
    }
    fn user(&self, user: UserId) -> impl Future<Output = Result<Option<UserFacts>, ActivityError>> + Send + '_ {
        (**self).user(user)
    }
    fn subscribers(&self, repo: RepoId) -> impl Future<Output = Result<Vec<UserId>, ActivityError>> + Send + '_ {
        (**self).subscribers(repo)
    }
    fn readers(
        &self,
        repo: RepoId,
        candidates: Vec<UserId>,
    ) -> impl Future<Output = Result<Vec<UserId>, ActivityError>> + Send + '_ {
        (**self).readers(repo, candidates)
    }
    fn org_members(&self, org: UserId) -> impl Future<Output = Result<Vec<UserId>, ActivityError>> + Send + '_ {
        (**self).org_members(org)
    }
    fn push_commits<'a>(
        &'a self,
        repo: RepoId,
        before: &'a str,
        after: &'a str,
    ) -> impl Future<Output = Result<PushCommits, ActivityError>> + Send + 'a {
        (**self).push_commits(repo, before, after)
    }
    fn issue(&self, issue_id: u64) -> impl Future<Output = Result<Option<IssueFacts>, ActivityError>> + Send + '_ {
        (**self).issue(issue_id)
    }
    fn pull_request(&self, issue_id: u64) -> impl Future<Output = Result<Option<PullFacts>, ActivityError>> + Send + '_ {
        (**self).pull_request(issue_id)
    }
    fn comment(&self, comment_id: u64) -> impl Future<Output = Result<Option<Json>, ActivityError>> + Send + '_ {
        (**self).comment(comment_id)
    }
}
