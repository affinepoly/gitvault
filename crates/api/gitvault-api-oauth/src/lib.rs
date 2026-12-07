//! OAuth endpoints over `gitvault-oauth`.
//!
//! Legacy routes (`config/routes.rb:2452-2456`):
//! - `GET /login/oauth/authorize` (`oauth#request_access`) and
//!   `POST /login/oauth/authorize` (`oauth#authorize`). The HTML pages are
//!   not rendered: redirects are 302s, the consent page and the invalid
//!   redirect URI page are JSON decision bodies (see [`handlers::authorize`]).
//! - `GET|POST /login/oauth/access_token` (`oauth/access_tokens#create`).
//! - `POST /login/device/code` (`oauth#request_device_authorization`).
//!
//! The application token API (`app/api/applications.rb`), Basic client
//! authentication with the client id and a client secret:
//! - `POST|PATCH|DELETE /applications/{client_id}/token` (check, reset, delete),
//! - `DELETE /applications/{client_id}/grant`,
//! - `POST /applications/{client_id}/token/scoped` (GitVault Apps),
//! - `DELETE /applications/{client_id}/tokens` (410) and the removed
//!   `/applications/{client_id}/tokens/{access_token}` and
//!   `/applications/{client_id}/grants/{access_token}` routes (404, kept so
//!   tokens in paths are never served or logged by another route).
//!
//! The web side of the device flow (`/login/device`, user code entry and
//! approval) is HTML in legacy; it is exposed only as
//! `OAuthService::device_check` / `device_decide`.
//!
//! Mount with `routes::<B>().with_state(backend)`. These routes do their own
//! client authentication and must not go through the token-authenticating
//! `gitvault_api::auth::middleware` (see [`is_oauth_route`]).

mod body;
mod handlers;
pub mod memory;

use std::sync::Arc;

use axum::http::HeaderMap;
use axum::routing::{delete, get, post};
use axum::Router;
use serde_json::{Map, Value};

use gitvault_api::ApiConfig;
use gitvault_auth::{Clock, TokenStore};
use gitvault_oauth::ports::{OAuthStore, RateLimits, Users};
use gitvault_oauth::{OAuthClient, OAuthService};


/// A scoped installation created for `POST /applications/{client_id}/token/scoped`.
#[derive(Clone, Debug, PartialEq)]
pub struct ScopedInstallation {
    pub id: u64,
    /// `scoped_installation_hash`, pre-serialized.
    pub json: Value,
}

/// What the OAuth endpoints need beyond the domain service.
pub trait OAuthBackend: Send + Sync + 'static {
    type Store: OAuthStore;
    type Tokens: TokenStore;
    type Limits: RateLimits;
    type Users: Users;
    type Clock: Clock;

    #[allow(clippy::type_complexity)]
    fn service(&self) -> &OAuthService<Self::Store, Self::Tokens, Self::Limits, Self::Users, Self::Clock>;
    fn api_config(&self) -> &ApiConfig;
    /// The signed-in web user (the browser session), for the authorize
    /// endpoint.
    ///
    /// # Parameters:
    /// - `headers`: the request headers (the session cookie).
    /// - `csrf`: `None` for the consent page (GET); for the consent form
    ///   (POST), the submitted `authenticity_token` (or `Scoped-CSRF-Token`
    ///   header), empty when missing. A POST whose token does not belong to
    ///   the session must be treated as signed out.
    ///
    /// # Returns
    /// The user id, or `None` when signed out.
    fn session_user(&self, headers: &HeaderMap, csrf: Option<&str>) -> impl std::future::Future<Output = Option<u64>> + Send;
    /// `simple_user_hash(access.user)`.
    fn user_json(&self, user_id: u64) -> Option<Value>;
    /// `User.find_by(id: target_id)` or `User.find_by(login: target)`.
    fn find_target(&self, target_id: Option<u64>, login: Option<&str>) -> Option<u64>;
    /// `target.repositories.where(name:).pluck(:id)`.
    fn repository_ids_by_name(&self, target: u64, names: &[String]) -> Vec<u64>;
    /// `grant_scoped_installation_on` (provider.rb:417-434): the scoped
    /// installation for a user-to-server token. `Err` carries the
    /// `error_description` returned as 403.
    fn create_scoped_installation(
        &self,
        client: &OAuthClient,
        user_id: u64,
        target: u64,
        permissions: Option<&Map<String, Value>>,
        repository_ids: Option<&[u64]>,
    ) -> Result<ScopedInstallation, String>;
}

/// Paths served here. The token-authenticating middleware must let them
/// through: the token endpoints are unauthenticated and the application
/// API authenticates the client from Basic credentials
/// (`Api::Applications#attempt_login`, applications.rb:17-22).
pub fn is_oauth_route(path: &str) -> bool {
    path.starts_with("/login/oauth/") || path.starts_with("/login/device/") || path.starts_with("/applications/")
}

pub fn routes<B: OAuthBackend>() -> Router<Arc<B>> {
    Router::new()
        // oauth#request_access, oauth#authorize (routes.rb:2452-2453)
        .route("/login/oauth/authorize", get(handlers::authorize_get::<B>).post(handlers::authorize_post::<B>))
        // oauth/access_tokens#create, GET and POST (routes.rb:2454)
        .route("/login/oauth/access_token", get(handlers::access_token::<B>).post(handlers::access_token::<B>))
        // oauth#request_device_authorization (routes.rb:2456)
        .route("/login/device/code", post(handlers::device_code::<B>))
        // apps/check-token, apps/reset-token, apps/delete-token (applications.rb:43-109)
        .route(
            "/applications/{client_id}/token",
            post(handlers::check_token::<B>).patch(handlers::reset_token::<B>).delete(handlers::delete_token::<B>),
        )
        // apps/delete-authorization (applications.rb:121-132)
        .route("/applications/{client_id}/grant", delete(handlers::delete_grant::<B>))
        // apps/scope-token (applications.rb:134-184)
        .route("/applications/{client_id}/token/scoped", post(handlers::scoped_token::<B>))
        // deprecated delete-all (applications.rb:55-63)
        .route("/applications/{client_id}/tokens", delete(handlers::delete_all_tokens::<B>))
        // removed endpoints (applications.rb:35-39, 67-71, 91-95, 113-117)
        .route(
            "/applications/{client_id}/tokens/{access_token}",
            get(handlers::removed::<B>).post(handlers::removed::<B>).delete(handlers::removed::<B>),
        )
        .route("/applications/{client_id}/grants/{access_token}", delete(handlers::removed::<B>))
}
