//! Account endpoints: users, emails, organizations, org memberships, outside
//! collaborators, teams and repository collaborators.
//!
//! Legacy sources (relative to `/work/decoded/app/api`): `users.rb`,
//! `user_emails.rb`, `organizations.rb`, `organization_members.rb`,
//! `organization_outside_collaborators.rb`, `organization_teams.rb`,
//! `organization_team_repositories.rb`, `repository_collaborators.rb`,
//! `repositories.rb` (list-teams).
//!
//! Paths are the legacy internal routes (`/user/:user_id`,
//! `/organizations/:organization_id`, `/organizations/:org_id/team/:team_id`,
//! `/repositories/:repository_id`); handlers take ids. Public URLs
//! (`/users/{user}`, `/orgs/{org}`, `/orgs/{org}/teams/{team_slug}`) reach
//! them through `gitvault_api::rewrite`, as legacy `GitVault::Routers::Api`
//! rewrites them. Member and collaborator usernames stay logins, as in legacy.
//!
//! Authorization:
//! - identity comes from the shared `Principal` (`shared::request::principal`);
//! - repository checks go through the `Authorizer` (so token grants narrow);
//! - organization roles come from the `Organization` aggregate;
//! - account scopes come from `gitvault_core::auth::account` (one per legacy
//!   verb): a classic token needs the verb's scopes (`user`, `user:email`,
//!   `read:org`, `admin:org`, ...), a fine-grained token its permission on
//!   the account (`emails`, `members`, `organization_administration`, ...).
//!   Without them a read gets the public view and a private read or write
//!   is the endpoint's denial (a 403 with the credential's message when the
//!   grant can see the account).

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

pub use body::{simple_user, team_hash, team_node_id, user_hash, UserOpts, UserView};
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
    /// The account's repository counters (`public_repos`,
    /// `total_private_repos`, `owned_private_repos`) from the repositories
    /// it owns (`gitvault_repos::counts`). `None` keeps the profile's.
    fn repo_counts(&self, _account: u64, _organization: bool) -> Option<gitvault_repos::RepoCounts> {
        None
    }
}

/// The account routes. Merge into the main router with
/// `.merge(gitvault_api_accounts::routes::<B>().with_state(backend))`.
pub fn routes<B: AccountsBackend>() -> Router<Arc<B>> {
    Router::new()
        // users/get-authenticated (users.rb:19)
        .route("/user", get(users::get_authenticated::<B>))
        // orgs/list-for-authenticated-user (organizations.rb:11)
        .route("/user/orgs", get(orgs::list_for_authenticated_user::<B>))
        // users/get-by-username (users.rb:230)
        .route("/user/{user_id}", get(users::get_by_login::<B>))
        // users/list-emails, users/add-email, users/delete-email (user_emails.rb:8, 53, 110)
        .route(
            "/user/emails",
            get(emails::list::<B>).post(emails::add::<B>).delete(emails::delete::<B>),
        )
        // users/set-primary-email-visibility (user_emails.rb:158)
        .route("/user/email/visibility", patch(emails::visibility::<B>))
        // orgs/get (organizations.rb:182)
        .route("/organizations/{organization_id}", get(orgs::get::<B>))
        // orgs/list-members (organization_members.rb:10)
        .route("/organizations/{organization_id}/members", get(orgs::list_members::<B>))
        // orgs/check-membership-for-user, orgs/remove-member (organization_members.rb:71, 179)
        .route(
            "/organizations/{organization_id}/members/{username}",
            get(orgs::check_member::<B>).delete(orgs::remove_member::<B>),
        )
        // orgs/get-membership-for-user, set, remove (organization_members.rb:394, 239, 413)
        .route(
            "/organizations/{organization_id}/memberships/{username}",
            get(orgs::get_membership::<B>)
                .put(orgs::set_membership::<B>)
                .delete(orgs::remove_membership::<B>),
        )
        // orgs/convert-member-to-outside-collaborator, orgs/remove-outside-collaborator (:29, :85)
        .route(
            "/organizations/{organization_id}/outside_collaborators/{username}",
            put(orgs::convert_outside::<B>).delete(orgs::remove_outside::<B>),
        )
        // teams/list, teams/create (organization_teams.rb:28, 103)
        .route("/organizations/{organization_id}/teams", get(teams::list::<B>).post(teams::create::<B>))
        // teams/get-by-name, teams/update-in-org, teams/delete-in-org (:256, :273, :413)
        .route(
            "/organizations/{organization_id}/team/{team_id}",
            get(teams::get::<B>).patch(teams::update::<B>).delete(teams::delete::<B>),
        )
        // teams/list-child-in-org (organization_teams.rb:469)
        .route("/organizations/{organization_id}/team/{team_id}/teams", get(teams::children::<B>))
        // teams/list-members-in-org, teams/list-members-legacy (organization_teams.rb:522)
        .route("/organizations/{organization_id}/team/{team_id}/members", get(teams::TeamMembers::list::<B>))
        // teams/check-permissions-for-repo-in-org (organization_team_repositories.rb:91)
        .route(
            "/organizations/{organization_id}/team/{team_id}/repositories/{id}",
            get(teams::check_repo::<B>),
        )
        // repos/list-collaborators (repository_collaborators.rb:12)
        .route("/repositories/{id}/collaborators", get(collaborators::list::<B>))
        // repos/list-teams (repositories.rb:1291)
        .route("/repositories/{id}/teams", get(collaborators::teams::<B>))
        // repos/check-collaborator (repository_collaborators.rb:112). The
        // parameter is `username`, as legacy names it: repo-admin serves PUT
        // on the same path, and axum merges the two method routers.
        .route("/repositories/{id}/collaborators/{username}", get(collaborators::check::<B>))
        // repos/get-collaborator-permission-level (repository_collaborators.rb:147)
        .route(
            "/repositories/{id}/collaborators/{username}/permission",
            get(collaborators::permission::<B>),
        )
}
