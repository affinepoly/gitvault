//! Repository administration endpoints over `gitvault-repo-admin`.
//!
//! Ported from `app/api/repository_keys.rb` (deploy keys),
//! `repository_autolinks.rb`, `topics.rb`, `repository_invitations.rb`,
//! `repository_collaborators.rb` (the invitation half of add-collaborator),
//! `repository_activity_stars.rb` and `repositories.rb` (forks, transfer).
//!
//! Paths are the legacy internal ones: `/repositories/{id}/...`,
//! `/user/repository_invitations...`, `/user/starred...` and
//! `/user/{user_id}/starred`. The star check/star/unstar routes keep the
//! legacy `/user/starred/{owner}/{repo}` form, which names the repository
//! by owner and name. Mount with
//! `.merge(gitvault_api_repo_admin::routes::<B>().with_state(backend))`.
//!
//! Repository rows come from `gitvault-repos` ([`RepoAdminBackend::repos`]);
//! authentication, authorization and the deployment config from the
//! `gitvault_api::Backend` ([`RepoAdminBackend::api`]). Facts owned by other
//! systems (abuse, policy, plans, credential scopes for user-level
//! resources) come from [`AdminPolicy`]; the user and repository JSON other
//! serializers own comes from [`AdminLookups`].

mod access;
pub mod error;
pub mod handlers;
pub mod input;
pub mod json;
pub mod memory;
mod serial;

/// The domain crate, for embedders that name its store types.
pub use gitvault_repo_admin;

use std::future::Future;
use std::sync::Arc;

use axum::routing::{get, put};
use axum::Router;

use gitvault_core::auth::Principal;
use gitvault_core::error::StorageError;
use gitvault_core::RepoId;
use gitvault_repo_admin::autolink::AutolinkStore;
use gitvault_repo_admin::deploy_key::{DeployKeyStore, KeyScreen, KeySettings};
use gitvault_repo_admin::events::AdminEvents;
use gitvault_repo_admin::fork::{ForkCloner, ForkFacts};
use gitvault_repo_admin::invitation::{Collaborators, InvitationStore, InviteFacts};
use gitvault_repo_admin::star::StarStore;
use gitvault_repo_admin::topic::TopicStore;
use gitvault_repo_admin::transfer::{TransferExecutor, TransferFacts};
use gitvault_repos::{Account, AccountLookup, RepoStore, Repository};

/// JSON owned by other serializers, as complete objects in legacy field order.
pub trait AdminLookups: Send + Sync {
    /// `user_hash` (`User.ghost` for a missing user is the caller's choice).
    fn user(&self, id: u64) -> Option<String>;
    /// `simple_repository_hash` (also `graphql_simple_repository_hash`).
    fn simple_repository(&self, repo: &Repository) -> Option<String>;
    /// `repository_hash` for the viewer (forks, starred lists).
    fn repository(&self, repo: &Repository, viewer: Option<u64>) -> Option<String>;
    /// `full_repository_hash` for the viewer (create-fork).
    fn full_repository(&self, repo: &Repository, viewer: Option<u64>) -> Option<String>;
}

/// Credential grants for user-level resources, which the repository
/// `Authorizer` cannot answer (classic scopes `public_repo`, `repo`,
/// `repo:invite`; fine-grained `starring` and `administration`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UserGrant {
    /// `user_public_repository_invitation_reader` / `repository_invitation_accepter`
    /// (scope `public_repo` or `repo:invite`).
    RepositoryInvitations,
    /// `user_private_repository_invitation_reader` (scope `repo:invite`).
    PrivateRepositoryInvitations,
    /// `resources.starring.readable_by?`.
    StarringRead,
    /// `resources.starring.writable_by?`.
    StarringWrite,
    /// `list_private_stars` (scope `repo`).
    PrivateStars,
}

/// Facts from policy, abuse, plan and account systems.
pub trait AdminPolicy: Send + Sync {
    /// Whether the principal's credential grants this user-level access. A
    /// credential that does not narrow (`Credential::Full`) always does.
    fn user_grant(&self, principal: &Principal, grant: UserGrant) -> bool;
    fn invite_facts(&self, repo: &Repository, invitee: &Account, inviter: u64) -> InviteFacts;
    /// Except `concurrency_limited`, which should also include the
    /// per-network API fork rate limit (repositories.rb:1529).
    fn fork_facts(&self, parent: &Repository, forker: u64, owner: &Account) -> ForkFacts;
    /// Except `requester_can_admin` and `target_name_readable`, which the
    /// handler computes through the authorizer.
    fn transfer_facts(&self, repo: &Repository, requester: &Account, target: &Account) -> TransferFacts;
    /// `two_factor_requirement_met_by?`.
    fn two_factor_met(&self, repo: &Repository, user: u64) -> bool;
    /// `user.private_profile_for?(viewer)`.
    fn private_profile(&self, user: u64, viewer: Option<u64>) -> bool;
    /// `repo.empty?`.
    fn repo_is_empty(&self, repo: &Repository) -> bool;
    /// `org.can_create_repository?(user)` (`repo_forker` with an organization).
    fn can_create_in_org(&self, org: &Account, user: u64) -> bool;
    /// `repo.forking_disabled?`.
    fn forking_disabled(&self, repo: &Repository) -> bool;
    /// The `api_updates_invite_permission` flag for the owner.
    fn updates_invite_permission(&self, owner_id: u64) -> bool;
}

/// Direct forks of a repository (`repo.forks`).
pub trait NetworkIndex: Send + Sync {
    fn forks(&self, parent: RepoId) -> impl Future<Output = Result<Vec<RepoId>, StorageError>> + Send + '_;
    /// Records a new fork (the in-memory index needs it; a SQL index would
    /// read `parent_id`).
    fn record_fork(&self, parent: RepoId, fork: RepoId) -> impl Future<Output = Result<(), StorageError>> + Send + '_;
}

/// Deployment settings.
#[derive(Clone, Debug, Default)]
pub struct AdminSettings {
    pub keys: KeySettings,
}

/// Everything the repository administration endpoints need.
pub trait RepoAdminBackend: Send + Sync + 'static {
    /// Authentication, authorization and `ApiConfig`.
    type Api: gitvault_api::Backend;
    type Repos: RepoStore;
    type Accounts: AccountLookup;
    type Network: NetworkIndex;
    type Keys: DeployKeyStore;
    type KeyScreen: KeyScreen;
    type Autolinks: AutolinkStore;
    type Topics: TopicStore;
    type Invitations: InvitationStore;
    type Collaborators: Collaborators;
    type Stars: StarStore;
    type Cloner: ForkCloner;
    type Transfers: TransferExecutor;
    type Events: AdminEvents;
    type Lookups: AdminLookups;
    type Policy: AdminPolicy;

    fn api(&self) -> &Self::Api;
    fn repos(&self) -> &Self::Repos;
    fn accounts(&self) -> &Self::Accounts;
    fn network(&self) -> &Self::Network;
    fn keys(&self) -> &Self::Keys;
    fn key_screen(&self) -> &Self::KeyScreen;
    fn autolinks(&self) -> &Self::Autolinks;
    fn topics(&self) -> &Self::Topics;
    fn invitations(&self) -> &Self::Invitations;
    fn collaborators(&self) -> &Self::Collaborators;
    fn stars(&self) -> &Self::Stars;
    fn cloner(&self) -> &Self::Cloner;
    fn transfers(&self) -> &Self::Transfers;
    fn events(&self) -> &Self::Events;
    fn lookups(&self) -> &Self::Lookups;
    fn policy(&self) -> &Self::Policy;
    fn settings(&self) -> &AdminSettings;
    /// `GitVault.url`, for `html_url` (invitation permalinks).
    fn web_base(&self) -> &str;
    /// Unix seconds.
    fn now(&self) -> i64;
}

/// The routes. Legacy operation ids in comments.
pub fn routes<B: RepoAdminBackend>() -> Router<Arc<B>> {
    use handlers::{autolinks, forks, invitations, keys, stars, topics, transfer};
    Router::new()
        // repos/list-deploy-keys, repos/create-deploy-key
        .route("/repositories/{id}/keys", get(keys::list::<B>).post(keys::create::<B>))
        // repos/get-deploy-key, repos/delete-deploy-key
        .route("/repositories/{id}/keys/{key_id}", get(keys::get::<B>).delete(keys::delete::<B>))
        // repos/list-autolinks, repos/create-autolink
        .route("/repositories/{id}/autolinks", get(autolinks::list::<B>).post(autolinks::create::<B>))
        // repos/get-autolink, repos/delete-autolink
        .route("/repositories/{id}/autolinks/{autolink_id}", get(autolinks::get::<B>).delete(autolinks::delete::<B>))
        // repos/get-all-topics, repos/replace-all-topics
        .route("/repositories/{id}/topics", get(topics::get::<B>).put(topics::replace::<B>))
        // repos/list-invitations
        .route("/repositories/{id}/invitations", get(invitations::list::<B>))
        // repos/update-invitation, repos/delete-invitation
        .route(
            "/repositories/{id}/invitations/{invitation_id}",
            axum::routing::patch(invitations::update::<B>).delete(invitations::rescind::<B>),
        )
        // repos/add-collaborator
        .route("/repositories/{id}/collaborators/{username}", put(invitations::add_collaborator::<B>))
        // repos/list-invitations-for-authenticated-user
        .route("/user/repository_invitations", get(invitations::list_for_user::<B>))
        // repos/accept-invitation-for-authenticated-user, repos/decline-invitation-for-authenticated-user
        .route(
            "/user/repository_invitations/{invitation_id}",
            axum::routing::patch(invitations::accept::<B>).delete(invitations::decline::<B>),
        )
        // activity/list-stargazers-for-repo
        .route("/repositories/{id}/stargazers", get(stars::stargazers::<B>))
        // activity/list-repos-starred-by-authenticated-user
        .route("/user/starred", get(stars::starred_by_me::<B>))
        // activity/check-repo-is-starred-by-authenticated-user, activity/star-repo-for-authenticated-user,
        // activity/unstar-repo-for-authenticated-user
        .route(
            "/user/starred/{owner}/{repo}",
            get(stars::check::<B>).put(stars::star::<B>).delete(stars::unstar::<B>),
        )
        // activity/list-repos-starred-by-user
        .route("/user/{user_id}/starred", get(stars::starred_by_user::<B>))
        // repos/list-forks, repos/create-fork
        .route("/repositories/{id}/forks", get(forks::list::<B>).post(forks::create::<B>))
        // repos/transfer
        .route("/repositories/{id}/transfer", axum::routing::post(transfer::transfer::<B>))
}
