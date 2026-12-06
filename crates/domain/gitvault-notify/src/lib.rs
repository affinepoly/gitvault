//! Notifications domain (unit 4e), ported from legacy `packages/notifications`
//! and `lib/newsies`.
//!
//! - `reason`: subscription reasons, their groups and the precedence used to
//!   pick one reason when several apply.
//! - `subscription`: thread subscriptions, repository watching, the
//!   subscription status calculator and the subscriber computation.
//! - `mention`: `@user` and `@org/team` parsing from markdown, and the
//!   mention diff between two bodies.
//! - `recipients`: explicit recipients and reasons for an event, and the merge
//!   with subscribers into one reason per user.
//! - `delivery`: web and email settings and the per-reason handler decision.
//! - `thread`: notification entries (unread, read, done), `last_read_at`, the
//!   list filter and the summary model behind the REST API.
//! - `ports`, `memory`: storage ports and in-memory adapters.
//! - `consumer`: outbox consumer skeleton turning events into notifications.
//!
//! Only `gitvault_issues::ids` is used from the issues crate.

pub mod consumer;
pub mod delivery;
pub mod memory;
pub mod mention;
pub mod ports;
pub mod reason;
pub mod recipients;
pub mod subscription;
pub mod thread;

pub use gitvault_issues::ids::{IssueId, RepoId, TeamId, UserId};

/// Seconds since the Unix epoch, UTC. Legacy stores second precision
/// (`to_formatted_s(:db_utc)`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct UnixTime(pub i64);

/// Kind of thread a notification is about (`Newsies::Thread.to_type`).
/// Only the kinds this crate reasons about are listed; anything else is `Other`.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ThreadType {
    Issue,
    PullRequest,
    Discussion,
    Release,
    SecurityAlert,
    Commit,
    Gist,
    Other(String),
}

impl ThreadType {
    pub fn as_str(&self) -> &str {
        match self {
            ThreadType::Issue => "Issue",
            ThreadType::PullRequest => "PullRequest",
            ThreadType::Discussion => "Discussion",
            ThreadType::Release => "Release",
            ThreadType::SecurityAlert => "SecurityAlert",
            ThreadType::Commit => "Commit",
            ThreadType::Gist => "Gist",
            ThreadType::Other(s) => s,
        }
    }

    pub fn parse(s: &str) -> ThreadType {
        match s {
            "Issue" => ThreadType::Issue,
            "PullRequest" => ThreadType::PullRequest,
            "Discussion" => ThreadType::Discussion,
            "Release" => ThreadType::Release,
            "SecurityAlert" => ThreadType::SecurityAlert,
            "Commit" => ThreadType::Commit,
            "Gist" => ThreadType::Gist,
            other => ThreadType::Other(other.to_owned()),
        }
    }
}

/// A notification thread inside a repository (the newsies list/thread pair).
/// For pull requests the thread is the backing issue, so `id` is an `IssueId`
/// value for issues and pull requests; other thread types carry their own id.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ThreadRef {
    pub repo: RepoId,
    pub thread_type: ThreadType,
    pub id: u64,
}

impl ThreadRef {
    pub fn issue(repo: RepoId, issue: IssueId) -> Self {
        ThreadRef { repo, thread_type: ThreadType::Issue, id: issue.0 }
    }

    /// Legacy `thread_key`: `"<list_id>;<type>;<id>"`
    /// (`NotificationEntry.to_thread_key`, notification_entry.rb:680).
    pub fn key(&self) -> String {
        format!("{};{};{}", self.repo.get(), self.thread_type.as_str(), self.id)
    }
}
