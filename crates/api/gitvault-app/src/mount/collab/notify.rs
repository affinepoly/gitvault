//! `gitvault-api-notify`: notifications, thread and repository
//! subscriptions, watchers.
//!
//! The crate refuses fine-grained and app credentials itself
//! (`allow_user_via_granular_actor: false`) but does not check classic
//! scopes; `super::dispatch` applies the roles' `scope: %w(notifications
//! repo)` (`notification_dashboard_reader`, `notification_reader`,
//! `roles.rb:3077-3085`) to every route but the watchers list and the
//! deprecated threads redirect.
//!
//! Notification summaries and their subjects belong to the domains that
//! produce notifications, which do not yet: [`NotifyLookups::summary`] and
//! `subject` find none, so threads are 404s and inboxes are empty.

use gitvault_api::repos::body::{repository_hash, HashOptions};
use gitvault_api::repos::ReposBackend;
use gitvault_api_notify::gitvault_notify::memory::{MemEntries, MemSubscriptions};
use gitvault_api_notify::gitvault_notify::thread::{Subject, SummaryId};
use gitvault_api_notify::gitvault_notify::{RepoId, ThreadRef, UnixTime, UserId};
use gitvault_api_notify::{NotifyBackend, NotifyLookups, SummaryInfo};

use super::repo_row;
use crate::mount::people::simple_user_json;
use crate::state::Full;

/// The classic scopes the notification roles accept.
pub const SCOPES: &[&str] = &gitvault_api_notify::ACCEPTED_SCOPES;

/// Whether a path is served under the notification roles' scopes.
pub fn scoped(path: &str) -> bool {
    if path == "/notifications" || path.starts_with("/notifications/threads/") {
        return true;
    }
    let Some(rest) = path.strip_prefix("/repositories/") else { return false };
    matches!(rest.split_once('/').map(|(_, tail)| tail), Some("notifications" | "subscription"))
}

#[derive(Default)]
pub struct Stores {
    pub subscriptions: MemSubscriptions,
    pub entries: MemEntries,
}

impl NotifyLookups for Full {
    fn summary(&self, _id: SummaryId) -> Option<SummaryInfo> {
        None
    }
    fn subject(&self, _thread: &ThreadRef) -> Option<Subject> {
        None
    }
    fn simple_repository(&self, repo: RepoId) -> Option<String> {
        let r = repo_row(self, repo)?;
        let h = repository_hash(<Full as ReposBackend>::repos_config(self), &r, HashOptions::default());
        serde_json::to_string(&h).ok()
    }
    fn user(&self, user: UserId) -> Option<String> {
        let v = simple_user_json(self, user.0);
        (!v.is_null()).then(|| v.to_string())
    }
}

impl NotifyBackend for Full {
    type Api = Full;
    type Subscriptions = MemSubscriptions;
    type Entries = MemEntries;
    type Lookups = Full;

    fn api(&self) -> &Full {
        self
    }
    fn subscriptions(&self) -> &MemSubscriptions {
        &self.collab.notify.subscriptions
    }
    fn entries(&self) -> &MemEntries {
        &self.collab.notify.entries
    }
    fn lookups(&self) -> &Full {
        self
    }
    fn now(&self) -> UnixTime {
        UnixTime(Full::now(self))
    }
}
