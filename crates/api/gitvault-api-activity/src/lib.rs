//! Events endpoints over `gitvault-activity`, ported from `app/api/events.rb`
//! (the Stratocaster branch of each route; the `GitVault.conduit_enabled?`
//! branch calls an external feed service and is not ported).
//!
//! Paths are legacy's internal forms (`/repositories/{id}`, `/user/{user_id}`,
//! `/organizations/{organization_id}`, `/networks/{owner}/{repo}`); a rewrite
//! layer maps the public paths. Mount with
//! `.merge(gitvault_api_activity::routes::<B>().with_state(backend))`.
//!
//! Every timeline response carries `X-Poll-Interval: 60`
//! (`timed_event_delivery`, `events.rb:524-532`), an `ETag` that is the
//! SHA-256 of the timeline key and the page's event ids
//! (`Timeline.fingerprint`, `timeline.rb:134-137`), and `Last-Modified` from
//! the newest `updated_at` on the page. Pagination is refused past
//! `page * per_page > 300` with 422 (`events.rb:562-564`).

mod handlers;
pub mod memory;
mod response;

/// The domain crate, re-exported so the assembled application can name
/// its stores and types.
pub use gitvault_activity;

use std::sync::Arc;

use axum::routing::get;
use axum::Router;

use gitvault_activity::ports::{EventStore, FilterFacts};
use gitvault_activity::{OrgId, RepoId, UserId};
use gitvault_core::auth::Principal;

/// A user account (`find_user!`, `exec_context.user`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserInfo {
    pub id: UserId,
    pub login: String,
    /// `private_profile?`; with it, others see no events
    /// (`private_profile_for?`, `packages/profiles/.../private_profile_dependency.rb:24-26`).
    pub private_profile: bool,
}

/// An organization (`find_org!`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OrgInfo {
    pub id: OrgId,
    pub login: String,
}

/// What the network route needs about a repository.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepoVisibility {
    pub public: bool,
    /// `network_id` (`source_id`).
    pub network_id: u64,
}

/// Lookups owned by other domains, and the two event roles.
pub trait ActivityLookups: Send + Sync {
    fn user(&self, id: UserId) -> Option<UserInfo>;
    fn org(&self, id: OrgId) -> Option<OrgInfo>;
    fn org_by_login(&self, login: &str) -> Option<OrgInfo>;
    /// `Repository.nwo` then `repository_or_404` (active, not disabled,
    /// not hidden from the caller), `finders_dependency.rb:137-149`.
    fn repo_by_nwo(&self, owner: &str, name: &str) -> Option<RepoId>;
    fn repository(&self, repo: RepoId) -> Option<RepoVisibility>;
    /// Role `event_reader` (`config/access_control/roles.rb:3171-3180`): the
    /// user themselves with `repo` scope, or a granular credential that can
    /// read the user's events.
    fn event_reader(&self, p: &Principal, user: UserId) -> bool;
    /// Role `user_org_event_reader` (`roles.rb:3182-3191`).
    fn user_org_event_reader(&self, p: &Principal, user: UserId, org: OrgId) -> bool;
}

/// Everything the events endpoints need.
pub trait ActivityBackend: Send + Sync + 'static {
    /// Authentication, authorization and the repository directory.
    type Api: gitvault_api::Backend;
    type Store: EventStore + Send + Sync;
    type Facts: FilterFacts + Send + Sync;
    type Lookups: ActivityLookups;

    fn api(&self) -> &Self::Api;
    fn store(&self) -> &Self::Store;
    fn facts(&self) -> &Self::Facts;
    fn lookups(&self) -> &Self::Lookups;
    /// `GitVault.alambic_avatar_url`, such as `https://avatars.gitvault.com`.
    fn avatars_base(&self) -> &str;
}

/// The routes, with legacy operation ids.
pub fn routes<B: ActivityBackend>() -> Router<Arc<B>> {
    use handlers as h;
    Router::new()
        // activity/list-public-events
        .route("/events", get(h::public::<B>))
        // activity/list-repo-events
        .route("/repositories/{id}/events", get(h::repo::<B>))
        // deprecated
        .route("/repositories/{id}/events/issues", get(h::repo_issues::<B>))
        // activity/list-public-events-for-repo-network
        .route("/networks/{owner}/{repo}/events", get(h::network::<B>))
        // activity/list-public-org-events
        .route("/organizations/{organization_id}/events", get(h::org::<B>))
        // activity/list-received-events-for-user
        .route("/user/{user_id}/received_events", get(h::received::<B>))
        // activity/list-received-public-events-for-user
        .route("/user/{user_id}/received_events/public", get(h::received_public::<B>))
        // activity/list-events-for-authenticated-user
        .route("/user/{user_id}/events", get(h::user_events::<B>))
        // activity/list-public-events-for-user
        .route("/user/{user_id}/events/public", get(h::user_public::<B>))
        // activity/list-org-events-for-authenticated-user
        .route("/user/{user_id}/events/orgs/{org}", get(h::user_org::<B>))
}
