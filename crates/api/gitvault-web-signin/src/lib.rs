//! Web sign-in endpoints over `gitvault-signin` (roadmap item 3), at the
//! legacy web paths (`config/routes.rb:2497-2620`, `2834`, `2980`):
//!
//! | Route | Legacy action |
//! |---|---|
//! | `GET /session` | the web app's bootstrap (user, CSRF token) |
//! | `POST /session` | `sessions#create` |
//! | `POST /logout` | `sessions#destroy` |
//! | `GET`/`POST /sessions/two-factor` | the second factor (`app_otp`) |
//! | `POST /sessions/two-factor/recovery` | a recovery code |
//! | `POST /sessions/sudo`, `GET /sessions/in_sudo` | sudo mode |
//! | `GET /settings/sessions`, `GET /settings/sessions/{id}` | session list and details |
//! | `DELETE /sessions/{id}/revoke` | revoke a session (sudo) |
//! | `DELETE /settings/sessions` | revoke every other session (sudo) |
//! | `GET /settings/two_factor_authentication`, `POST .../setup`, `.../enable`, `.../disable`, `.../recovery_codes` | two-factor settings (sudo for changes) |
//! | `POST /password_reset`, `GET`/`PUT /password_reset/{token}`, `POST /password_reset/{token}/2fa` | password reset |
//!
//! Answers are JSON for the web app (legacy renders HTML). Every
//! state-changing request needs the CSRF token ([`request`]); cookies are
//! described in [`cookies`]. [`ApiSessions`] lets a browser session
//! authenticate API calls from the web app.
//!
//! Mount these routes outside the API middleware: they authenticate with
//! the session cookie, not a token.

pub mod cookies;
pub mod handlers;
pub mod request;

use std::sync::{Arc, Weak};

use axum::http::{HeaderMap, Method};
use axum::routing::{delete, get, post};
use axum::Router;
use serde_json::Value;

use gitvault_api::auth::{SessionAuth, SessionAuthenticator};
use gitvault_signin::secret::SecretToken;
use gitvault_signin::{SignInPorts, SignInService};

use crate::cookies::{CookieNames, RequestCookies};
use crate::handlers::Handlers;
use crate::request::{CsrfToken, CSRF_HEADER};

/// Web settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WebConfig {
    /// `Secure` and `__Host-` cookies. Turn off only for plain-HTTP
    /// development.
    pub secure_cookies: bool,
    /// Take the client address from `X-Client-IP` (only behind a proxy
    /// that sets it and strips the client's own).
    pub trust_client_ip_header: bool,
}

impl Default for WebConfig {
    fn default() -> Self {
        Self { secure_cookies: true, trust_client_ip_header: false }
    }
}

/// What the endpoints need.
pub trait WebSignInBackend: Send + Sync + 'static {
    /// The sign-in service's adapters.
    type Ports: SignInPorts;

    /// The sign-in service.
    fn signin(&self) -> &SignInService<Self::Ports>;

    /// The web settings.
    fn web_config(&self) -> &WebConfig;

    /// `simple_user_hash` of a user, for the web app.
    ///
    /// # Parameters:
    /// - `user`: the user id.
    ///
    /// # Returns
    /// The JSON user, `null` when unknown.
    fn user_json(&self, user: u64) -> Value;
}

/// The routes and the session lookup for other endpoints.
pub struct WebSignIn;

impl WebSignIn {
    /// Every route in the module docs.
    ///
    /// # Returns
    /// The router over `Arc<B>`.
    pub fn routes<B: WebSignInBackend>() -> Router<Arc<B>> {
        Router::new()
            .route("/session", get(Handlers::<B>::show).post(Handlers::<B>::create))
            .route("/logout", post(Handlers::<B>::destroy))
            .route("/sessions/two-factor", get(Handlers::<B>::two_factor_show).post(Handlers::<B>::two_factor))
            .route("/sessions/two-factor/recovery", post(Handlers::<B>::two_factor_recovery))
            .route("/sessions/sudo", post(Handlers::<B>::sudo))
            .route("/sessions/in_sudo", get(Handlers::<B>::in_sudo))
            .route("/sessions/{id}/revoke", delete(Handlers::<B>::revoke_session))
            .route("/settings/sessions", get(Handlers::<B>::list_sessions).delete(Handlers::<B>::revoke_other_sessions))
            .route("/settings/sessions/{id}", get(Handlers::<B>::show_session))
            .route("/settings/two_factor_authentication", get(Handlers::<B>::two_factor_status))
            .route("/settings/two_factor_authentication/setup", post(Handlers::<B>::two_factor_setup))
            .route("/settings/two_factor_authentication/enable", post(Handlers::<B>::two_factor_enable))
            .route("/settings/two_factor_authentication/disable", post(Handlers::<B>::two_factor_disable))
            .route("/settings/two_factor_authentication/recovery_codes", post(Handlers::<B>::recovery_codes))
            .route("/password_reset", post(Handlers::<B>::reset_request))
            .route("/password_reset/{token}", get(Handlers::<B>::reset_show).put(Handlers::<B>::reset_update))
            .route("/password_reset/{token}/2fa", post(Handlers::<B>::reset_two_factor))
    }

    /// The signed-in user of a request, for endpoints served elsewhere
    /// (the OAuth consent page and form).
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `headers`: the request headers.
    /// - `csrf`: `None` for a read; for a state-changing request, the
    ///   submitted token, which must belong to the session (and the
    ///   request must not be cross-site, with both session cookies).
    ///
    /// # Returns
    /// The user id, or `None` (signed out, failed check, or store error).
    pub async fn session_user<B: WebSignInBackend>(b: &B, headers: &HeaderMap, csrf: Option<&str>) -> Option<u64> {
        let names = CookieNames::for_mode(b.web_config().secure_cookies);
        let cookies = RequestCookies::parse(headers);
        let key = cookies.get(names.session)?;
        if let Some(token) = csrf {
            let cross = headers.get("sec-fetch-site").and_then(|v| v.to_str().ok()).is_some_and(|v| v.eq_ignore_ascii_case("cross-site"));
            if cross || cookies.get(names.same_site) != Some(key) || !SecretToken::ct_eq(CsrfToken::for_session(key).as_bytes(), token.as_bytes()) {
                return None;
            }
        }
        let current = b.signin().authenticate(key, "").await.ok()??;
        Some(current.account.id)
    }
}

/// The browser-session authenticator for API calls from the web app.
/// Holds the backend weakly, so installing it in the API state does not
/// keep the application alive.
pub struct ApiSessions<B>(pub Weak<B>);

impl<B: WebSignInBackend> ApiSessions<B> {
    async fn verdict(&self, headers: &HeaderMap, method: &Method, peer_ip: Option<String>) -> SessionAuth {
        let Some(b) = self.0.upgrade() else { return SessionAuth::None };
        let names = CookieNames::for_mode(b.web_config().secure_cookies);
        let cookies = RequestCookies::parse(headers);
        let Some(key) = cookies.get(names.session) else { return SessionAuth::None };
        let safe = matches!(*method, Method::GET | Method::HEAD | Method::OPTIONS);
        let cross = headers.get("sec-fetch-site").and_then(|v| v.to_str().ok()).is_some_and(|v| v.eq_ignore_ascii_case("cross-site"));
        if cross {
            // Another site's page: never act as the user.
            return if safe { SessionAuth::None } else { SessionAuth::Rejected("Cross-site requests are not allowed.") };
        }
        if !safe {
            let token = headers.get(CSRF_HEADER).and_then(|v| v.to_str().ok()).unwrap_or("");
            if cookies.get(names.same_site) != Some(key) || !SecretToken::ct_eq(CsrfToken::for_session(key).as_bytes(), token.as_bytes()) {
                return SessionAuth::Rejected("Invalid authenticity token.");
            }
        }
        match b.signin().authenticate(key, peer_ip.as_deref().unwrap_or("unknown")).await {
            Ok(Some(c)) => SessionAuth::User(c.account.id),
            Ok(None) => SessionAuth::None,
            Err(_) => SessionAuth::Unavailable,
        }
    }
}

impl<B: WebSignInBackend> SessionAuthenticator for ApiSessions<B> {
    fn authenticate<'a>(
        &'a self,
        headers: &'a HeaderMap,
        method: &'a Method,
        peer_ip: Option<String>,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = SessionAuth> + Send + 'a>> {
        Box::pin(self.verdict(headers, method, peer_ip))
    }
}
