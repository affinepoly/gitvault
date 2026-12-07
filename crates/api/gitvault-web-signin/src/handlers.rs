//! The endpoints. Each cites its legacy route (`config/routes.rb`).
//! Responses are JSON for the web app; messages are legacy's.

use std::marker::PhantomData;
use std::net::SocketAddr;
use std::sync::Arc;

use axum::extract::{ConnectInfo, Path, Request, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::{json, Value};

use gitvault_signin::{
    CurrentSession, IssuedSession, ResetOutcome, ResetRequest, ResetTwoFactor, SignInOutcome, SudoFactor, SudoOutcome,
    TwoFactorError, TwoFactorOutcome, WebSession,
};

use crate::request::{CsrfToken, Reply, WebRequest};
use crate::WebSignInBackend;

/// Largest request body read, in bytes.
const MAX_BODY: usize = 64 * 1024;

/// `"Incorrect username or password."` (sessions_controller.rb:1434).
pub const SIGN_IN_FAILED: &str = "Incorrect username or password.";
/// The lockout message (sessions/new.html.erb:17-18).
pub const SIGN_IN_LOCKED: &str =
    "There have been several failed attempts to sign in from this account or IP address. Please wait a while and try again later.";
/// `"Two-factor authentication failed."` (sessions_controller.rb:841).
pub const TWO_FACTOR_FAILED: &str = "Two-factor authentication failed.";
/// `"Recovery code authentication failed."` (sessions_controller.rb:1126).
pub const RECOVERY_FAILED: &str = "Recovery code authentication failed.";
/// Too many codes (sessions_controller.rb:2355-2376).
pub const TOO_MANY_CODES: &str = "We were unable to authenticate your request because too many codes have been submitted.\nPlease wait a few minutes and contact support if you continue to have problems.";
/// The half-finished sign-in is gone.
pub const SIGN_IN_AGAIN: &str = "Your sign in attempt has expired. Please sign in again.";
/// The reset confirmation (password_resets/create.html.erb).
pub const RESET_SENT: &str = "Check your email for a link to reset your password. If it doesn’t appear within a few minutes, check your spam folder.";
/// Reset rate limit (password_resets_controller.rb:101-103).
pub const TOO_MANY_ATTEMPTS: &str = "Too many attempts. Please wait a while and try again.";
/// Invalid reset link (password_resets_controller.rb:492).
pub const RESET_INVALID: &str = "It looks like you clicked on an invalid password reset link. Please try again.";

/// Every endpoint, as associated functions over a backend.
pub struct Handlers<B>(PhantomData<B>);

impl<B: WebSignInBackend> Handlers<B> {
    /// Reads a request: parameters, cookies, client address.
    async fn read(b: &B, req: Request) -> Result<WebRequest, Response> {
        let peer = req.extensions().get::<ConnectInfo<SocketAddr>>().map(|c| c.0.ip().to_string());
        let (parts, body) = req.into_parts();
        let bytes = axum::body::to_bytes(body, MAX_BODY)
            .await
            .map_err(|_| Reply::error(StatusCode::PAYLOAD_TOO_LARGE, "Request body too large."))?;
        Ok(WebRequest::parse(b.web_config(), parts.method, parts.headers, parts.uri.query(), &bytes, peer))
    }

    /// Reads a state-changing request and checks CSRF.
    async fn read_write(b: &B, req: Request) -> Result<(WebRequest, Option<CurrentSession>), Response> {
        let r = Self::read(b, req).await?;
        let current = r.current(b.signin()).await.map_err(|_| Reply::unavailable())?;
        r.verify_csrf(current.is_some())?;
        Ok((r, current))
    }

    /// Reads a state-changing request of a signed-in user.
    async fn read_signed_in(b: &B, req: Request) -> Result<(WebRequest, CurrentSession), Response> {
        let r = Self::read(b, req).await?;
        let current = r.current(b.signin()).await.map_err(|_| Reply::unavailable())?;
        let Some(current) = current else { return Err(Reply::sign_in_required()) };
        if r.method != axum::http::Method::GET {
            r.verify_csrf(true)?;
        }
        Ok((r, current))
    }

    /// Reads a request of a signed-in user in sudo mode.
    async fn read_sudo(b: &B, req: Request) -> Result<(WebRequest, CurrentSession), Response> {
        let (r, current) = Self::read_signed_in(b, req).await?;
        match b.signin().use_sudo(&current).await {
            Ok(true) => Ok((r, current)),
            Ok(false) => Err(Reply::sudo_required()),
            Err(_) => Err(Reply::unavailable()),
        }
    }

    /// The cookies of a new or re-keyed session.
    fn session_cookies(b: &B, r: &WebRequest, issued: &IssuedSession) -> Vec<axum::http::HeaderValue> {
        let ttl = issued.session.expires_at.saturating_sub(b.signin().now());
        r.names.session_pair(&issued.key, ttl).into()
    }

    /// The signed-in reply: cookies, the new CSRF token and where to go.
    fn signed_in(b: &B, r: &WebRequest, issued: &IssuedSession, return_to: Option<String>) -> Response {
        let mut cookies = Self::session_cookies(b, r, issued);
        cookies.push(r.names.set(r.names.pending, "", "Strict", Some(0)));
        Reply::ok(json!({
            "status": "signed_in",
            "return_to": return_to.unwrap_or_else(|| "/".into()),
            "csrf_token": CsrfToken::for_session(&issued.key),
            "user": b.user_json(issued.session.user_id),
        }))
        .cookies(cookies)
        .into_response()
    }

    /// `GET /session`: the web app's bootstrap. Signed in: the user, the
    /// CSRF token and whether sudo mode is on. Signed out: a CSRF token for
    /// the sign-in and reset forms (setting its cookie when missing).
    pub async fn show(State(b): State<Arc<B>>, req: Request) -> Response {
        let r = match Self::read(&b, req).await {
            Ok(r) => r,
            Err(e) => return e,
        };
        let current = match r.current(b.signin()).await {
            Ok(c) => c,
            Err(_) => return Reply::unavailable(),
        };
        let now = b.signin().now();
        if let Some(c) = current {
            return Reply::ok(json!({
                "signed_in": true,
                "user": b.user_json(c.account.id),
                "csrf_token": r.expected_csrf(true),
                "sudo": c.session.sudo_active(now),
            }))
            .into_response();
        }
        let pending = match r.cookies.get(r.names.pending) {
            Some(h) => b.signin().pending_live(h).await.unwrap_or(false),
            None => false,
        };
        let mut cookies = Vec::new();
        let token = match r.expected_csrf(false) {
            Some(t) => t,
            None => {
                let secret = gitvault_signin::secret::SecretToken::generate().raw;
                cookies.push(r.names.set(r.names.csrf, &secret, "Lax", None));
                CsrfToken::for_anonymous(&secret)
            }
        };
        let mut cookies = cookies;
        if r.session_key().is_some() {
            cookies.extend(r.names.clear_session());
        }
        Reply::ok(json!({ "signed_in": false, "user": Value::Null, "csrf_token": token, "two_factor_pending": pending }))
            .cookies(cookies)
            .into_response()
    }

    /// `POST /session` (`sessions#create`): `login`, `password`,
    /// `return_to`.
    pub async fn create(State(b): State<Arc<B>>, req: Request) -> Response {
        let (r, current) = match Self::read_write(&b, req).await {
            Ok(x) => x,
            Err(e) => return e,
        };
        let outcome = b.signin().sign_in(r.param("login"), r.param("password"), &r.client, r.return_to()).await;
        let outcome = match outcome {
            Ok(o) => o,
            Err(_) => return Reply::unavailable(),
        };
        // A new sign-in replaces the browser's previous session.
        if !matches!(outcome, SignInOutcome::Failed | SignInOutcome::RateLimited) {
            if let Some(c) = &current {
                let _ = b.signin().sign_out(c.session.id).await;
            }
        }
        match outcome {
            SignInOutcome::SignedIn { issued, return_to } => Self::signed_in(&b, &r, &issued, return_to),
            SignInOutcome::TwoFactorRequired { handle } => {
                let mut cookies = vec![r.names.set(r.names.pending, &handle, "Strict", Some(b.signin().config.pending_secs))];
                cookies.extend(r.names.clear_session());
                Reply::ok(json!({ "status": "two_factor_required" })).cookies(cookies).into_response()
            }
            SignInOutcome::Failed => Reply::error(StatusCode::UNAUTHORIZED, SIGN_IN_FAILED),
            SignInOutcome::RateLimited => Reply::error(StatusCode::TOO_MANY_REQUESTS, SIGN_IN_LOCKED),
        }
    }

    /// `GET /sessions/two-factor`: whether a sign-in waits for its second
    /// factor.
    pub async fn two_factor_show(State(b): State<Arc<B>>, req: Request) -> Response {
        let r = match Self::read(&b, req).await {
            Ok(r) => r,
            Err(e) => return e,
        };
        let live = match r.cookies.get(r.names.pending) {
            Some(h) => match b.signin().pending_live(h).await {
                Ok(l) => l,
                Err(_) => return Reply::unavailable(),
            },
            None => false,
        };
        Reply::ok(json!({ "pending": live })).into_response()
    }

    /// `POST /sessions/two-factor`: `app_otp` (or the legacy `otp`).
    pub async fn two_factor(State(b): State<Arc<B>>, req: Request) -> Response {
        Self::second_factor(b, req, false).await
    }

    /// `POST /sessions/two-factor/recovery`: `recovery_code`.
    pub async fn two_factor_recovery(State(b): State<Arc<B>>, req: Request) -> Response {
        Self::second_factor(b, req, true).await
    }

    async fn second_factor(b: Arc<B>, req: Request, recovery: bool) -> Response {
        let (r, _) = match Self::read_write(&b, req).await {
            Ok(x) => x,
            Err(e) => return e,
        };
        let handle = r.cookies.get(r.names.pending).unwrap_or("").to_owned();
        let outcome = if recovery {
            b.signin().verify_recovery_code(&handle, r.param("recovery_code"), &r.client).await
        } else {
            let code = if r.param("app_otp").is_empty() { r.param("otp") } else { r.param("app_otp") };
            b.signin().verify_two_factor(&handle, code, &r.client).await
        };
        match outcome {
            Err(_) => Reply::unavailable(),
            Ok(TwoFactorOutcome::SignedIn { issued, return_to }) => Self::signed_in(&b, &r, &issued, return_to),
            Ok(TwoFactorOutcome::Failed) => Reply::error(StatusCode::UNAUTHORIZED, if recovery { RECOVERY_FAILED } else { TWO_FACTOR_FAILED }),
            Ok(TwoFactorOutcome::Expired) => Reply::new(StatusCode::UNAUTHORIZED, json!({ "error": SIGN_IN_AGAIN, "restart": true }))
                .cookies([r.names.set(r.names.pending, "", "Strict", Some(0))])
                .into_response(),
            Ok(TwoFactorOutcome::RateLimited) => Reply::error(StatusCode::TOO_MANY_REQUESTS, TOO_MANY_CODES),
        }
    }

    /// `POST /logout` (`sessions#destroy`): ends the server session and
    /// deletes the cookies.
    pub async fn destroy(State(b): State<Arc<B>>, req: Request) -> Response {
        let (r, current) = match Self::read_write(&b, req).await {
            Ok(x) => x,
            Err(e) => return e,
        };
        if let Some(c) = current {
            if b.signin().sign_out(c.session.id).await.is_err() {
                return Reply::unavailable();
            }
        }
        let mut cookies: Vec<_> = r.names.clear_session().into();
        cookies.push(r.names.set(r.names.pending, "", "Strict", Some(0)));
        Reply::ok(json!({ "status": "signed_out" })).cookies(cookies).into_response()
    }

    /// `GET /sessions/in_sudo`: a JSON boolean.
    pub async fn in_sudo(State(b): State<Arc<B>>, req: Request) -> Response {
        let r = match Self::read(&b, req).await {
            Ok(r) => r,
            Err(e) => return e,
        };
        match r.current(b.signin()).await {
            Ok(Some(c)) => Reply::ok(json!(c.session.sudo_active(b.signin().now()))).into_response(),
            Ok(None) => Reply::ok(json!(false)).into_response(),
            Err(_) => Reply::unavailable(),
        }
    }

    /// `POST /sessions/sudo`: `sudo_password` or `sudo_app_otp`. Sudo mode
    /// starts only when the factor verifies; the session is re-keyed.
    pub async fn sudo(State(b): State<Arc<B>>, req: Request) -> Response {
        let (r, current) = match Self::read_signed_in(&b, req).await {
            Ok(x) => x,
            Err(e) => return e,
        };
        let (factor, failed) = if !r.param("sudo_app_otp").is_empty() {
            (SudoFactor::Totp(r.param("sudo_app_otp").to_owned()), "Sudo authentication failed.")
        } else {
            (SudoFactor::Password(r.param("sudo_password").to_owned()), "Incorrect password.")
        };
        match b.signin().sudo(&current, &factor).await {
            Err(_) => Reply::unavailable(),
            Ok(SudoOutcome::Granted(issued)) => Reply::ok(json!({ "sudo": true, "csrf_token": CsrfToken::for_session(&issued.key) }))
                .cookies(Self::session_cookies(&b, &r, &issued))
                .into_response(),
            Ok(SudoOutcome::Failed) => Reply::error(StatusCode::UNAUTHORIZED, failed),
            Ok(SudoOutcome::RateLimited) => Reply::error(StatusCode::TOO_MANY_REQUESTS, "Too many attempts."),
        }
    }

    fn session_json(s: &WebSession, current: &CurrentSession, now: u64) -> Value {
        json!({
            "id": s.id,
            "ip": s.ip,
            "last_ip": s.last_ip,
            "user_agent": s.user_agent,
            "created_at": s.created_at,
            "accessed_at": s.accessed_at,
            "expires_at": s.expires_at,
            "revoked": s.revoked_at.is_some(),
            "current": s.id == current.session.id,
            // Legacy `recent`: used in the last 24 hours.
            "recent": now < s.accessed_at + 86_400,
            "two_factor_verified": s.two_factor_verified,
        })
    }

    /// `GET /settings/sessions`: the user's live sessions.
    pub async fn list_sessions(State(b): State<Arc<B>>, req: Request) -> Response {
        let (_, current) = match Self::read_signed_in(&b, req).await {
            Ok(x) => x,
            Err(e) => return e,
        };
        let now = b.signin().now();
        match b.signin().list_sessions(current.account.id).await {
            Ok(list) => Reply::ok(json!({ "sessions": list.iter().map(|s| Self::session_json(s, &current, now)).collect::<Vec<_>>() })).into_response(),
            Err(_) => Reply::unavailable(),
        }
    }

    /// `GET /settings/sessions/{id}`: one of the user's sessions.
    pub async fn show_session(State(b): State<Arc<B>>, Path(id): Path<String>, req: Request) -> Response {
        let (_, current) = match Self::read_signed_in(&b, req).await {
            Ok(x) => x,
            Err(e) => return e,
        };
        let Ok(id) = id.parse::<u64>() else { return Reply::error(StatusCode::NOT_FOUND, "Not Found") };
        match b.signin().user_session(current.account.id, id).await {
            Ok(Some(s)) => Reply::ok(Self::session_json(&s, &current, b.signin().now())).into_response(),
            Ok(None) => Reply::error(StatusCode::NOT_FOUND, "The session you are looking for has expired and is no longer accessible."),
            Err(_) => Reply::unavailable(),
        }
    }

    /// `DELETE /sessions/{id}/revoke` (sudo): revokes another session.
    pub async fn revoke_session(State(b): State<Arc<B>>, Path(id): Path<String>, req: Request) -> Response {
        let (_, current) = match Self::read_sudo(&b, req).await {
            Ok(x) => x,
            Err(e) => return e,
        };
        let Ok(id) = id.parse::<u64>() else { return Reply::error(StatusCode::NOT_FOUND, "Not Found") };
        match b.signin().revoke_session(&current, id).await {
            Ok(true) => Reply::ok(json!({ "revoked": true })).into_response(),
            Ok(false) => Reply::error(StatusCode::NOT_FOUND, "The session you are looking for has expired and is no longer accessible."),
            Err(_) => Reply::unavailable(),
        }
    }

    /// `DELETE /settings/sessions` (sudo): revokes every other session.
    pub async fn revoke_other_sessions(State(b): State<Arc<B>>, req: Request) -> Response {
        let (_, current) = match Self::read_sudo(&b, req).await {
            Ok(x) => x,
            Err(e) => return e,
        };
        match b.signin().revoke_other_sessions(&current).await {
            Ok(n) => Reply::ok(json!({ "revoked": n })).into_response(),
            Err(_) => Reply::unavailable(),
        }
    }

    fn two_factor_error(e: TwoFactorError) -> Response {
        match e {
            TwoFactorError::WrongState => Reply::error(StatusCode::UNPROCESSABLE_ENTITY, "Two-factor authentication is not in a state that allows this change."),
            TwoFactorError::InvalidCode => Reply::error(StatusCode::UNPROCESSABLE_ENTITY, TWO_FACTOR_FAILED),
            TwoFactorError::SessionGone => Reply::sign_in_required(),
        }
    }

    /// `GET /settings/two_factor_authentication`: status.
    pub async fn two_factor_status(State(b): State<Arc<B>>, req: Request) -> Response {
        let (_, current) = match Self::read_signed_in(&b, req).await {
            Ok(x) => x,
            Err(e) => return e,
        };
        match b.signin().two_factor_status(current.account.id).await {
            Ok(s) => Reply::ok(json!({ "enabled": s.enabled, "recovery_codes_left": s.recovery_codes_left })).into_response(),
            Err(_) => Reply::unavailable(),
        }
    }

    /// `POST /settings/two_factor_authentication/setup` (sudo): a new
    /// authenticator-app secret, inactive until enabled.
    pub async fn two_factor_setup(State(b): State<Arc<B>>, req: Request) -> Response {
        let (_, current) = match Self::read_sudo(&b, req).await {
            Ok(x) => x,
            Err(e) => return e,
        };
        match b.signin().begin_two_factor_setup(&current).await {
            Ok(Ok(s)) => Reply::ok(json!({ "secret": s.secret, "provisioning_uri": s.provisioning_uri })).into_response(),
            Ok(Err(e)) => Self::two_factor_error(e),
            Err(_) => Reply::unavailable(),
        }
    }

    /// `POST /settings/two_factor_authentication/enable` (sudo): `otp`.
    /// Returns the recovery codes once; other sessions are revoked.
    pub async fn two_factor_enable(State(b): State<Arc<B>>, req: Request) -> Response {
        let (r, current) = match Self::read_sudo(&b, req).await {
            Ok(x) => x,
            Err(e) => return e,
        };
        match b.signin().enable_two_factor(&current, r.param("otp")).await {
            Ok(Ok(done)) => Reply::ok(json!({ "enabled": true, "recovery_codes": done.recovery.codes, "csrf_token": CsrfToken::for_session(&done.issued.key) }))
                .cookies(Self::session_cookies(&b, &r, &done.issued))
                .into_response(),
            Ok(Err(e)) => Self::two_factor_error(e),
            Err(_) => Reply::unavailable(),
        }
    }

    /// `POST /settings/two_factor_authentication/disable` (sudo); other
    /// sessions are revoked.
    pub async fn two_factor_disable(State(b): State<Arc<B>>, req: Request) -> Response {
        let (r, current) = match Self::read_sudo(&b, req).await {
            Ok(x) => x,
            Err(e) => return e,
        };
        match b.signin().disable_two_factor(&current).await {
            Ok(Ok(issued)) => Reply::ok(json!({ "enabled": false, "csrf_token": CsrfToken::for_session(&issued.key) }))
                .cookies(Self::session_cookies(&b, &r, &issued))
                .into_response(),
            Ok(Err(e)) => Self::two_factor_error(e),
            Err(_) => Reply::unavailable(),
        }
    }

    /// `POST /settings/two_factor_authentication/recovery_codes` (sudo):
    /// new recovery codes, shown once.
    pub async fn recovery_codes(State(b): State<Arc<B>>, req: Request) -> Response {
        let (_, current) = match Self::read_sudo(&b, req).await {
            Ok(x) => x,
            Err(e) => return e,
        };
        match b.signin().regenerate_recovery_codes(&current).await {
            Ok(Ok(codes)) => Reply::ok(json!({ "recovery_codes": codes.codes })).into_response(),
            Ok(Err(e)) => Self::two_factor_error(e),
            Err(_) => Reply::unavailable(),
        }
    }

    /// `POST /password_reset`: `email`. The same answer whether or not the
    /// address belongs to an account.
    pub async fn reset_request(State(b): State<Arc<B>>, req: Request) -> Response {
        let (r, _) = match Self::read_write(&b, req).await {
            Ok(x) => x,
            Err(e) => return e,
        };
        match b.signin().request_reset(r.param("email"), &r.client).await {
            Ok(ResetRequest::Accepted) => Reply::ok(json!({ "status": "sent", "message": RESET_SENT })).into_response(),
            Ok(ResetRequest::RateLimited) => Reply::error(StatusCode::TOO_MANY_REQUESTS, TOO_MANY_ATTEMPTS),
            Err(_) => Reply::unavailable(),
        }
    }

    /// `GET /password_reset/{token}`: whether the link is valid, and what
    /// the form needs.
    pub async fn reset_show(State(b): State<Arc<B>>, Path(token): Path<String>) -> Response {
        match b.signin().check_reset(&token).await {
            Ok(Some(link)) => Reply::ok(json!({
                "login": link.login,
                "two_factor_required": link.two_factor_required,
                "two_factor_passed": link.two_factor_passed,
                "hint": b.signin().config.policy.hint(),
            }))
            .into_response(),
            Ok(None) => Reply::error(StatusCode::NOT_FOUND, RESET_INVALID),
            Err(_) => Reply::unavailable(),
        }
    }

    /// `POST /password_reset/{token}/2fa`: `otp` (a code or a recovery
    /// code).
    pub async fn reset_two_factor(State(b): State<Arc<B>>, Path(token): Path<String>, req: Request) -> Response {
        let (r, _) = match Self::read_write(&b, req).await {
            Ok(x) => x,
            Err(e) => return e,
        };
        let code = if r.param("otp").is_empty() { r.param("app_otp") } else { r.param("otp") };
        match b.signin().reset_two_factor(&token, code).await {
            Ok(ResetTwoFactor::Passed) => Reply::ok(json!({ "two_factor_passed": true })).into_response(),
            Ok(ResetTwoFactor::Failed) => Reply::error(StatusCode::UNAUTHORIZED, "Invalid two-factor code"),
            Ok(ResetTwoFactor::InvalidLink) => Reply::error(StatusCode::NOT_FOUND, RESET_INVALID),
            Ok(ResetTwoFactor::RateLimited) => Reply::error(StatusCode::TOO_MANY_REQUESTS, TOO_MANY_CODES),
            Err(_) => Reply::unavailable(),
        }
    }

    /// `PUT /password_reset/{token}`: `password`, `password_confirmation`.
    /// Revokes every credential of the account; does not sign in.
    pub async fn reset_update(State(b): State<Arc<B>>, Path(token): Path<String>, req: Request) -> Response {
        let (r, _) = match Self::read_write(&b, req).await {
            Ok(x) => x,
            Err(e) => return e,
        };
        match b.signin().complete_reset(&token, r.param("password"), r.param("password_confirmation"), &r.client).await {
            Ok(ResetOutcome::Done(_)) => {
                let mut cookies: Vec<_> = r.names.clear_session().into();
                cookies.push(r.names.set(r.names.pending, "", "Strict", Some(0)));
                Reply::ok(json!({ "status": "reset", "message": "New password set successfully." })).cookies(cookies).into_response()
            }
            Ok(ResetOutcome::InvalidLink) => Reply::error(StatusCode::NOT_FOUND, RESET_INVALID),
            Ok(ResetOutcome::TwoFactorRequired) => {
                Reply::new(StatusCode::FORBIDDEN, json!({ "error": "Two-factor verification required", "two_factor_required": true })).into_response()
            }
            Ok(ResetOutcome::Rejected(errors)) => Reply::new(StatusCode::UNPROCESSABLE_ENTITY, json!({ "error": errors.join(". "), "errors": errors })).into_response(),
            Ok(ResetOutcome::RateLimited) => Reply::error(StatusCode::TOO_MANY_REQUESTS, TOO_MANY_ATTEMPTS),
            Err(_) => Reply::unavailable(),
        }
    }
}
