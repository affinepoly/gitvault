//! Block and interaction limit endpoints over `gitvault-moderation`,
//! ported from `app/api/user_blocking.rb` and `app/api/interaction_limits.rb`.
//!
//! Paths are the legacy internal forms (`/organizations/{id}/...`,
//! `/repositories/{id}/...`). Mount with
//! `.merge(gitvault_api_moderation::routes::<B>().with_state(backend))`.
//!
//! Not ported here: the pull request creation cap and bypass list routes of
//! `interaction_limits.rb` (`.../interaction-limits/pulls/...`).

pub mod body;
mod handlers;
pub mod memory;

use std::sync::Arc;

use axum::routing::get;
use axum::Router;

use gitvault_core::auth::Principal;
use gitvault_moderation::interaction::RepoRef;
use gitvault_moderation::ports::{BlockStore, Directory, InteractionLimitStore};
use gitvault_moderation::{AccountId, RepoId, Settings, Timestamp};

/// The moderation domain whose ports [`ModerationBackend`] names, for
/// assemblies that do not depend on it directly.
pub use gitvault_moderation;

/// The legacy `control_access` verbs these endpoints use, with the roles
/// behind them (config/access_control).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Ability {
    /// `:read_blocks` (`user_blocking_reader`, users_access.rb:107-110).
    ReadBlocks,
    /// `:block`, `:unblock` (`user_blocking_writer`, users_access.rb:112-115).
    ManageBlocks,
    /// `:read_org_blocks` (`organization_blocks_reader`, orgs_access.rb:426-429).
    ReadOrgBlocks(AccountId),
    /// `:manage_org_blocks` (`organization_blocks_writer`, orgs_access.rb:431-434).
    ManageOrgBlocks(AccountId),
    /// `:read_organization_interaction_limits` (org admin or moderator,
    /// organization/interaction_limits_dependency.rb:14-25).
    ReadOrgInteractionLimits(AccountId),
    /// `:set_organization_interaction_limits` (:32-43).
    SetOrgInteractionLimits(AccountId),
    /// `:read_user_interaction_limits` / `:write_user_interaction_limits`
    /// (users_access.rb:355-363): the user themself.
    ReadUserInteractionLimits,
    WriteUserInteractionLimits,
    /// `:read_repository_interaction_limits` (`repo_administration_reader`,
    /// repos_access.rb:530-533).
    ReadRepoInteractionLimits(RepoId),
    /// `:set_repository_interaction_limits` (`repo_interaction_limiter`,
    /// repos_access.rb:535-539; policy `:set_interaction_limits`).
    SetRepoInteractionLimits(RepoId),
}

/// Lookups and decisions owned by other domains.
pub trait ModerationLookups: Send + Sync {
    /// `user_hash` as JSON text, in legacy field order.
    fn user_json(&self, user: AccountId) -> Option<String>;
    /// The repository's owner and visibility. `None` is a 404.
    fn repository(&self, repo: RepoId) -> Option<RepoRef>;
    /// The `control_access` decision for `p` (credential narrowing included).
    fn allows(&self, p: &Principal, ability: Ability) -> bool;
}

/// Everything the moderation endpoints need.
pub trait ModerationBackend: Send + Sync + 'static {
    /// Authentication, repository directory and config.
    type Api: gitvault_api::Backend;
    type Blocks: BlockStore;
    type Limits: InteractionLimitStore;
    type Directory: Directory;
    type Lookups: ModerationLookups;

    fn api(&self) -> &Self::Api;
    fn blocks(&self) -> &Self::Blocks;
    fn limits(&self) -> &Self::Limits;
    fn directory(&self) -> &Self::Directory;
    fn lookups(&self) -> &Self::Lookups;
    fn settings(&self) -> Settings;
    fn now(&self) -> Timestamp;
}

/// The routes. Legacy operation ids in comments.
pub fn routes<B: ModerationBackend>() -> Router<Arc<B>> {
    use handlers as h;
    Router::new()
        // users/list-blocked-by-authenticated-user
        .route("/user/blocks", get(h::user_list::<B>))
        // users/check-blocked, users/block, users/unblock
        .route("/user/blocks/{username}", get(h::user_check::<B>).put(h::user_block::<B>).delete(h::user_unblock::<B>))
        // orgs/list-blocked-users
        .route("/organizations/{org_id}/blocks", get(h::org_list::<B>))
        // orgs/check-blocked-user, orgs/block-user, orgs/unblock-user
        .route(
            "/organizations/{org_id}/blocks/{username}",
            get(h::org_check::<B>).put(h::org_block::<B>).delete(h::org_unblock::<B>),
        )
        // interactions/{get,set,remove}-restrictions-for-repo
        .route(
            "/repositories/{id}/interaction-limits",
            get(h::repo_get::<B>).put(h::repo_set::<B>).delete(h::repo_delete::<B>),
        )
        // interactions/{get,set,remove}-restrictions-for-org
        .route(
            "/organizations/{org_id}/interaction-limits",
            get(h::org_limits_get::<B>).put(h::org_limits_set::<B>).delete(h::org_limits_delete::<B>),
        )
        // interactions/{get,set,remove}-restrictions-for-authenticated-user
        .route(
            "/user/interaction-limits",
            get(h::user_limits_get::<B>).put(h::user_limits_set::<B>).delete(h::user_limits_delete::<B>),
        )
}
