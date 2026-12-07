//! The flows: authorize decisions, the token endpoint, the device flow and
//! the operations behind the application token API.
//!
//! Legacy sources (file:line):
//! - `OauthController` (`app/controllers/oauth_controller.rb`): before
//!   actions (:21-40), `request_access` (:111-249), `request_device_authorization`
//!   (:251-261), `authorize` (:269-303), `redirect_back_with_access_code`
//!   (:450-462), `redirect_back_with_error` (:464-467),
//!   `ensure_application_can_send_callback_requests!` (:496-501),
//!   `get_redirect_uri` (:503-509), `reject_suspended_applications`
//!   (:511-522), `validate_redirect_uri`/`reject_invalid_redirect_uri`
//!   (:524-575), PKCE (:579-612), `authorize_rate_limited?` (:644-665),
//!   `less_permissive?` (:685-694), `current_user_matching_request?` (:696-699).
//! - `Oauth::AccessTokensController#create` (`app/controllers/oauth/access_tokens_controller.rb:55-116`),
//!   `rate_limit_device_access_token_requests` (:244-264), the token exchange
//!   detection (:266-285) and `OauthAccessTokenRateLimiting`
//!   (`app/controllers/concerns/oauth_access_token_rate_limiting.rb:130-157`).
//! - `OauthAccessTokenRequest` (`packages/app_security/app/models/oauth_access_token_request.rb`):
//!   `process` (:58-198), `device_access_lookup` (:202-251),
//!   `refresh_token_access_lookup` (:253-274), `oauth_flow_access_lookup`
//!   (:276-342), `get_redirect_uri` (:365-384), the error bodies (:446-525).
//! - `OauthAccess::Provider#access_for_code` (`packages/oauth_access_tokens/app/models/oauth_access/provider.rb:23-69`):
//!   the code is cleared on first lookup, before the client secret is
//!   checked, and a code older than ten minutes yields nothing.
//! - `DeviceAuthorizationRequest#process` (`packages/apps/app/models/device_authorization_request.rb:162-201`).
//! - `DeviceAuthorizationController#authorize` / `#verify_user_code`
//!   (`app/controllers/device_authorization_controller.rb:122-153,245-279`).
//! - `RefreshToken.for_plaintext_token` / `#redeem` (`packages/apps/app/models/refresh_token.rb:102-161`).
//! - `Api::Applications` helpers (`app/api/applications.rb:193-243`) and
//!   `grant_scoped_access_from` (`provider.rb:159-218`).

use gitvault_auth::{Clock, StoredToken, TokenAccess, TokenStore};
use gitvault_core::StorageError;

use crate::client::{ClientKind, OAuthClient};
use crate::model::{self, DeviceGrant, OAuthAccess, OAuthAuthorization, RefreshTokenRecord};
use crate::pkce;
use crate::ports::{OAuthStore, RateLimits, Users};
use crate::redirect::{self, RedirectContext};
use crate::scopes;
use crate::uri;

/// Legacy feature flags that change the flows. Each names its flag.
#[derive(Clone, Copy, Debug)]
pub struct OAuthPolicy {
    /// `oauth_pkce_check` on and `oauth_pkce_quelled` off: malformed PKCE
    /// authorize requests get 400 and verifier failures `invalid_grant`.
    /// Legacy default: off (only logged). Default here: on.
    pub pkce_enforced: bool,
    /// `code_exchange_redirect_uri_compare`: the exchange's `redirect_uri`
    /// must equal the one given at authorization. Legacy default: off.
    /// Default here: on (RFC 6749 4.1.3).
    pub compare_exchange_redirect_uri: bool,
    /// `oauth_fragment_rejection`: redirect URIs with a fragment are refused.
    /// Legacy default: off. Default here: on; an OAuth app keeps the legacy
    /// behaviour only through its explicit `fragment_exempt` setting.
    pub reject_fragments: bool,
    /// `oauth_refresh_token_error_reason`: add `error_reason` to
    /// `bad_refresh_token`. Legacy default: off.
    pub refresh_token_error_reason: bool,
}

impl Default for OAuthPolicy {
    fn default() -> Self {
        Self {
            pkce_enforced: true,
            compare_exchange_redirect_uri: true,
            reject_fragments: true,
            refresh_token_error_reason: false,
        }
    }
}

/// Deployment settings.
#[derive(Clone, Debug)]
pub struct OAuthConfig {
    /// `GitVault.url`, such as `https://gitvault.com`.
    pub web_base: String,
    /// `GitVault.developer_help_url`, such as `https://docs.gitvault.com`.
    pub developer_help_url: String,
    /// `contact_url`.
    pub contact_url: String,
    pub policy: OAuthPolicy,
}

impl OAuthConfig {
    /// `https://gitvault.com/login/oauth/success`, always an accepted
    /// redirect URI (`oauth_util.rb:120`).
    pub fn success_url(&self) -> String {
        format!("{}/login/oauth/success", self.web_base)
    }

    /// `DeviceAuthorizationRequest.verification_uri`.
    pub fn verification_uri(&self) -> String {
        format!("{}/login/device", self.web_base)
    }

    fn help(&self, path: &str) -> String {
        format!("{}{}", self.developer_help_url, path)
    }

    pub fn bad_verification_code_uri(&self) -> String {
        self.help("/apps/managing-oauth-apps/troubleshooting-oauth-app-access-token-request-errors/#bad-verification-code")
    }
    pub fn device_flow_error_codes_uri(&self) -> String {
        self.help("/developers/apps/authorizing-oauth-apps#error-codes-for-the-device-flow")
    }
    pub fn incorrect_client_credentials_uri(&self) -> String {
        self.help("/apps/managing-oauth-apps/troubleshooting-oauth-app-access-token-request-errors/#incorrect-client-credentials")
    }
    pub fn redirect_uri_mismatch_uri(&self) -> String {
        self.help("/apps/managing-oauth-apps/troubleshooting-authorization-request-errors/#redirect-uri-mismatch2")
    }
    pub fn redirect_urls_uri(&self) -> String {
        self.help("/apps/building-oauth-apps/authorization-options-for-oauth-apps/#redirect-urls")
    }
    pub fn pkce_error_uri(&self) -> String {
        self.help("/apps/creating-gitvault-apps/authenticating-with-a-gitvault-app/generating-a-user-access-token-for-a-gitvault-app")
    }
}

/// A value in a token endpoint body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Field {
    S(String),
    N(i64),
    Null,
}

/// An ordered token endpoint body (keys in legacy insertion order; the form
/// encoding sorts them, as `Hash#to_query` does).
pub type Body = Vec<(&'static str, Field)>;

/// The result of the token and device-code endpoints.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TokenOutcome {
    /// A body with its status.
    Body { status: u16, body: Body },
    /// `render_404` (unknown or spammy client, or the token exchange grant
    /// with `entra_token_exchange_endpoint` off).
    NotFound,
    /// The shared hourly limit per IP and application (legacy HTML 429).
    RateLimited,
}

/// An RFC 6749 error body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OAuthError {
    pub error: &'static str,
    pub description: String,
    pub uri: Option<String>,
    pub reason: Option<&'static str>,
}

impl OAuthError {
    fn new(error: &'static str, description: impl Into<String>, uri: Option<String>) -> Self {
        Self { error, description: description.into(), uri, reason: None }
    }

    pub fn body(&self) -> Body {
        let mut b = vec![("error", Field::S(self.error.into())), ("error_description", Field::S(self.description.clone()))];
        if let Some(u) = &self.uri {
            b.push(("error_uri", Field::S(u.clone())));
        }
        if let Some(r) = self.reason {
            b.push(("error_reason", Field::S(r.into())));
        }
        b
    }

    /// `:bad_request` only for `invalid_grant` (access_tokens_controller.rb:110-113).
    pub fn status(&self) -> u16 {
        if self.error == "invalid_grant" {
            400
        } else {
            200
        }
    }
}

/// Parameters of `POST /login/oauth/access_token` (query and body merged,
/// client credentials already taken from Basic auth when absent).
/// `Option` distinguishes an absent key from an empty value
/// (`params.has_key?`).
#[derive(Clone, Default, PartialEq, Eq)]
pub struct TokenParams {
    pub grant_type: Option<String>,
    pub client_id: Option<String>,
    pub client_secret: Option<String>,
    pub code: Option<String>,
    pub redirect_uri: Option<String>,
    pub code_verifier: Option<String>,
    pub refresh_token: Option<String>,
    pub device_code: Option<String>,
    /// `subject_token` / `subject_token_type` present (token exchange).
    pub subject_token_present: bool,
}

impl std::fmt::Debug for TokenParams {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let r = |o: &Option<String>| o.as_ref().map(|_| "[REDACTED]");
        f.debug_struct("TokenParams")
            .field("grant_type", &self.grant_type)
            .field("client_id", &self.client_id)
            .field("client_secret", &r(&self.client_secret))
            .field("code", &r(&self.code))
            .field("redirect_uri", &self.redirect_uri)
            .field("code_verifier", &r(&self.code_verifier))
            .field("refresh_token", &r(&self.refresh_token))
            .field("device_code", &r(&self.device_code))
            .finish()
    }
}

/// `GET/POST /login/oauth/authorize` parameters.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AuthorizeParams {
    pub client_id: Option<String>,
    pub redirect_uri: Option<String>,
    /// `None` when the key is absent (the existing authorization's scopes
    /// are then reused by the already-authorized shortcut).
    pub scope: Option<String>,
    pub state: Option<String>,
    pub code_challenge: Option<String>,
    pub code_challenge_method: Option<String>,
    pub login: Option<String>,
    pub prompt: Option<String>,
    /// POST: `1` or `Approve` approves.
    pub authorize: Option<String>,
    /// POST: the consent form saw a `redirect_uri` parameter.
    pub redirect_uri_specified: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuthorizeMethod {
    /// `request_access`: show consent or take a shortcut.
    Get,
    /// `authorize`: the consent form's answer.
    Post,
}

/// What to show on the consent page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Consent {
    pub client_id: String,
    pub app_name: String,
    pub github_app: bool,
    /// Requested scopes after normalization (lifecycle scopes only for
    /// GitVault Apps).
    pub scopes: Vec<String>,
    /// Scopes already granted, if the user authorized this client before.
    pub authorized_scopes: Option<Vec<String>>,
    pub redirect_uri: String,
    pub redirect_uri_specified: bool,
    pub state: Option<String>,
    pub rate_limited: bool,
    /// The app's homepage, for the consent page.
    pub app_url: String,
    /// The app owner's login (`{app} by {owner}`), when known.
    pub owner_login: Option<String>,
    /// The signed-in user's login (`wants to access your {login} account`).
    pub user_login: Option<String>,
}

/// The decision for an authorize request. The HTML is not rendered here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AuthorizeDecision {
    /// `authorization_required`: redirect to the login page.
    LoginRequired,
    /// `render_404`.
    NotFound,
    /// `head :forbidden` (a non-GET to `request_access`) or the 403 plain
    /// text for a GitVault App without a callback URL.
    Forbidden(&'static str),
    /// `render "oauth/invalid_redirect_uri"` (status 200 in legacy).
    InvalidRedirectUri { fragment: bool },
    /// The PKCE 400 plain text.
    BadRequest(&'static str),
    /// Redirect to the client with a code or an error.
    Redirect { location: String, code_issued: bool },
    /// Show the consent page.
    Consent(Consent),
}

/// GitVault App callback URL missing (oauth_controller.rb:500).
pub const NO_CALLBACK_URL_MESSAGE: &str = "This GitVault App must be configured with a callback URL";

/// The device user's view of a user code (`verify_user_code`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeviceCheck {
    NotFound,
    Expired,
    /// Already approved by this user.
    Success,
    /// Ready for consent.
    Pending { client_id: String, app_name: String, scopes: Vec<String> },
}

/// Why `POST /applications/{client_id}/token/scoped` failed in the domain.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ScopedTokenError {
    /// `invalid_token_error` (401).
    InvalidToken,
    /// `token_creation_failure_error` (500).
    TokenCreationFailure,
}

impl ScopedTokenError {
    pub fn description(&self) -> &'static str {
        match self {
            ScopedTokenError::InvalidToken => "A scoped token cannot create another scoped token.",
            ScopedTokenError::TokenCreationFailure => "We failed to grant the token access to the resource(s) requested.",
        }
    }
}

/// A token minted by a redemption: plaintexts are shown once.
pub struct Minted {
    pub access: OAuthAccess,
    pub token: String,
    pub refresh: Option<(String, RefreshTokenRecord)>,
}

impl std::fmt::Debug for Minted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Minted").field("access", &self.access.id).field("token", &"[REDACTED]").finish()
    }
}

pub struct OAuthService<S, T, L, U, C> {
    pub store: S,
    pub tokens: T,
    pub limits: L,
    pub users: U,
    pub clock: C,
    pub config: OAuthConfig,
}

/// `OauthAccessTokenRateLimiting::ALLOW_ACCESS_TOKEN_REQUESTS_PER_HOUR`.
pub const ACCESS_TOKEN_REQUESTS_PER_HOUR: u64 = 2000;
/// `authorize_rate_limited?` `max_tries: 10, ttl: 1.hour`.
pub const AUTHORIZE_MAX_TRIES: u64 = 10;

fn present(o: &Option<String>) -> Option<&str> {
    o.as_deref().filter(|s| !s.trim().is_empty())
}

impl<S, T, L, U, C> OAuthService<S, T, L, U, C>
where
    S: OAuthStore,
    T: TokenStore,
    L: RateLimits,
    U: Users,
    C: Clock,
{
    pub fn now(&self) -> u64 {
        self.clock.now()
    }

    /// `validated_application_for_client_id` + `find_application!` +
    /// `reject_applications_owned_by_spammy!`.
    pub fn find_client(&self, client_id: Option<&str>) -> Result<Option<OAuthClient>, StorageError> {
        let Some(id) = client_id.filter(|c| crate::client::is_client_id(c)) else { return Ok(None) };
        Ok(self.store.client_by_client_id(id)?.filter(|c| !c.spammy))
    }

    fn redirect_ctx<'a>(&self, client: &'a OAuthClient, success: &'a str) -> RedirectContext<'a> {
        RedirectContext {
            callback_urls: &client.callback_urls,
            success_url: success,
            reject_fragments: self.config.policy.reject_fragments && (client.is_github_app() || !client.fragment_exempt),
        }
    }

    // ----- grants -------------------------------------------------------

    /// `OauthAccessTokens.domain.grant`: a new access with a code, and the
    /// authorization created or widened. Returns the plaintext code.
    #[allow(clippy::too_many_arguments)]
    pub fn grant(
        &self,
        client: &OAuthClient,
        user_id: u64,
        scope: &[String],
        requested: &[String],
        redirect_uri: Option<String>,
        code_challenge: Option<String>,
        with_code: bool,
    ) -> Result<(Option<String>, OAuthAccess), StorageError> {
        let now = self.now();
        let github = client.is_github_app();
        let scopes = scopes::for_access(github, scope);
        let requested_scopes = scopes::for_access(github, requested);
        let authorization = match self.store.authorization_for(user_id, client.client)? {
            Some(mut a) => {
                // add_scopes: union, normalized.
                let mut all = a.scopes.clone();
                all.extend(scopes.iter().cloned());
                let merged = scopes::normalize_all(&all.join(","));
                if merged != a.scopes {
                    a.scopes = merged;
                    a.updated_at = now;
                    self.store.save_authorization(a.clone())?;
                }
                a
            }
            None => {
                let a = OAuthAuthorization {
                    id: self.store.next_id(),
                    client: client.client,
                    user_id,
                    scopes: scopes.clone(),
                    created_at: now,
                    updated_at: now,
                };
                self.store.save_authorization(a.clone())?;
                a
            }
        };
        let code = with_code.then(model::generate_code);
        let access = OAuthAccess {
            id: self.store.next_id(),
            client: client.client,
            user_id,
            authorization_id: authorization.id,
            scopes,
            requested_scopes,
            code_hash: code.as_deref().map(model::hash),
            requested_redirect_uri: redirect_uri,
            code_challenge,
            hashed_token: None,
            token_last_eight: None,
            expires_at: None,
            installation_id: None,
            via_device: false,
            created_at: now,
            updated_at: now,
        };
        self.store.insert_access(access.clone())?;
        Ok((code, access))
    }

    /// Writes a new token for an access: the access row and the
    /// authentication token store (old token revoked first).
    fn set_token(&self, client: &OAuthClient, mut access: OAuthAccess, expires_at: Option<Option<u64>>) -> Result<(String, OAuthAccess), StorageError> {
        let now = self.now();
        let new = gitvault_auth::format::generate_oauth(model::token_kind(client.is_github_app()));
        if let Some(old) = access.hashed_token.take() {
            self.tokens.revoke_by_hash(&old, now).map_err(token_store_err)?;
        }
        access.code_hash = None;
        access.hashed_token = Some(new.hashed.clone());
        access.token_last_eight = Some(new.last_eight.clone());
        if let Some(e) = expires_at {
            if access.refreshable(client.user_token_expiration_enabled) {
                access.expires_at = e;
            }
        }
        access.updated_at = now;
        self.store.update_access(access.clone())?;
        self.tokens
            .insert(StoredToken {
                id: access.id,
                actor_id: access.user_id,
                kind: new.kind,
                hashed_token: new.hashed.clone(),
                token_last_eight: new.last_eight.clone(),
                access: TokenAccess::Scopes(access.scopes.clone()),
                expires_at: access.expires_at,
                accessed_at: None,
                created_at: access.created_at,
                app_token_expiration_enabled: client.user_token_expiration_enabled,
            })
            .map_err(token_store_err)?;
        Ok((new.raw, access))
    }

    /// `OauthAccess#redeem`: clears the code and issues a token; refreshable
    /// accesses get an 8-hour token and a new refresh token.
    pub fn redeem(&self, client: &OAuthClient, access: OAuthAccess) -> Result<Minted, StorageError> {
        let now = self.now();
        if access.refreshable(client.user_token_expiration_enabled) {
            let (plain, hashed) = model::generate_refresh_token();
            let record = RefreshTokenRecord {
                id: self.store.next_id(),
                access_id: access.id,
                hashed_token: hashed,
                expires_at: now + model::REFRESH_TOKEN_EXPIRY_SECS,
            };
            self.store.put_refresh(record.clone())?;
            let (token, access) = self.set_token(client, access, Some(Some(now + model::USER_TOKEN_EXPIRY_SECS)))?;
            Ok(Minted { access, token, refresh: Some((plain, record)) })
        } else {
            let (token, access) = self.set_token(client, access, None)?;
            Ok(Minted { access, token, refresh: None })
        }
    }

    /// Destroys an access and its token (`destroy_with_explanation`).
    pub fn destroy_access(&self, access: &OAuthAccess) -> Result<(), StorageError> {
        if let Some(h) = &access.hashed_token {
            self.tokens.revoke_by_hash(h, self.now()).map_err(token_store_err)?;
        }
        self.store.delete_refresh_for_access(access.id)?;
        self.store.delete_access(access.id)
    }

    /// Destroys an authorization and every access under it.
    pub fn destroy_authorization(&self, authorization_id: u64) -> Result<(), StorageError> {
        for a in self.store.accesses_for_authorization(authorization_id)? {
            self.destroy_access(&a)?;
        }
        self.store.delete_authorization(authorization_id)
    }

    /// Destroys every authorization of a user, with their accesses and
    /// refresh tokens (password reset).
    ///
    /// # Parameters:
    /// - `user_id`: the user.
    ///
    /// # Returns
    /// How many authorizations were destroyed.
    ///
    /// # Errors
    /// When the store cannot list or delete them.
    pub fn destroy_user_authorizations(&self, user_id: u64) -> Result<u64, StorageError> {
        let all = self.store.authorizations_for_user(user_id)?;
        for a in &all {
            self.destroy_authorization(a.id)?;
        }
        Ok(all.len() as u64)
    }

    // ----- authorize ----------------------------------------------------

    /// `request_access` (GET) and `authorize` (POST) with their before
    /// actions, in legacy order.
    pub fn authorize(&self, p: &AuthorizeParams, user: Option<u64>, method: AuthorizeMethod) -> Result<AuthorizeDecision, StorageError> {
        let Some(user_id) = user else { return Ok(AuthorizeDecision::LoginRequired) };
        let Some(client) = self.find_client(p.client_id.as_deref())? else { return Ok(AuthorizeDecision::NotFound) };
        if client.is_github_app() && !client.can_send_callback_requests() {
            return Ok(AuthorizeDecision::Forbidden(NO_CALLBACK_URL_MESSAGE));
        }
        let mut requested = scopes::requested(p.scope.as_deref());
        if client.is_github_app() {
            requested = scopes::lifecycle_only(&requested);
        }
        if client.suspended {
            let docs = if client.is_github_app() {
                "/apps/using-gitvault-apps/authorizing-gitvault-apps"
            } else {
                "/apps/managing-oauth-apps/troubleshooting-authorization-request-errors/#application-suspended"
            };
            return Ok(self.redirect_error(
                &client,
                "application_suspended",
                format!("Your application has been suspended. Please visit {}.", self.config.contact_url),
                self.config.help(docs),
                p.state.clone(),
            ));
        }
        // validate_redirect_uri
        let should_normalize = redirect::should_normalize(&client.callback_urls);
        let raw = present(&p.redirect_uri).map(str::to_owned).or_else(|| client.callback_url().map(str::to_owned));
        let Some(raw) = raw else { return Ok(AuthorizeDecision::InvalidRedirectUri { fragment: false }) };
        let redirect_uri = if should_normalize {
            match uri::normalize_str(&raw) {
                Ok(n) => n,
                Err(_) => return Ok(AuthorizeDecision::InvalidRedirectUri { fragment: false }),
            }
        } else {
            raw
        };
        // reject_invalid_redirect_uri
        let success = self.config.success_url();
        let ctx = self.redirect_ctx(&client, &success);
        if ctx.reject_fragments && redirect_uri != success {
            let frag = uri::Uri::parse(&redirect_uri)
                .map(|u| u.fragment.as_deref().is_some_and(|f| !f.is_empty()) || uri::unescape(&u.path).contains('#'))
                .unwrap_or(false);
            if frag {
                return Ok(AuthorizeDecision::InvalidRedirectUri { fragment: true });
            }
        }
        if !redirect::valid_redirect_uri(ctx, &redirect_uri) {
            return Ok(AuthorizeDecision::InvalidRedirectUri { fragment: false });
        }
        // validate_pkce_challenge
        if !pkce::challenge_request_ok(p.code_challenge.as_deref(), p.code_challenge_method.as_deref())
            && self.config.policy.pkce_enforced
        {
            return Ok(AuthorizeDecision::BadRequest(pkce::CHALLENGE_ERROR));
        }
        let challenge = pkce::challenge_to_store(p.code_challenge.as_deref());

        match method {
            AuthorizeMethod::Get => self.request_access(p, user_id, &client, requested, redirect_uri, challenge),
            AuthorizeMethod::Post => self.approve(p, user_id, &client, requested, redirect_uri, challenge),
        }
    }

    fn request_access(
        &self,
        p: &AuthorizeParams,
        user_id: u64,
        client: &OAuthClient,
        requested: Vec<String>,
        redirect_uri: String,
        challenge: Option<String>,
    ) -> Result<AuthorizeDecision, StorageError> {
        // Apps::Privileged :can_auto_approve_oauth_authorization.
        // A code issued without the consent form still remembers the
        // redirect URI it was requested with, so the exchange comparison
        // (`compare_exchange_redirect_uri`) runs for it as for an approved
        // one.
        let stored_redirect = p.redirect_uri.as_ref().map(|_| redirect_uri.clone());
        if client.auto_approve {
            let s = if client.is_github_app() { Vec::new() } else { client.registered_scopes.clone() };
            let (code, _) = self.grant(client, user_id, &s, &s, stored_redirect, challenge, true)?;
            return Ok(self.redirect_code(&redirect_uri, code, p.state.clone()));
        }
        let authorization = self.store.authorization_for(user_id, client.client)?;
        if p.prompt.as_deref() != Some("consent") {
            let less_permissive = match &authorization {
                None => false,
                // `upgradedable_without_user_permission?`: integration
                // versions are not modelled; an existing GitVault App
                // authorization is treated as current.
                Some(_) if client.is_github_app() => true,
                Some(a) => scopes::safely_less_permissive(&a.scopes, &requested),
            };
            if less_permissive
                && !self.limits.increment(&self.authorize_key(user_id, client), AUTHORIZE_MAX_TRIES, 3600, self.now())
                && p.login.as_deref().is_none_or(|l| self.users.login(user_id).as_deref() == Some(l))
            {
                let a = authorization.as_ref().expect("less_permissive implies an authorization");
                let scope = if p.scope.is_some() { requested.clone() } else { a.scopes.clone() };
                let req = p.scope.as_deref().map(scopes::normalize_all).unwrap_or_default();
                let (code, _) = self.grant(client, user_id, &scope, &req, stored_redirect, challenge, true)?;
                return Ok(self.redirect_code(&redirect_uri, code, p.state.clone()));
            }
        }
        Ok(AuthorizeDecision::Consent(Consent {
            client_id: client.client_id.clone(),
            app_name: client.name.clone(),
            github_app: client.is_github_app(),
            scopes: requested,
            authorized_scopes: authorization.map(|a| a.scopes),
            redirect_uri,
            redirect_uri_specified: p.redirect_uri.is_some(),
            state: p.state.clone(),
            rate_limited: self.limits.at_limit(&self.authorize_key(user_id, client), AUTHORIZE_MAX_TRIES, self.now()),
            app_url: client.url.clone(),
            owner_login: self.users.login(client.owner_id),
            user_login: self.users.login(user_id),
        }))
    }

    fn approve(
        &self,
        p: &AuthorizeParams,
        user_id: u64,
        client: &OAuthClient,
        requested: Vec<String>,
        redirect_uri: String,
        challenge: Option<String>,
    ) -> Result<AuthorizeDecision, StorageError> {
        if matches!(p.authorize.as_deref(), Some("1") | Some("Approve")) {
            let req = p.scope.as_deref().map(scopes::normalize_all).unwrap_or_default();
            let stored_redirect = if p.redirect_uri_specified { p.redirect_uri.clone() } else { None };
            let (code, _) = self.grant(client, user_id, &requested, &req, stored_redirect, challenge, true)?;
            self.limits.clear(&self.authorize_key(user_id, client));
            Ok(self.redirect_code(&redirect_uri, code, p.state.clone()))
        } else {
            Ok(self.redirect_error(
                client,
                "access_denied",
                "The user has denied your application access.".into(),
                self.config.help("/apps/managing-oauth-apps/troubleshooting-authorization-request-errors/#access-denied"),
                p.state.clone(),
            ))
        }
    }

    fn authorize_key(&self, user_id: u64, client: &OAuthClient) -> String {
        format!("oauth:authorize:{user_id}:{}", client.client_id)
    }

    fn redirect_code(&self, redirect_uri: &str, code: Option<String>, state: Option<String>) -> AuthorizeDecision {
        AuthorizeDecision::Redirect {
            location: redirect::redirect_url(redirect_uri, &[("code", code), ("state", state)]),
            code_issued: true,
        }
    }

    /// `redirect_back_with_error`: always to the app's callback URL.
    fn redirect_error(&self, client: &OAuthClient, error: &str, description: String, uri: String, state: Option<String>) -> AuthorizeDecision {
        AuthorizeDecision::Redirect {
            location: redirect::redirect_url(
                client.callback_url().unwrap_or(""),
                &[("error", Some(error.into())), ("error_description", Some(description)), ("error_uri", Some(uri)), ("state", state)],
            ),
            code_issued: false,
        }
    }

    // ----- token endpoint -----------------------------------------------

    /// `Oauth::AccessTokensController#create` for the non-exchange grants.
    pub fn exchange(&self, p: &TokenParams, ip: &str) -> Result<TokenOutcome, StorageError> {
        // token_exchange_params?: the exchange endpoint is behind a flag
        // that is off; the request gets 404.
        let exchange = match present(&p.grant_type) {
            Some(g) => g == model::TOKEN_EXCHANGE_GRANT_TYPE,
            None => p.subject_token_present,
        };
        if exchange {
            return Ok(TokenOutcome::NotFound);
        }
        let now = self.now();
        if p.grant_type.as_deref() == Some(model::DEVICE_GRANT_TYPE) {
            let key = format!(
                "device_auth_token_request:{}",
                model::hash(&format!("{}:{}", p.client_id.as_deref().unwrap_or(""), p.device_code.as_deref().unwrap_or("")))
            );
            let (at_limit, interval) = self.limits.backoff_check(&key, model::DEVICE_INTERVAL_SECS, now);
            if at_limit {
                let mut body = OAuthError::new(
                    "slow_down",
                    "Too many requests have been made in the same timeframe.",
                    Some(self.config.developer_help_url.clone()),
                )
                .body();
                body.push(("interval", Field::N(interval as i64)));
                return Ok(TokenOutcome::Body { status: 200, body });
            }
        }
        let Some(client) = self.find_client(p.client_id.as_deref())? else { return Ok(TokenOutcome::NotFound) };
        let kind = match client.client.kind {
            ClientKind::OAuthApp => 'O',
            ClientKind::GitVaultApp => 'I',
        };
        let key = format!("oauth_controller.access_token:{ip}:{kind}:{}", client.client.id);
        if self.limits.increment(&key, ACCESS_TOKEN_REQUESTS_PER_HOUR, 3600, now) {
            return Ok(TokenOutcome::RateLimited);
        }
        Ok(match self.process(&client, p)? {
            Ok(body) => TokenOutcome::Body { status: 200, body },
            Err(e) => TokenOutcome::Body { status: e.status(), body: e.body() },
        })
    }

    /// `OauthAccessTokenRequest#process`.
    fn process(&self, client: &OAuthClient, p: &TokenParams) -> Result<Result<Body, OAuthError>, StorageError> {
        let now = self.now();
        let grant = p.grant_type.as_deref();
        let mut refresh: Option<RefreshTokenRecord> = None;
        let (access, mut error) = if grant == Some(model::DEVICE_GRANT_TYPE) {
            self.device_lookup(client, p)?
        } else if grant == Some(model::REFRESH_GRANT_TYPE) {
            let (a, r, e) = self.refresh_lookup(client, p)?;
            refresh = r;
            (a, e)
        } else {
            self.code_lookup(client, p)?
        };

        if let Some(a) = &access {
            if let Some(requested) = &a.requested_redirect_uri {
                if self.config.policy.compare_exchange_redirect_uri {
                    let given = match &p.redirect_uri {
                        Some(r) if redirect::should_normalize(&client.callback_urls) => uri::normalize_str(r).ok(),
                        other => other.clone(),
                    };
                    if given.as_deref() != Some(requested.as_str()) {
                        error = Some(OAuthError::new(
                            "redirect_uri_mismatch",
                            "The redirect_uri MUST match the callback URL provided during authorization.",
                            Some(self.config.redirect_uri_mismatch_uri()),
                        ));
                    }
                }
            }
        }
        if let Some(e) = error {
            return Ok(Err(e));
        }

        if let Some(r) = refresh {
            let access = access.expect("a refresh token has an access");
            let (plain, hashed) = model::generate_refresh_token();
            let new_exp = now + model::REFRESH_TOKEN_EXPIRY_SECS;
            if !self.store.rotate_refresh(r.id, &r.hashed_token, &hashed, new_exp)? {
                return Ok(Err(self.bad_refresh_token(Some("already_redeemed"))));
            }
            let (token, access) = self.set_token(client, access, Some(Some(now + model::USER_TOKEN_EXPIRY_SECS)))?;
            return Ok(Ok(vec![
                ("access_token", Field::S(token)),
                ("expires_in", Field::N(model::USER_TOKEN_EXPIRY_SECS as i64)),
                ("refresh_token", Field::S(plain)),
                ("refresh_token_expires_in", Field::N(new_exp as i64 - now as i64)),
                ("scope", Field::S(access.scope_string())),
                ("token_type", Field::S("bearer".into())),
            ]));
        }

        // grant_repository_scoped_installation_on(nil) → bad_verification_code.
        let Some(access) = access else { return Ok(Err(self.bad_verification_code())) };
        let minted = self.redeem(client, access)?;
        let mut body = vec![("access_token", Field::S(minted.token))];
        if minted.access.refreshable(client.user_token_expiration_enabled) {
            body.push(("expires_in", Field::N(model::USER_TOKEN_EXPIRY_SECS as i64)));
            if let Some((plain, rec)) = minted.refresh {
                body.push(("refresh_token", Field::S(plain)));
                body.push(("refresh_token_expires_in", Field::N(rec.expires_at as i64 - now as i64)));
            }
        }
        body.push(("token_type", Field::S("bearer".into())));
        body.push(("scope", Field::S(minted.access.scope_string())));
        Ok(Ok(body))
    }

    fn bad_verification_code(&self) -> OAuthError {
        OAuthError::new("bad_verification_code", "The code passed is incorrect or expired.", Some(self.config.bad_verification_code_uri()))
    }

    fn incorrect_client_credentials(&self) -> OAuthError {
        OAuthError::new(
            "incorrect_client_credentials",
            "The client_id and/or client_secret passed are incorrect.",
            Some(self.config.incorrect_client_credentials_uri()),
        )
    }

    fn bad_refresh_token(&self, reason: Option<&'static str>) -> OAuthError {
        let mut e = OAuthError::new(
            "bad_refresh_token",
            "The refresh token passed is incorrect or expired.",
            Some(self.config.bad_verification_code_uri()),
        );
        if self.config.policy.refresh_token_error_reason {
            e.reason = reason;
        }
        e
    }

    fn secret_ok(&self, client: &OAuthClient, secret: Option<&str>) -> Result<bool, StorageError> {
        match client.match_secret(secret) {
            Some(id) => {
                let mut c = client.clone();
                let before = c.secrets.clone();
                c.touch_secret(id, self.now());
                if c.secrets != before {
                    self.store.save_client(c)?;
                }
                Ok(true)
            }
            None => Ok(false),
        }
    }

    /// `oauth_flow_access_lookup`.
    fn code_lookup(&self, client: &OAuthClient, p: &TokenParams) -> Result<(Option<OAuthAccess>, Option<OAuthError>), StorageError> {
        // get_redirect_uri
        let redirect_uri = match present(&p.redirect_uri) {
            None => client.callback_url().map(str::to_owned),
            Some(r) if redirect::should_normalize(&client.callback_urls) => match uri::normalize_str(r) {
                Ok(n) => Some(n),
                Err(_) => {
                    return Ok((
                        None,
                        Some(OAuthError::new("redirect_uri_invalid", "The redirect_uri MUST be a valid URL.", Some(self.config.redirect_urls_uri()))),
                    ))
                }
            },
            Some(r) => Some(r.to_owned()),
        };
        // The client authenticates before its code is looked at: a request
        // without the right secret cannot burn a code it intercepted.
        let secret_ok = self.secret_ok(client, p.client_secret.as_deref())?;
        // access_for_code: cleared on lookup, whatever happens next.
        let access = match present(&p.code) {
            Some(code) if secret_ok => self
                .store
                .take_code(client.client, &model::hash(code))?
                .filter(|a| !a.code_expired(self.now())),
            _ => None,
        };
        let success = self.config.success_url();
        let error = if !secret_ok {
            Some(self.incorrect_client_credentials())
        } else if !redirect_uri.as_deref().is_some_and(|r| redirect::valid_redirect_uri(self.redirect_ctx(client, &success), r)) {
            Some(OAuthError::new(
                "redirect_uri_mismatch",
                "The redirect_uri MUST match the registered callback URL for this application.",
                Some(self.config.redirect_uri_mismatch_uri()),
            ))
        } else if access.is_none() && p.refresh_token.is_none() {
            Some(self.bad_verification_code())
        } else if p.refresh_token.is_some() {
            Some(OAuthError::new(
                "unsupported_grant_type",
                "You must specify grant_type of refresh_token when using a refresh_token.",
                Some(self.config.bad_verification_code_uri()),
            ))
        } else {
            let a = access.as_ref().expect("checked above");
            match &a.code_challenge {
                Some(ch) if self.config.policy.pkce_enforced => pkce::verify(ch, p.code_verifier.as_deref())
                    .err()
                    .map(|e| OAuthError::new("invalid_grant", e.description(), Some(self.config.pkce_error_uri()))),
                _ => None,
            }
        };
        Ok((access, error))
    }

    /// `refresh_token_access_lookup` with `RefreshToken.for_plaintext_token`.
    #[allow(clippy::type_complexity)]
    fn refresh_lookup(
        &self,
        client: &OAuthClient,
        p: &TokenParams,
    ) -> Result<(Option<OAuthAccess>, Option<RefreshTokenRecord>, Option<OAuthError>), StorageError> {
        let now = self.now();
        let mut reason = None;
        let mut found: Option<(RefreshTokenRecord, OAuthAccess)> = None;
        match p.refresh_token.as_deref().filter(|t| !t.is_empty()) {
            None => reason = Some("no_token"),
            Some(t) if model::refresh_token_new_format(t) && !model::refresh_token_valid_checksum(t) => {
                reason = Some("invalid_checksum")
            }
            Some(t) => match self.store.refresh_by_hash(&model::hash(t))? {
                None => reason = Some("not_found"),
                Some(r) if r.expired(now) => reason = Some("expired"),
                Some(r) => match self.store.access(r.access_id)? {
                    Some(a) if a.client == client.client => found = Some((r, a)),
                    _ => reason = Some("mismatched_application"),
                },
            },
        }
        let device_access = match &found {
            Some((_, a)) => a.via_device,
            None => false,
        };
        let secret_ok = self.secret_ok(client, p.client_secret.as_deref())?;
        let error = if !secret_ok && !device_access {
            Some(self.incorrect_client_credentials())
        } else if found.is_none() && p.refresh_token.is_some() {
            Some(self.bad_refresh_token(reason))
        } else {
            None
        };
        Ok(match found {
            Some((r, a)) => (Some(a), Some(r), error),
            None => (None, None, error),
        })
    }

    /// `device_access_lookup`.
    fn device_lookup(&self, client: &OAuthClient, p: &TokenParams) -> Result<(Option<OAuthAccess>, Option<OAuthError>), StorageError> {
        let now = self.now();
        let uri = Some(self.config.device_flow_error_codes_uri());
        let grant = self.store.device_grant_by_hash(client.client, &model::hash(p.device_code.as_deref().unwrap_or("")))?;
        let error = if !client.device_flow_enabled {
            Some(OAuthError::new("device_flow_disabled", "This application has not enabled authorization via the device flow.", uri))
        } else {
            match &grant {
                None => Some(OAuthError::new("incorrect_device_code", "The device_code provided is not valid.", uri)),
                Some(g) if g.access_denied => Some(OAuthError::new("access_denied", "The authorization request was denied.", uri)),
                Some(g) if g.expired(now) => Some(OAuthError::new("expired_token", "This 'device_code' has expired.", uri)),
                Some(g) if !g.claimed() => {
                    Some(OAuthError::new("authorization_pending", "The authorization request is still pending.", uri))
                }
                Some(_) => None,
            }
        };
        let access = match grant.and_then(|g| g.access_id) {
            Some(id) => self.store.access(id)?,
            None => None,
        };
        Ok((access, error))
    }

    // ----- device flow --------------------------------------------------

    /// `POST /login/device/code` (`DeviceAuthorizationRequest#process`).
    pub fn device_code(&self, client_id: Option<&str>, scope: Option<&str>, ip: &str) -> Result<TokenOutcome, StorageError> {
        let Some(client) = self.find_client(client_id)? else { return Ok(TokenOutcome::NotFound) };
        let err = |e: OAuthError| Ok(TokenOutcome::Body { status: 400, body: e.body() });
        if client.suspended {
            let uri = if client.is_github_app() {
                "/apps/using-gitvault-apps/authorizing-gitvault-apps"
            } else {
                "/apps/managing-oauth-apps/troubleshooting-authorization-request-errors/#application-suspended"
            };
            return err(OAuthError::new(
                "application_suspended",
                format!("Your application has been suspended. Please visit {}.", self.config.contact_url),
                Some(self.config.help(uri)),
            ));
        }
        if let (Some(s), false) = (scope, client.is_github_app()) {
            let invalid = scopes::device_invalid(s);
            if !invalid.is_empty() {
                return err(OAuthError::new(
                    "invalid_scope",
                    format!("The scopes requested are invalid: {}.", scopes::to_sentence(&invalid)),
                    Some(self.config.developer_help_url.clone()),
                ));
            }
        }
        if !client.device_flow_enabled {
            return err(OAuthError::new(
                "device_flow_disabled",
                "Device Flow must be explicitly enabled for this App",
                Some(self.config.developer_help_url.clone()),
            ));
        }
        let now = self.now();
        let device_code = model::generate_device_code();
        let mut grant = DeviceGrant {
            id: self.store.next_id(),
            client: client.client,
            hashed_device_code: model::hash(&device_code),
            device_code_last_eight: gitvault_auth::format::last_eight(&device_code),
            user_code: None,
            scopes: scopes::device(scope, client.is_github_app()),
            ip: ip.chars().take(40).collect(),
            expires_at: now + model::DEVICE_EXPIRY_SECS,
            access_id: None,
            access_denied: false,
            created_at: now,
        };
        // A user code collision is a validation failure in legacy
        // (`request_failed`); retry a few times first.
        let mut inserted = false;
        for _ in 0..5 {
            grant.user_code = Some(model::generate_user_code());
            match self.store.insert_device_grant(grant.clone()) {
                Ok(()) => {
                    inserted = true;
                    break;
                }
                Err(StorageError::Conflict { .. }) => continue,
                Err(e) => return Err(e),
            }
        }
        if !inserted {
            return Ok(TokenOutcome::Body {
                status: 400,
                body: vec![
                    ("error", Field::S("request_failed".into())),
                    ("error_description", Field::S("The request failed to be processed, please try again".into())),
                ],
            });
        }
        Ok(TokenOutcome::Body {
            status: 200,
            body: vec![
                ("device_code", Field::S(device_code)),
                ("user_code", Field::S(grant.user_code.clone().unwrap_or_default())),
                ("verification_uri", Field::S(self.config.verification_uri())),
                ("expires_in", Field::N(grant.expires_in(now))),
                ("interval", Field::N(model::DEVICE_INTERVAL_SECS as i64)),
            ],
        })
    }

    /// `verify_user_code`. The code is upper-cased as the form does.
    pub fn device_check(&self, user_code: &str, user_id: u64) -> Result<DeviceCheck, StorageError> {
        let code = user_code.to_uppercase();
        let Some(g) = self.store.device_grant_by_user_code(&code)? else { return Ok(DeviceCheck::NotFound) };
        if g.access_denied {
            return Ok(DeviceCheck::NotFound);
        }
        if g.expired(self.now()) {
            return Ok(DeviceCheck::Expired);
        }
        if let Some(id) = g.access_id {
            let same = self.store.access(id)?.is_some_and(|a| a.user_id == user_id);
            return Ok(if same { DeviceCheck::Success } else { DeviceCheck::NotFound });
        }
        let Some(client) = self.store.client(g.client)?.filter(|c| !c.spammy) else { return Ok(DeviceCheck::NotFound) };
        Ok(DeviceCheck::Pending { client_id: client.client_id, app_name: client.name, scopes: g.scopes.unwrap_or_default() })
    }

    /// `DeviceAuthorizationController#authorize`: approve (grant an access
    /// and claim the grant) or deny. Only an unclaimed, pending grant can be
    /// decided; anything else returns its `DeviceCheck`.
    pub fn device_decide(&self, user_code: &str, user_id: u64, approve: bool) -> Result<DeviceCheck, StorageError> {
        let check = self.device_check(user_code, user_id)?;
        if !matches!(check, DeviceCheck::Pending { .. }) {
            return Ok(check);
        }
        let mut g = self.store.device_grant_by_user_code(&user_code.to_uppercase())?.expect("pending grant exists");
        if approve {
            let client = self.store.client(g.client)?.expect("pending grant has a client");
            let s = g.scopes.clone().unwrap_or_default();
            let (_, mut access) = self.grant(&client, user_id, &s, &[], None, None, false)?;
            access.via_device = true;
            self.store.update_access(access.clone())?;
            g.access_id = Some(access.id);
        } else {
            g.access_denied = true;
        }
        g.user_code = None;
        self.store.update_device_grant(g)?;
        Ok(if approve { DeviceCheck::Success } else { DeviceCheck::NotFound })
    }

    // ----- application token API ----------------------------------------

    /// `current_app_from_client_parameters` /
    /// `current_integration_from_client_parameters`: client id and secret
    /// from Basic auth.
    pub fn authenticate_client(&self, client_id: &str, secret: &str) -> Result<Option<OAuthClient>, StorageError> {
        if client_id.trim().is_empty() || secret.trim().is_empty() {
            return Ok(None);
        }
        let Some(client) = self.find_client(Some(client_id))? else { return Ok(None) };
        Ok(self.secret_ok(&client, Some(secret))?.then_some(client))
    }

    /// `find_access_token`: an active token of this client whose user may
    /// authenticate via OAuth.
    pub fn find_active_token(&self, client: &OAuthClient, token: Option<&str>) -> Result<Option<OAuthAccess>, StorageError> {
        let Some(token) = token.filter(|t| !t.is_empty()) else { return Ok(None) };
        let access = self.store.access_by_token_hash(&model::hash(token))?;
        Ok(access.filter(|a| {
            a.client == client.client
                && a.active(client.user_token_expiration_enabled, self.now())
                && self.users.can_authenticate_via_oauth(a.user_id)
        }))
    }

    /// `PATCH /applications/{client_id}/token`: `access.code = nil` and
    /// `reset_token` (no expiry change).
    pub fn reset_token(&self, client: &OAuthClient, access: OAuthAccess) -> Result<(String, OAuthAccess), StorageError> {
        self.set_token(client, access, None)
    }

    /// `grant_scoped_access_from` minus the installation, which the caller
    /// creates (`installation_id`): a new access for the same user, scoped to
    /// the installation, redeemed.
    pub fn scoped_token(
        &self,
        client: &OAuthClient,
        access: &OAuthAccess,
        installation_id: u64,
    ) -> Result<Result<Minted, ScopedTokenError>, StorageError> {
        if access.installation_id.is_some() {
            return Ok(Err(ScopedTokenError::InvalidToken));
        }
        let (_, mut new) = self.grant(client, access.user_id, &[], &[], None, None, false)?;
        new.installation_id = Some(installation_id);
        self.store.update_access(new.clone())?;
        Ok(Ok(self.redeem(client, new)?))
    }
}

fn token_store_err(e: gitvault_auth::StoreError) -> StorageError {
    match e {
        gitvault_auth::StoreError::Unavailable => StorageError::Unavailable,
        gitvault_auth::StoreError::Conflict => StorageError::Conflict { table: "oauth_accesses" },
    }
}
