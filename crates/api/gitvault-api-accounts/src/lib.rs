//! Account endpoints: users, emails, organizations, org memberships, outside
//! collaborators, teams and repository collaborators.
//!
//! Legacy sources (relative to `/work/decoded/app/api`): `users.rb`,
//! `user_emails.rb`, `organizations.rb`, `organization_members.rb`,
//! `organization_outside_collaborators.rb`, `organization_teams.rb`,
//! `organization_team_repositories.rb`, `repository_collaborators.rb`.
//!
//! Paths follow the public, login-based form already used by
//! `gitvault_api::repos` (`/users/{user}`, `/orgs/{org}`); the legacy
//! internal routes are `/user/:user_id` and `/organizations/:organization_id`
//! and the edge rewrites one to the other (`lib/api_routes/ast_endpoint.rb:129,142`).
//! Teams are addressed by slug (`/orgs/{org}/teams/{team_slug}`), as the
//! public API does. Repository collaborators use `/repositories/{id}` like
//! every other repository module.
//!
//! Authorization:
//! - identity comes from the shared `Principal` (`shared::request::principal`);
//! - repository checks go through the `Authorizer` (so token grants narrow);
//! - organization roles come from the `Organization` aggregate;
//! - account scopes (`user`, `user:email`, `read:org`, `admin:org`) are not
//!   expressible by `CredentialGrant` yet, so a narrowing credential gets the
//!   public view on reads and a 403 with its kind's message on private reads
//!   and writes (fail closed). See `docs` in the crate report.

pub mod details;
pub mod json;
pub mod memory;

mod body;
mod collaborators;
mod common;
mod emails;
mod orgs;
mod teams;
mod users;

use std::sync::Arc;

use axum::routing::{get, patch, put};
use axum::Router;

use gitvault_api::repos::ReposConfig;
use gitvault_authz::AbilityStore;
use gitvault_core::auth::{Authenticator, Authorizer};
use gitvault_orgs::OrgStore;
use gitvault_users::{UserStore, UsersService};

pub use body::team_node_id;
pub use details::{AccountDetails, MemDetails, Plan, Profile, TeamDetails};

/// Deployment settings.
#[derive(Clone, Debug)]
pub struct AccountsConfig {
    /// API, docs, web and avatar bases (shared with the repository bodies).
    pub urls: ReposConfig,
    /// `GitVault.stealth_email_enabled?` (user_emails.rb:156).
    pub stealth_email_enabled: bool,
    /// `GitVault.bypass_org_invites_enabled?` (organization_members.rb:351):
    /// adding a non-member through `PUT /orgs/{org}/memberships/{user}`
    /// adds them directly. When false the invitation flow would run, which
    /// is not modelled; the endpoint refuses with 422.
    pub bypass_org_invites: bool,
}

/// What the account endpoints need.
pub trait AccountsBackend: Send + Sync + 'static {
    type Users: UserStore + Send + Sync + 'static;
    type Orgs: OrgStore + Send + Sync + 'static;
    type Abilities: AbilityStore + 'static;
    type Authz: Authorizer + 'static;
    type Authn: Authenticator + 'static;
    type Details: AccountDetails + 'static;

    /// Accounts and emails (gitvault-users).
    fn users(&self) -> &UsersService<Self::Users>;
    /// Organizations and teams (gitvault-orgs). Organization ids are the
    /// account ids of `users()` rows with type `Organization`.
    fn orgs(&self) -> &Self::Orgs;
    /// Repository facts, grants and team membership (gitvault-authz).
    fn abilities(&self) -> &Self::Abilities;
    /// Repository decisions, credential narrowing included.
    fn authz(&self) -> &Self::Authz;
    fn authn(&self) -> &Self::Authn;
    /// Profile, counts and team attributes (bridge port, see `details`).
    fn details(&self) -> &Self::Details;
    fn config(&self) -> &AccountsConfig;
}

/// The account routes. Merge into the main router with
/// `.merge(gitvault_api_accounts::routes::<B>().with_state(backend))`.
pub fn routes<B: AccountsBackend>() -> Router<Arc<B>> {
    Router::new()
        // users/get-authenticated (users.rb:19)
        .route("/user", get(users::get_authenticated::<B>))
        // users/get-by-username (users.rb:230)
        .route("/users/{user}", get(users::get_by_login::<B>))
        // users/list-emails, users/add-email, users/delete-email (user_emails.rb:8, 53, 110)
        .route(
            "/user/emails",
            get(emails::list::<B>).post(emails::add::<B>).delete(emails::delete::<B>),
        )
        // users/set-primary-email-visibility (user_emails.rb:158)
        .route("/user/email/visibility", patch(emails::visibility::<B>))
        // orgs/get (organizations.rb:182)
        .route("/orgs/{org}", get(orgs::get::<B>))
        // orgs/list-members (organization_members.rb:10)
        .route("/orgs/{org}/members", get(orgs::list_members::<B>))
        // orgs/check-membership-for-user, orgs/remove-member (organization_members.rb:71, 179)
        .route(
            "/orgs/{org}/members/{user}",
            get(orgs::check_member::<B>).delete(orgs::remove_member::<B>),
        )
        // orgs/get-membership-for-user, set, remove (organization_members.rb:394, 239, 413)
        .route(
            "/orgs/{org}/memberships/{user}",
            get(orgs::get_membership::<B>)
                .put(orgs::set_membership::<B>)
                .delete(orgs::remove_membership::<B>),
        )
        // orgs/convert-member-to-outside-collaborator, orgs/remove-outside-collaborator (:29, :85)
        .route(
            "/orgs/{org}/outside_collaborators/{user}",
            put(orgs::convert_outside::<B>).delete(orgs::remove_outside::<B>),
        )
        // teams/list, teams/create (organization_teams.rb:28, 103)
        .route("/orgs/{org}/teams", get(teams::list::<B>).post(teams::create::<B>))
        // teams/get-by-name, teams/update-in-org, teams/delete-in-org (:256, :273, :413)
        .route(
            "/orgs/{org}/teams/{team_slug}",
            get(teams::get::<B>).patch(teams::update::<B>).delete(teams::delete::<B>),
        )
        // teams/list-child-in-org (organization_teams.rb:469)
        .route("/orgs/{org}/teams/{team_slug}/teams", get(teams::children::<B>))
        // teams/check-permissions-for-repo-in-org (organization_team_repositories.rb:91)
        .route(
            "/orgs/{org}/teams/{team_slug}/repositories/{id}",
            get(teams::check_repo::<B>),
        )
        // repos/check-collaborator (repository_collaborators.rb:112)
        .route("/repositories/{id}/collaborators/{user}", get(collaborators::check::<B>))
        // repos/get-collaborator-permission-level (repository_collaborators.rb:147)
        .route(
            "/repositories/{id}/collaborators/{user}/permission",
            get(collaborators::permission::<B>),
        )
}
