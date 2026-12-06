//! GitVault App REST endpoints over `gitvault-apps`.
//!
//! Legacy sources:
//! - `app/api/integrations.rb` (`Api::Integrations`): every endpoint there is
//!   authenticated as the app with a JWT (`attempt_login` is overridden to
//!   `attempt_login_from_integration`, :34-36), never with a token. Here that
//!   is the [`AppJwt`] extractor.
//! - `app/api/github_apps.rb` (`GET /app/:app_id`, served as `/apps/{slug}`).
//! - `app/api/integration_installations.rb` (`GET /installation/repositories`,
//!   `GET /user/installations/:id/repositories`).
//! - `app/api/users.rb:151-182` (`GET /user/installations`).
//! - Serializers: `app/api/serializer/integrations_dependency.rb`,
//!   `integration_installations_dependency.rb`.
//!
//! Mount with `routes::<B>().with_state(backend)`. The JWT routes must not go
//! through `gitvault_api::auth::middleware` as it stands (it would reject the
//! JWT as "Bad credentials"); see [`JWT_ROUTE_PREFIXES`].

mod body;
mod caller;
mod handlers;
mod json;
mod jwt_auth;
pub mod memory;

use std::sync::Arc;

use axum::routing::{get, post, put};
use axum::Router;

use gitvault_api::ApiConfig;
use gitvault_apps::ports::{AppStore, RepoInfo, RepositoryDirectory, TokenStore};
use gitvault_apps::{Account, AppService, Installation, InstallationId, Integration, IntegrationId};
use gitvault_core::auth::Authenticator;
use gitvault_core::{RepoId, StorageError};

pub use caller::{Caller, UserAuth};
pub use jwt_auth::AppJwt;
/// The apps domain whose ports [`AppsBackend`] names, for assemblies that
/// do not depend on it directly.
pub use gitvault_apps;

/// Deployment settings for app bodies.
#[derive(Clone, Debug)]
pub struct AppsConfig {
    pub api: ApiConfig,
    /// `GitVault.url`, such as `https://gitvault.com` (`html_url`).
    pub web_base: String,
}

/// App facts the domain `Integration` does not model yet
/// (`integration.description`, `.url`, timestamps).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AppDetails {
    pub description: Option<String>,
    /// `integration.url` (`external_url`).
    pub external_url: String,
    pub created_at: i64,
    pub updated_at: i64,
}

/// What these endpoints need beyond the `gitvault-apps` ports. Each method
/// names the legacy call it stands for; all of them belong in
/// `gitvault-apps` (or the accounts/repos domains) eventually.
///
/// JSON for accounts and repositories is returned pre-serialized (a JSON
/// text in legacy key order) so the existing serializers in `gitvault-api`
/// (`repos::body`, private today) can be plugged in without copying them.
pub trait AppsDirectory: Send + Sync {
    /// `Integration.find_by(slug:)`.
    fn app_by_slug(&self, slug: &str) -> Result<Option<Integration>, StorageError>;
    fn app_details(&self, app: IntegrationId) -> Result<Option<AppDetails>, StorageError>;
    /// `integration.installations` (any order).
    fn installations_of(&self, app: IntegrationId) -> Result<Vec<Installation>, StorageError>;
    /// `(created_at, updated_at)` of an installation, unix seconds.
    fn installation_times(&self, id: InstallationId) -> Result<(i64, i64), StorageError>;
    /// `installation.uninstall`.
    fn delete_installation(&self, id: InstallationId) -> Result<(), StorageError>;
    /// Repositories owned by `target` (`installation.repository_ids` for
    /// `repository_selection: all`), ascending.
    fn target_repository_ids(&self, target: Account) -> Result<Vec<RepoId>, StorageError>;
    /// A user or organization by id (`find_user!`, `find_org!` on the
    /// rewritten `:user_id` / `:organization_id`); never an enterprise.
    fn account_by_id(&self, id: u64) -> Result<Option<Account>, StorageError>;
    /// A user, organization or enterprise by login.
    fn account_by_login(&self, login: &str) -> Result<Option<Account>, StorageError>;
    /// `display_login`.
    fn account_login(&self, account: Account) -> Result<Option<String>, StorageError>;
    /// `/repos/{owner}/{repo}` lookup (`this_repo`).
    fn repo_by_name(&self, owner: &str, name: &str) -> Result<Option<RepoInfo>, StorageError>;
    /// `installations.with_user(user)`: installations of `app` the user can access.
    fn user_installations(&self, user: u64, app: IntegrationId) -> Result<Vec<Installation>, StorageError>;
    /// `user.can_access_installation?(installation)`.
    fn can_access_installation(&self, user: u64, installation: &Installation) -> Result<bool, StorageError>;
    /// `user.associated_installation_repository_ids(installation)`, ascending.
    fn user_installation_repository_ids(
        &self,
        user: u64,
        installation: &Installation,
    ) -> Result<Vec<RepoId>, StorageError>;
    /// `user.member_of?(org)` with read access to members (`gitvault_app_reader`).
    fn is_org_member(&self, user: u64, org: u64) -> Result<bool, StorageError>;

    /// `account(target)`: `user_hash` / `business_hash`.
    fn account_json(&self, account: Account) -> Result<Option<String>, StorageError>;
    /// `simple_owner_hash(integration)`.
    fn owner_json(&self, owner: Account) -> Result<Option<String>, StorageError>;
    /// The app's bot as `account(installation.suspended_by)`.
    fn bot_json(&self, app: IntegrationId) -> Result<Option<String>, StorageError>;
    /// `repository_hash` (`custom_properties: false`) or
    /// `repository_with_custom_properties_hash` (`true`), for `viewer`.
    fn repository_json(
        &self,
        repo: RepoId,
        viewer: Option<u64>,
        custom_properties: bool,
    ) -> Result<Option<String>, StorageError>;
}

/// What the app endpoints need.
pub trait AppsBackend: Send + Sync + 'static {
    type Apps: AppStore;
    type Repos: RepositoryDirectory;
    type Tokens: TokenStore;
    type Directory: AppsDirectory;
    type Authn: Authenticator;

    /// The domain service: JWT verification, token issuing.
    fn service(&self) -> &AppService<Self::Apps, Self::Repos, Self::Tokens>;
    fn directory(&self) -> &Self::Directory;
    /// Only for routers mounted without the auth middleware.
    fn authn(&self) -> &Self::Authn;
    fn config(&self) -> &AppsConfig;
    /// Unix seconds.
    fn now(&self) -> i64;

    /// The app a user-to-server (`ghu_`) token was issued to. The principal
    /// does not carry it (see the crate report).
    fn user_token_app(&self, token: &gitvault_auth::TokenInfo) -> Option<IntegrationId>;
    /// The grant of a `Principal::Installation` (its `Grant` is opaque).
    fn installation_grant(&self, principal: &gitvault_core::auth::Principal) -> Option<gitvault_apps::AccessGrant>;
}

/// Is `path` served by an [`AppJwt`] route? The `gitvault-api` auth
/// middleware must let these requests through without authenticating the
/// bearer credential: legacy `Api::Integrations#attempt_login` replaces the
/// token login with the JWT login for the whole class
/// (integrations.rb:34-36).
pub fn is_jwt_route(path: &str) -> bool {
    let segs: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    matches!(
        segs.as_slice(),
        ["app"]
            | ["app", "installations"]
            | ["app", "installations", _]
            | ["app", "installations", _, "suspended" | "access_tokens"]
            | ["repositories" | "organizations" | "user", _, "installation"]
    )
}

/// The routes. Legacy operation ids in comments.
pub fn routes<B: AppsBackend>() -> Router<Arc<B>> {
    Router::new()
        // apps/get-authenticated (integrations.rb:59-65)
        .route("/app", get(handlers::get_app::<B>))
        // apps/get-by-slug (github_apps.rb:4-29); public `/apps/:slug`
        .route("/app/{app_id}", get(handlers::get_app_by_id::<B>))
        // apps/list-installations (integrations.rb:67-82)
        .route("/app/installations", get(handlers::list_installations::<B>))
        // apps/get-installation, apps/delete-installation (integrations.rb:109-130)
        .route(
            "/app/installations/{id}",
            get(handlers::get_installation::<B>).delete(handlers::delete_installation::<B>),
        )
        // apps/suspend-installation, apps/unsuspend-installation (integrations.rb:132-152)
        .route(
            "/app/installations/{id}/suspended",
            put(handlers::suspend::<B>).delete(handlers::unsuspend::<B>),
        )
        // apps/create-installation-access-token (integrations.rb:161-275)
        .route("/app/installations/{id}/access_tokens", post(handlers::create_token::<B>))
        // apps/get-repo-installation (integrations.rb:402-416)
        .route("/repositories/{repository_id}/installation", get(handlers::repo_installation::<B>))
        // apps/get-org-installation (integrations.rb:379-400)
        .route("/organizations/{organization_id}/installation", get(handlers::org_installation::<B>))
        // apps/get-user-installation (integrations.rb:418-429)
        .route("/user/{user_id}/installation", get(handlers::user_installation::<B>))
        // apps/list-repos-accessible-to-installation (integration_installations.rb:12-44)
        .route("/installation/repositories", get(handlers::installation_repositories::<B>))
        // apps/list-installations-for-authenticated-user (users.rb:151-182)
        .route("/user/installations", get(handlers::user_installations::<B>))
        // apps/list-installation-repos-for-authenticated-user (integration_installations.rb:86-133)
        .route(
            "/user/installations/{id}/repositories",
            get(handlers::user_installation_repositories::<B>),
        )
}
