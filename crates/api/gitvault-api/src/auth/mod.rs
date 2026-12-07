//! Request authentication, auth response headers and credential revocation.
//!
//! Legacy sources:
//! - Credential parsing: `app/api/request_credentials.rb` (`from_env`,
//!   `initialize_token_from_login_or_password`, `OAUTH_BASIC_PASSWORD`).
//! - Login and rejection: `app/api/app/user_login_dependency.rb:161-283`
//!   (`login_from_api_auth`, query-parameter rejection at :190-201),
//!   `app/platform/authorization/rest_api_failed_login_helper.rb:18-53`.
//! - Password over Basic: `lib/github/authentication/attempt.rb:76-82`
//!   (`login_password_present_and_supported?`), `app/api/app.rb:488-490`
//!   (`password_auth_blocked?` = `!GitVault.api_password_auth_supported?`,
//!   which is `GitVault.enterprise?`, `lib/github/config.rb:6509`).
//! - Headers: `app/api/app/delivery_dependency.rb:84-99,431-434`.
//! - Revocation: `app/api/token_revocation.rb`,
//!   `app/api/description/operations/credentials/revoke.yaml`,
//!   `packages/authentication/app/models/token_identification.rb`.
//!
//! This module does not extend `Backend`. It has its own [`AuthBackend`], a
//! function ([`authenticate_request`]), an axum middleware ([`middleware`])
//! and [`routes`].

use std::collections::HashMap;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Query, Request, State};
use axum::http::{header, HeaderMap, HeaderName, HeaderValue, StatusCode, Uri};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::Router;
use base64::Engine;

use gitvault_auth::format;
use gitvault_auth::scopes;
use gitvault_auth::{Clock, TokenAuthenticator, TokenInfo, TokenStore};
use gitvault_core::auth::{Credential, Principal};

use crate::platform;
use crate::response::ApiError;
use crate::shared::request::Authed;
use crate::ApiConfig;

/// What the auth endpoints and middleware need.
pub trait AuthBackend: Send + Sync + 'static {
    type Tokens: TokenStore;
    type Clock: Clock;

    fn authenticator(&self) -> &TokenAuthenticator<Self::Tokens, Self::Clock>;
    fn config(&self) -> &ApiConfig;

    /// `GitVault.api_password_auth_supported?` (true only on Enterprise).
    /// When false, a Basic password that is not a token is ignored.
    fn api_password_auth_supported(&self) -> bool {
        false
    }

    /// `GitVault.single_or_multi_tenant_enterprise?`. When false, the
    /// revocation endpoint accepts anonymous requests only.
    fn enterprise(&self) -> bool {
        false
    }

    /// Verifies a login and password (Enterprise only). The default refuses
    /// every password: password verification is not ported.
    fn verify_password(&self, _login: &str, _password: &str) -> Option<u64> {
        None
    }

    /// The browser-session authenticator for requests that carry no token
    /// (the web app calling the API with its session cookie), if one is
    /// installed.
    ///
    /// # Returns
    /// `None` by default: such requests are anonymous.
    fn sessions(&self) -> Option<&dyn SessionAuthenticator> {
        None
    }
}

/// A browser session's verdict on an API request without a token.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SessionAuth {
    /// No (usable) session cookie: the request is anonymous.
    None,
    /// A live session of this user. It does not narrow, like a legacy web
    /// session.
    User(u64),
    /// A session cookie on a state-changing request without a valid CSRF
    /// token, or from another site: 403 with this message.
    Rejected(&'static str),
    /// The session store did not answer: 503.
    Unavailable,
}

/// Resolves the session cookie of an API request (implemented by the web
/// sign-in crate). Safe methods need only the cookie; state-changing ones
/// also need the session's CSRF token in the `Scoped-CSRF-Token` header.
pub trait SessionAuthenticator: Send + Sync {
    /// Authenticates a request from its headers.
    ///
    /// # Parameters:
    /// - `headers`: the request headers (cookies, CSRF header,
    ///   `Sec-Fetch-Site`).
    /// - `method`: the request method.
    /// - `peer_ip`: the client address, when known.
    ///
    /// # Returns
    /// The verdict; see [`SessionAuth`].
    fn authenticate<'a>(
        &'a self,
        headers: &'a HeaderMap,
        method: &'a axum::http::Method,
        peer_ip: Option<String>,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = SessionAuth> + Send + 'a>>;
}

/// `Api::RequestCredentials::AUTHORIZATION_SCHEMES`.
const TOKEN_SCHEMES: [&str; 3] = ["bearer", "oauth2", "token"];
/// `Api::RequestCredentials::TOKEN_PARAMS`, checked in this order.
const TOKEN_PARAMS: [&str; 3] = ["bearer_token", "access_token", "oauth_token"];
/// `GitVault-Authentication-Token-Expiration`
/// (`delivery_dependency.rb:13`).
pub const TOKEN_EXPIRATION_HEADER: &str = "gitvault-authentication-token-expiration";
const AUTH_VIA_QUERY_PARAMS_BLOG_POST_URL: &str =
    "https://developer.gitvault.com/changes/2020-02-10-deprecating-auth-through-query-param";

/// Parsed request credentials. Secrets are redacted from `Debug`.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Credentials {
    pub login: Option<String>,
    pub password: Option<String>,
    pub token: Option<String>,
    pub via_params: bool,
}

impl std::fmt::Debug for Credentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Credentials")
            .field("login", &self.login.as_ref().map(|_| "[REDACTED]"))
            .field("password", &self.password.as_ref().map(|_| "[REDACTED]"))
            .field("token", &self.token.as_ref().map(|_| "[REDACTED]"))
            .field("via_params", &self.via_params)
            .finish()
    }
}

impl Credentials {
    /// `set_token`: only ASCII tokens are accepted.
    fn set_token(&mut self, t: &str) {
        if t.is_ascii() {
            self.token = Some(t.to_owned());
        }
    }

    fn token_present(&self) -> bool {
        self.token.as_deref().is_some_and(|t| !t.is_empty())
    }

    fn login_password_present(&self) -> bool {
        self.login.as_deref().is_some_and(|l| !l.is_empty())
            && self.password.as_deref().is_some_and(|p| !p.is_empty())
    }
}

/// `OAUTH_BASIC_PASSWORD = /^(x-oauth-basic)?$/`.
fn is_oauth_basic_password(p: &str) -> bool {
    p.is_empty() || p == "x-oauth-basic"
}

/// `Api::RequestCredentials.from_env`: the `Authorization` header (Basic or a
/// token scheme), else the query parameters, then
/// `initialize_token_from_login_or_password`.
pub fn parse_credentials(headers: &HeaderMap, uri: &Uri) -> Credentials {
    let mut creds = Credentials::default();
    let auth = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok());
    let mut header_used = false;
    if let Some(auth) = auth.filter(|a| !a.is_empty()) {
        // Rack::Auth::AbstractRequest: `parts = authorization.split(' ', 2)`.
        let (scheme, params) = auth.split_once(' ').unwrap_or((auth, ""));
        let scheme = scheme.to_ascii_lowercase();
        if scheme == "basic" {
            header_used = true;
            let decoded = base64::engine::general_purpose::STANDARD
                .decode(params.trim())
                .ok()
                .map(|b| String::from_utf8_lossy(&b).into_owned())
                .unwrap_or_default();
            let (login, password) = decoded.split_once(':').unwrap_or((&decoded, ""));
            creds.login = Some(login.to_owned());
            creds.password = Some(password.to_owned());
        } else if TOKEN_SCHEMES.contains(&scheme.as_str()) {
            header_used = true;
            creds.set_token(params);
        }
    }
    if !header_used {
        if let Ok(Query(q)) = Query::<HashMap<String, String>>::try_from_uri(uri) {
            if let Some(v) = TOKEN_PARAMS.iter().find_map(|k| q.get(*k)) {
                creds.set_token(v);
                creds.via_params = creds.token_present();
            }
        }
    }
    // initialize_token_from_login_or_password
    let login = creds.login.clone().unwrap_or_default();
    let password = creds.password.clone().unwrap_or_default();
    if format::looks_like_token(&login) && is_oauth_basic_password(&password) {
        creds.set_token(&login);
    } else if format::looks_like_token(&password) {
        creds.set_token(&password);
    }
    creds
}

/// The result of authenticating a request. Stored in request extensions by
/// [`middleware`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuthOutcome {
    pub principal: Principal,
    /// Present when a token authenticated the request.
    pub token: Option<TokenInfo>,
}

impl AuthOutcome {
    pub fn anonymous() -> Self {
        Self { principal: Principal::Anonymous, token: None }
    }
}

fn bad_credentials() -> ApiError {
    ApiError::new(401, "Bad credentials")
}

/// `login_from_api_auth`.
pub fn authenticate_request<B: AuthBackend>(
    b: &B,
    headers: &HeaderMap,
    uri: &Uri,
) -> Result<AuthOutcome, ApiError> {
    login(b, headers, uri).map(|(outcome, _)| outcome)
}

/// [`authenticate_request`], plus the id of the authenticated user (for the
/// rate-limit key), so callers never need to look inside `Principal`.
fn login<B: AuthBackend>(
    b: &B,
    headers: &HeaderMap,
    uri: &Uri,
) -> Result<(AuthOutcome, Option<u64>), ApiError> {
    let creds = parse_credentials(headers, uri);
    let password_supported =
        b.api_password_auth_supported() && creds.login_password_present();
    // Attempt#credentials_present?: a password is ignored entirely when
    // password auth is blocked, so the request is anonymous.
    if !creds.token_present() && !password_supported {
        return Ok((AuthOutcome::anonymous(), None));
    }
    if creds.via_params {
        let mut e = ApiError::new(
            400,
            format!(
                "Must specify access token via Authorization header. {AUTH_VIA_QUERY_PARAMS_BLOG_POST_URL}"
            ),
        );
        e.documentation_path = Some("/v3/#oauth2-token-sent-in-a-header");
        return Err(e);
    }
    // Attempt#try_auth: a present token decides the result.
    if let Some(token) = creds.token.as_deref().filter(|t| !t.is_empty()) {
        let info = b
            .authenticator()
            .authenticate_token(token)
            .map_err(|e| ApiError::from_auth(&e))?;
        let id = info.actor_id;
        let principal = Principal::Actor { id, credential: Credential::Grant(info.grant.clone()) };
        return Ok((AuthOutcome { principal, token: Some(info) }, Some(id)));
    }
    let login = creds.login.as_deref().unwrap_or_default();
    let password = creds.password.as_deref().unwrap_or_default();
    match b.verify_password(login, password) {
        // Password authentication does not narrow (legacy basic auth acts with full access).
        Some(id) => Ok((AuthOutcome { principal: Principal::actor(id), token: None }, Some(id))),
        None => Err(bad_credentials()),
    }
}

/// An endpoint's `@accepted_scopes`. Handlers put it in the response
/// extensions; without it the header shows `repo` (legacy default).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AcceptedScopes(pub Vec<&'static str>);

/// Ruby `Time#utc.to_s`: `2024-01-02 03:04:05 UTC`.
pub use crate::shared::time::ruby_utc;

/// The auth headers of `delivery_dependency.rb:84-99`.
///
/// For classic (`OauthAccess`) tokens: `X-OAuth-Scopes` (access level joined
/// with ", "), `X-Accepted-OAuth-Scopes` (public accepted scopes, sorted,
/// default `repo`) and the expiration header when the token expires. For
/// fine-grained tokens: only the expiration header. `X-OAuth-Client-Id` needs
/// the OAuth application, which is not modelled.
pub fn auth_headers(
    token: Option<&TokenInfo>,
    accepted: Option<&[&str]>,
) -> Vec<(HeaderName, HeaderValue)> {
    let mut out = Vec::new();
    let Some(t) = token else { return out };
    let mut push = |name: &'static str, value: String| {
        if let Ok(v) = HeaderValue::from_str(&value) {
            out.push((HeaderName::from_static(name), v));
        }
    };
    if let Some(s) = &t.scopes {
        push("x-oauth-scopes", s.join(", "));
        let accepted = accepted.unwrap_or(&["repo"]);
        push("x-accepted-oauth-scopes", scopes::filter_public(accepted).join(", "));
    }
    if let Some(exp) = t.expires_at {
        push(TOKEN_EXPIRATION_HEADER, ruby_utc(exp));
    }
    out
}

/// Authenticates every request, stores [`AuthOutcome`] in the request
/// extensions and adds the auth headers to the response. Rejections use the
/// legacy bodies. Use with `axum::middleware::from_fn_with_state`.
///
/// An authenticated user also gets a [`platform::Actor`] extension with the
/// legacy rate-limit key `user-<id>` (`RateLimitKey`), so the rate limiter
/// applies the authenticated limit. Anonymous requests get none and are keyed
/// by client IP.
pub async fn middleware<B: AuthBackend>(
    State(b): State<Arc<B>>,
    mut req: Request,
    next: Next,
) -> Response {
    let (mut outcome, mut actor_id) = match login(&*b, req.headers(), req.uri()) {
        Ok(o) => o,
        Err(e) => return e.render(b.config()),
    };
    // No token: the web app's browser session, when one is installed.
    if actor_id.is_none() {
        if let Some(sessions) = b.sessions() {
            let peer = req
                .extensions()
                .get::<axum::extract::ConnectInfo<std::net::SocketAddr>>()
                .map(|c| c.0.ip().to_string());
            match sessions.authenticate(req.headers(), req.method(), peer).await {
                SessionAuth::None => {}
                SessionAuth::User(id) => {
                    outcome = AuthOutcome { principal: Principal::actor(id), token: None };
                    actor_id = Some(id);
                }
                SessionAuth::Rejected(message) => return ApiError::new(403, message).render(b.config()),
                SessionAuth::Unavailable => return ApiError::new(503, "Service unavailable").render(b.config()),
            }
        }
    }
    let token = outcome.token.clone();
    if let Some(id) = actor_id {
        req.extensions_mut().insert(platform::Actor {
            rate_limit_key: format!("user-{id}"),
            authenticated: true,
        });
    }
    req.extensions_mut().insert(outcome);
    let mut resp = next.run(req).await;
    let accepted = resp.extensions().get::<AcceptedScopes>().cloned();
    for (k, v) in auth_headers(token.as_ref(), accepted.as_ref().map(|a| a.0.as_slice())) {
        resp.headers_mut().insert(k, v);
    }
    resp
}

/// `POST /credentials/revoke`.
pub fn routes<B: AuthBackend>(backend: Arc<B>) -> Router {
    Router::new()
        .route("/credentials/revoke", post(revoke::<B>))
        .with_state(backend)
}

/// `revoke.yaml`: `credentials` holds 1 to 1000 strings.
const MAX_CREDENTIALS: usize = 1000;

async fn revoke<B: AuthBackend>(
    State(b): State<Arc<B>>,
    auth: Authed,
    headers: HeaderMap,
    uri: Uri,
    body: Bytes,
) -> Response {
    let cfg = b.config();
    // The middleware's outcome when it ran; otherwise authenticate here.
    let outcome = match auth.0 {
        Some(o) => Ok(o),
        None => authenticate_request(&*b, &headers, &uri),
    };
    match outcome {
        Err(e) => return e.render(cfg),
        Ok(o) if o.principal != Principal::Anonymous && !b.enterprise() => {
            let mut e = ApiError::new(403, "This API endpoint can only be accessed anonymously.");
            e.documentation_path = Some("/credentials/revoke#revoke-a-list-of-credentials");
            return e.render(cfg);
        }
        Ok(_) => {}
    }
    let value: serde_json::Value = match serde_json::from_slice(&body) {
        Ok(v) => v,
        Err(_) => return ApiError::new(400, "Problems parsing JSON").render(cfg),
    };
    let creds: Option<Vec<String>> = value
        .get("credentials")
        .and_then(|c| c.as_array())
        .and_then(|a| a.iter().map(|x| x.as_str().map(str::to_owned)).collect());
    let creds = match creds {
        Some(c) if !c.is_empty() && c.len() <= MAX_CREDENTIALS => c,
        _ => return ApiError::validation("Invalid request.").render(cfg),
    };
    // TokenIdentification.identify_tokens: strip, dedupe, bucket.
    let mut seen = std::collections::HashSet::new();
    let store = b.authenticator().store();
    let now = b.authenticator().clock().now();
    for raw in creds.iter().map(|c| c.trim()) {
        if !seen.insert(raw) {
            continue;
        }
        if format::identify_revocable(raw).is_some() {
            // Legacy enqueues TokenRevocationJob; this revokes inline. A store
            // failure does not change the response, which is always 202.
            let _ = store.revoke_by_hash(&format::hash_token(raw), now);
        }
    }
    StatusCode::ACCEPTED.into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ruby_time() {
        assert_eq!(ruby_utc(0), "1970-01-01 00:00:00 UTC");
        assert_eq!(ruby_utc(1_709_251_199), "2024-02-29 23:59:59 UTC");
    }

    #[test]
    fn credentials_debug_is_redacted() {
        let c = Credentials { token: Some("ghp_secret".into()), ..Default::default() };
        assert!(!format!("{c:?}").contains("secret"));
    }
}
