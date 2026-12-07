//! [`SignInService`]: password sign-in, the second factor, browser sessions
//! and sudo mode. Two-factor settings are in [`crate::two_factor`] and
//! password reset in [`crate::reset`].
//!
//! Every failure a caller can show is uniform: an unknown login, a wrong
//! password, an organization or bot login, a suspended account and an
//! account without a password all give [`SignInOutcome::Failed`], after the
//! same password-hashing work. Limits count the submitted login (whether or
//! not it exists) and the client address, so a refusal reveals nothing
//! either. A store error is an `Err`, which callers answer with 503: no
//! check fails open.

use std::sync::Arc;

use gitvault_auth::Clock;
use gitvault_core::StorageError;

use crate::codec::{SecretCodec, SecretField};
use crate::limits::Limit;
use crate::model::{ClientInfo, PendingSignIn, SessionState, WebSession};
use crate::password::{PasswordHasher, Verification};
use crate::policy::PasswordPolicy;
use crate::ports::{CredentialRevoker, Mailer, SignInAccount, SignInAccounts, SignInStore, WeakPasswords};
use crate::recovery::RecoveryCodes;
use crate::secret::SecretToken;
use crate::totp::Totp;

/// Lifetimes and deployment settings.
#[derive(Clone, Debug)]
pub struct SignInConfig {
    /// A session unused for this long ends (legacy: two weeks).
    pub idle_secs: u64,
    /// A session ends this long after sign-in, whatever the activity.
    pub absolute_secs: u64,
    /// `accessed_at` is written at most this often (and on an IP change).
    pub touch_secs: u64,
    /// Sudo mode lasts this long after a verification (legacy: two hours).
    pub sudo_secs: u64,
    /// Using sudo mode moves its deadline at most this often.
    pub sudo_extend_secs: u64,
    /// A half-finished sign-in waits this long for its second factor
    /// (legacy: fifteen minutes).
    pub pending_secs: u64,
    /// Wrong codes allowed against one half-finished sign-in.
    pub pending_max_failures: u32,
    /// A reset link works for this long.
    pub reset_secs: u64,
    /// A reset link's second-factor check counts for this long.
    pub reset_two_factor_secs: u64,
    /// `GitVault.url`, for links in mail.
    pub web_base: String,
    /// Issuer shown in authenticator apps.
    pub issuer: String,
    /// Rules for new passwords.
    pub policy: PasswordPolicy,
}

impl SignInConfig {
    /// Legacy lifetimes with the safe deviations of this port: a 30-day
    /// absolute session lifetime, no sudo window at sign-in, one-hour
    /// single-use reset links.
    ///
    /// # Parameters:
    /// - `web_base`: `GitVault.url`.
    ///
    /// # Returns
    /// The configuration.
    pub fn new(web_base: impl Into<String>) -> Self {
        Self {
            idle_secs: 14 * 86_400,
            absolute_secs: 30 * 86_400,
            touch_secs: 3_600,
            sudo_secs: 2 * 3_600,
            sudo_extend_secs: 600,
            pending_secs: 900,
            pending_max_failures: 5,
            reset_secs: 3_600,
            reset_two_factor_secs: 600,
            web_base: web_base.into(),
            issuer: "GitVault".into(),
            policy: PasswordPolicy::default(),
        }
    }
}

/// The adapters the service uses.
pub trait SignInPorts: Send + Sync {
    type Store: SignInStore;
    type Accounts: SignInAccounts;
    type Revoker: CredentialRevoker;
    type Mailer: Mailer;
    type Codec: SecretCodec;
    type Weak: WeakPasswords;

    /// The sign-in store.
    fn store(&self) -> &Self::Store;
    /// The accounts.
    fn accounts(&self) -> &Self::Accounts;
    /// Credential revocation in other domains.
    fn revoker(&self) -> &Self::Revoker;
    /// Outgoing mail.
    fn mailer(&self) -> &Self::Mailer;
    /// The codec for TOTP secrets at rest.
    fn codec(&self) -> &Self::Codec;
    /// The weak-password list.
    fn weak(&self) -> &Self::Weak;
}

/// A session just created or re-keyed, with its plaintext key for the
/// cookie.
#[derive(Clone, PartialEq, Eq)]
pub struct IssuedSession {
    pub session: WebSession,
    /// The cookie value. Never logged.
    pub key: String,
}

impl std::fmt::Debug for IssuedSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IssuedSession").field("session", &self.session.id).field("key", &"[REDACTED]").finish()
    }
}

/// The result of a password sign-in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SignInOutcome {
    /// Signed in; `return_to` is what the form asked for.
    SignedIn { issued: IssuedSession, return_to: Option<String> },
    /// The password was right; the second factor is due. `handle` goes in
    /// the pending cookie.
    TwoFactorRequired { handle: String },
    /// "Incorrect username or password.", whatever the reason.
    Failed,
    /// Too many attempts for this login or address.
    RateLimited,
}

/// The result of a second-factor step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TwoFactorOutcome {
    /// Signed in.
    SignedIn { issued: Box<IssuedSession>, return_to: Option<String> },
    /// "Two-factor authentication failed." The user may try again while
    /// the half-finished sign-in lasts.
    Failed,
    /// The half-finished sign-in is gone (expired, used up, or never
    /// existed): sign in again.
    Expired,
    /// Too many codes for this user.
    RateLimited,
}

/// A factor offered for sudo mode.
#[derive(Clone, PartialEq, Eq)]
pub enum SudoFactor {
    /// `sudo_password`.
    Password(String),
    /// `sudo_app_otp`. Recovery codes are not accepted (legacy).
    Totp(String),
}

impl std::fmt::Debug for SudoFactor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            SudoFactor::Password(_) => "Password([REDACTED])",
            SudoFactor::Totp(_) => "Totp([REDACTED])",
        })
    }
}

/// The result of a sudo verification.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SudoOutcome {
    /// Verified: sudo mode is on and the session has a new key.
    Granted(IssuedSession),
    /// Not verified; sudo mode is unchanged.
    Failed,
    /// Too many attempts.
    RateLimited,
}

/// A signed-in request's session and account.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CurrentSession {
    pub session: WebSession,
    pub account: SignInAccount,
}

/// The sign-in service. See the module docs.
pub struct SignInService<P> {
    pub ports: P,
    pub config: SignInConfig,
    pub hasher: PasswordHasher,
    clock: Arc<dyn Clock>,
}

impl<P: SignInPorts> SignInService<P> {
    /// Builds the service.
    ///
    /// # Parameters:
    /// - `ports`: the adapters.
    /// - `config`: lifetimes and settings.
    /// - `hasher`: the password hasher (cost and pepper).
    /// - `clock`: Unix-seconds clock.
    ///
    /// # Returns
    /// The service.
    pub fn new(ports: P, config: SignInConfig, hasher: PasswordHasher, clock: Arc<dyn Clock>) -> Self {
        Self { ports, config, hasher, clock }
    }

    /// The current time.
    ///
    /// # Returns
    /// Unix seconds from the injected clock.
    pub fn now(&self) -> u64 {
        self.clock.now()
    }

    // ------------------------------------------------------------ limits

    /// Whether any of `limits` refuses its subject.
    pub(crate) async fn refused(&self, checks: &[(&Limit, &str)]) -> Result<bool, StorageError> {
        let now = self.now();
        for (limit, subject) in checks {
            if self.ports.store().counter(&limit.key(subject)).await?.refused(limit, now) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Counts one attempt on each of `limits`.
    pub(crate) async fn hit_all(&self, checks: &[(&Limit, &str)]) -> Result<(), StorageError> {
        let now = self.now();
        for (limit, subject) in checks {
            self.ports.store().hit(&limit.key(subject), limit, now).await?;
        }
        Ok(())
    }

    fn login_checks<'a>(login_key: &'a str, ip_key: &'a str) -> [(&'static Limit, &'a str); 4] {
        [(&Limit::SHORT_LOGIN, login_key), (&Limit::LONG_LOGIN, login_key), (&Limit::SHORT_IP, ip_key), (&Limit::LONG_IP, ip_key)]
    }

    pub(crate) fn two_factor_checks(user_key: &str) -> [(&'static Limit, &str); 2] {
        [(&Limit::TWO_FACTOR, user_key), (&Limit::TWO_FACTOR_LONG, user_key)]
    }

    // ------------------------------------------------------------ sign-in

    /// Signs in with a login (or email address) and a password
    /// (legacy `sessions#create`).
    ///
    /// # Parameters:
    /// - `login`: the submitted login or email address.
    /// - `password`: the submitted password.
    /// - `client`: where the request came from.
    /// - `return_to`: a validated local path to continue to.
    ///
    /// # Returns
    /// The outcome; see [`SignInOutcome`].
    ///
    /// # Errors
    /// When a store is unavailable (nothing is granted).
    pub async fn sign_in(&self, login: &str, password: &str, client: &ClientInfo, return_to: Option<String>) -> Result<SignInOutcome, StorageError> {
        let login = login.trim();
        let login_key = format!("login:{}", login.to_lowercase());
        let ip_key = format!("ip:{}", client.ip);
        let checks = Self::login_checks(&login_key, &ip_key);
        if self.refused(&checks).await? {
            return Ok(SignInOutcome::RateLimited);
        }
        let account = if login.is_empty() { None } else { self.ports.accounts().find_for_sign_in(login).await? };
        let stored = match &account {
            Some(a) => self.ports.store().password_hash(a.id).await?,
            None => None,
        };
        let verification = match &stored {
            Some(hash) if !password.is_empty() => self.hasher.verify(password, hash),
            _ => {
                self.hasher.verify_dummy(password);
                Verification::Mismatch
            }
        };
        let account = match (account, verification) {
            (Some(a), Verification::Match { rehash }) if a.can_sign_in => {
                if rehash {
                    if let Some(h) = self.hasher.hash(password) {
                        self.ports.store().set_password_hash(a.id, &h, self.now()).await?;
                    }
                }
                a
            }
            _ => {
                self.hit_all(&checks).await?;
                return Ok(SignInOutcome::Failed);
            }
        };
        if self.two_factor_enabled(account.id).await? {
            let handle = SecretToken::generate();
            let now = self.now();
            self.ports
                .store()
                .insert_pending(PendingSignIn {
                    id: 0,
                    user_id: account.id,
                    hashed_handle: handle.hashed.clone(),
                    created_at: now,
                    expires_at: now + self.config.pending_secs,
                    failures: 0,
                    return_to,
                })
                .await?;
            return Ok(SignInOutcome::TwoFactorRequired { handle: handle.raw });
        }
        let issued = self.issue_session(account.id, client, false).await?;
        Ok(SignInOutcome::SignedIn { issued, return_to })
    }

    /// Whether the user has an enabled authenticator app.
    ///
    /// # Parameters:
    /// - `user`: the user id.
    ///
    /// # Returns
    /// `true` when two-factor authentication is on.
    ///
    /// # Errors
    /// When the store is unavailable.
    pub async fn two_factor_enabled(&self, user: u64) -> Result<bool, StorageError> {
        Ok(self.ports.store().two_factor(user).await?.is_some_and(|r| r.enabled_at.is_some()))
    }

    /// Creates a session with a fresh key (never one the client chose, so
    /// fixation is impossible).
    async fn issue_session(&self, user: u64, client: &ClientInfo, two_factor_verified: bool) -> Result<IssuedSession, StorageError> {
        let key = SecretToken::generate();
        let now = self.now();
        let session = self
            .ports
            .store()
            .insert_session(WebSession {
                id: 0,
                user_id: user,
                hashed_key: key.hashed,
                created_at: now,
                accessed_at: now,
                expires_at: now + self.config.absolute_secs,
                sudo_until: None,
                revoked_at: None,
                two_factor_verified,
                ip: client.ip.clone(),
                last_ip: client.ip.clone(),
                user_agent: client.user_agent.clone(),
            })
            .await?;
        Ok(IssuedSession { session, key: key.raw })
    }

    /// The live half-finished sign-in behind a pending handle.
    async fn pending(&self, handle: &str) -> Result<Option<PendingSignIn>, StorageError> {
        if handle.is_empty() {
            return Ok(None);
        }
        let p = self.ports.store().pending_by_handle(&SecretToken::hash_of(handle)).await?;
        Ok(p.filter(|p| self.now() < p.expires_at && p.failures < self.config.pending_max_failures))
    }

    /// Checks an authenticator-app code for a user, claiming its time step
    /// so the same code is never accepted twice.
    ///
    /// # Parameters:
    /// - `user`: the user id.
    /// - `code`: the submitted code.
    ///
    /// # Returns
    /// `true` only for a valid, unused code of an enabled credential.
    ///
    /// # Errors
    /// When the store or the codec fails (the code is then refused).
    pub async fn verify_totp(&self, user: u64, code: &str) -> Result<bool, StorageError> {
        let Some(record) = self.ports.store().two_factor(user).await? else { return Ok(false) };
        if record.enabled_at.is_none() {
            return Ok(false);
        }
        self.check_code(&record.otp_secret, user, code).await
    }

    pub(crate) async fn check_code(&self, encoded_secret: &[u8], user: u64, code: &str) -> Result<bool, StorageError> {
        let row = user.to_string();
        let secret = self.ports.codec().decode(SecretField::new(crate::two_factor::OTP_SECRET_COLUMN, &row), encoded_secret)?;
        let Some(totp) = Totp::from_base32(&secret) else { return Ok(false) };
        match totp.verify(code, self.now()) {
            Some(step) => self.ports.store().claim_totp_step(user, step).await,
            None => Ok(false),
        }
    }

    /// The second step of a sign-in with an authenticator-app code
    /// (legacy `POST /sessions/two-factor`).
    ///
    /// # Parameters:
    /// - `handle`: the pending cookie value.
    /// - `code`: the submitted code.
    /// - `client`: where the request came from.
    ///
    /// # Returns
    /// The outcome; see [`TwoFactorOutcome`].
    ///
    /// # Errors
    /// When a store is unavailable.
    pub async fn verify_two_factor(&self, handle: &str, code: &str, client: &ClientInfo) -> Result<TwoFactorOutcome, StorageError> {
        self.second_factor(handle, client, |user| async move { self.verify_totp(user, code).await }).await
    }

    /// The second step of a sign-in with a recovery code (legacy
    /// `POST /sessions/two-factor/recovery`).
    ///
    /// # Parameters:
    /// - `handle`: the pending cookie value.
    /// - `code`: the submitted recovery code.
    /// - `client`: where the request came from.
    ///
    /// # Returns
    /// The outcome; see [`TwoFactorOutcome`].
    ///
    /// # Errors
    /// When a store is unavailable.
    pub async fn verify_recovery_code(&self, handle: &str, code: &str, client: &ClientInfo) -> Result<TwoFactorOutcome, StorageError> {
        self.second_factor(handle, client, |user| async move {
            if !self.two_factor_enabled(user).await? {
                return Ok(false);
            }
            self.ports.store().consume_recovery_code(user, &RecoveryCodes::hash_of(code), self.now()).await
        })
        .await
    }

    async fn second_factor<F, Fut>(&self, handle: &str, client: &ClientInfo, check: F) -> Result<TwoFactorOutcome, StorageError>
    where
        F: FnOnce(u64) -> Fut,
        Fut: std::future::Future<Output = Result<bool, StorageError>>,
    {
        let Some(pending) = self.pending(handle).await? else { return Ok(TwoFactorOutcome::Expired) };
        let user_key = format!("user:{}", pending.user_id);
        let checks = Self::two_factor_checks(&user_key);
        if self.refused(&checks).await? {
            return Ok(TwoFactorOutcome::RateLimited);
        }
        if !self.two_factor_enabled(pending.user_id).await? {
            self.ports.store().take_pending(pending.id).await?;
            return Ok(TwoFactorOutcome::Expired);
        }
        if !check(pending.user_id).await? {
            self.hit_all(&checks).await?;
            let failures = self.ports.store().fail_pending(pending.id).await?;
            if failures >= self.config.pending_max_failures {
                self.ports.store().take_pending(pending.id).await?;
            }
            return Ok(TwoFactorOutcome::Failed);
        }
        // Single use: of two concurrent submissions only one takes it.
        if !self.ports.store().take_pending(pending.id).await? {
            return Ok(TwoFactorOutcome::Expired);
        }
        match self.ports.accounts().account(pending.user_id).await? {
            Some(a) if a.can_sign_in => {}
            _ => return Ok(TwoFactorOutcome::Expired),
        }
        let issued = self.issue_session(pending.user_id, client, true).await?;
        Ok(TwoFactorOutcome::SignedIn { issued: Box::new(issued), return_to: pending.return_to })
    }

    /// Whether a pending handle is live (the 2FA page shows only then).
    ///
    /// # Parameters:
    /// - `handle`: the pending cookie value.
    ///
    /// # Returns
    /// `true` while the half-finished sign-in can still be completed.
    ///
    /// # Errors
    /// When the store is unavailable.
    pub async fn pending_live(&self, handle: &str) -> Result<bool, StorageError> {
        Ok(self.pending(handle).await?.is_some())
    }

    // ------------------------------------------------------------ sessions

    /// Resolves a session cookie to a live session of an account that may
    /// sign in, recording the use.
    ///
    /// # Parameters:
    /// - `key`: the cookie value.
    /// - `ip`: the client address; empty when unknown (the recorded one is
    ///   kept).
    ///
    /// # Returns
    /// The session and account; `None` for an unknown, revoked, expired or
    /// idle session, or a suspended account.
    ///
    /// # Errors
    /// When a store is unavailable.
    pub async fn authenticate(&self, key: &str, ip: &str) -> Result<Option<CurrentSession>, StorageError> {
        if key.is_empty() || key.len() > 128 {
            return Ok(None);
        }
        let Some(session) = self.ports.store().session_by_key(&SecretToken::hash_of(key)).await? else { return Ok(None) };
        let now = self.now();
        if session.state(now, self.config.idle_secs) != SessionState::Active {
            return Ok(None);
        }
        let Some(account) = self.ports.accounts().account(session.user_id).await?.filter(|a| a.can_sign_in) else {
            return Ok(None);
        };
        let mut session = session;
        let ip = if ip.is_empty() { session.last_ip.clone() } else { ip.to_owned() };
        if now >= session.accessed_at + self.config.touch_secs || session.last_ip != ip {
            self.ports.store().touch_session(session.id, now, &ip).await?;
            session.accessed_at = now;
            session.last_ip = ip;
        }
        Ok(Some(CurrentSession { session, account }))
    }

    /// Ends a session (legacy `POST /logout`).
    ///
    /// # Parameters:
    /// - `session_id`: the session.
    ///
    /// # Errors
    /// When the store is unavailable.
    pub async fn sign_out(&self, session_id: u64) -> Result<(), StorageError> {
        self.ports.store().revoke_session(session_id, self.now()).await.map(|_| ())
    }

    /// A user's sessions as the settings page lists them: live ones,
    /// newest first.
    ///
    /// # Parameters:
    /// - `user`: the user id.
    ///
    /// # Returns
    /// The sessions.
    ///
    /// # Errors
    /// When the store is unavailable.
    pub async fn list_sessions(&self, user: u64) -> Result<Vec<WebSession>, StorageError> {
        let now = self.now();
        let all = self.ports.store().sessions_for_user(user).await?;
        Ok(all.into_iter().filter(|s| s.state(now, self.config.idle_secs) == SessionState::Active).collect())
    }

    /// One of a user's sessions, whatever its state.
    ///
    /// # Parameters:
    /// - `user`: the user id.
    /// - `id`: the session id.
    ///
    /// # Returns
    /// The session when it belongs to the user.
    ///
    /// # Errors
    /// When the store is unavailable.
    pub async fn user_session(&self, user: u64, id: u64) -> Result<Option<WebSession>, StorageError> {
        Ok(self.ports.store().session(id).await?.filter(|s| s.user_id == user))
    }

    /// Revokes another of the user's sessions (legacy
    /// `DELETE /sessions/:id/revoke`, sudo-protected by the caller).
    ///
    /// # Parameters:
    /// - `current`: the requesting session.
    /// - `id`: the session to revoke.
    ///
    /// # Returns
    /// Whether a live session of this user, other than the current one,
    /// was revoked.
    ///
    /// # Errors
    /// When the store is unavailable.
    pub async fn revoke_session(&self, current: &CurrentSession, id: u64) -> Result<bool, StorageError> {
        if id == current.session.id {
            return Ok(false);
        }
        match self.user_session(current.account.id, id).await? {
            Some(_) => self.ports.store().revoke_session(id, self.now()).await,
            None => Ok(false),
        }
    }

    /// Revokes every other session of the user.
    ///
    /// # Parameters:
    /// - `current`: the requesting session, which is kept.
    ///
    /// # Returns
    /// How many sessions were revoked.
    ///
    /// # Errors
    /// When the store is unavailable.
    pub async fn revoke_other_sessions(&self, current: &CurrentSession) -> Result<u64, StorageError> {
        self.ports.store().revoke_user_sessions(current.account.id, Some(current.session.id), self.now()).await
    }

    /// Gives the current session a new key (on a privilege change), keeping
    /// its sudo deadline unless `sudo_until` is given.
    ///
    /// # Parameters:
    /// - `current`: the session.
    /// - `sudo_until`: a new sudo deadline, if any.
    ///
    /// # Returns
    /// The re-keyed session, or `None` when it was revoked meanwhile.
    ///
    /// # Errors
    /// When the store is unavailable.
    pub async fn rotate(&self, current: &CurrentSession, sudo_until: Option<u64>) -> Result<Option<IssuedSession>, StorageError> {
        let key = SecretToken::generate();
        if !self.ports.store().rotate_session(current.session.id, &key.hashed, sudo_until).await? {
            return Ok(None);
        }
        let mut session = current.session.clone();
        session.hashed_key = key.hashed;
        if sudo_until.is_some() {
            session.sudo_until = sudo_until;
        }
        Ok(Some(IssuedSession { session, key: key.raw }))
    }

    // ------------------------------------------------------------ sudo

    /// Verifies a factor for sudo mode (legacy `POST /sessions/sudo`).
    /// Sudo is granted only when the factor positively verifies; every
    /// other path, errors included, leaves it off.
    ///
    /// # Parameters:
    /// - `current`: the signed-in session.
    /// - `factor`: the password or an authenticator-app code.
    ///
    /// # Returns
    /// The outcome; see [`SudoOutcome`].
    ///
    /// # Errors
    /// When a store is unavailable (sudo stays off).
    pub async fn sudo(&self, current: &CurrentSession, factor: &SudoFactor) -> Result<SudoOutcome, StorageError> {
        let user = current.account.id;
        let user_key = format!("user:{user}");
        let checks = [(&Limit::SUDO, user_key.as_str())];
        if self.refused(&checks).await? {
            return Ok(SudoOutcome::RateLimited);
        }
        let verified: bool = match factor {
            SudoFactor::Password(pw) => match self.ports.store().password_hash(user).await? {
                Some(hash) if !pw.is_empty() => self.hasher.verify(pw, &hash).matched(),
                _ => {
                    self.hasher.verify_dummy(pw);
                    false
                }
            },
            SudoFactor::Totp(code) => self.verify_totp(user, code).await?,
        };
        if !verified {
            self.hit_all(&checks).await?;
            return Ok(SudoOutcome::Failed);
        }
        match self.rotate(current, Some(self.now() + self.config.sudo_secs)).await? {
            Some(issued) => Ok(SudoOutcome::Granted(issued)),
            None => Ok(SudoOutcome::Failed),
        }
    }

    /// Checks sudo mode for a sudo-protected action, moving its deadline
    /// on use (legacy: re-authentication after a few hours of inactivity).
    ///
    /// # Parameters:
    /// - `current`: the signed-in session.
    ///
    /// # Returns
    /// Whether sudo mode is active.
    ///
    /// # Errors
    /// When the store is unavailable.
    pub async fn use_sudo(&self, current: &CurrentSession) -> Result<bool, StorageError> {
        let now = self.now();
        let Some(until) = current.session.sudo_until.filter(|t| now < *t) else { return Ok(false) };
        let target = now + self.config.sudo_secs;
        if target >= until + self.config.sudo_extend_secs {
            self.ports.store().extend_sudo(current.session.id, target).await?;
        }
        Ok(true)
    }
}
