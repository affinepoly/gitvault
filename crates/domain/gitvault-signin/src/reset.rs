//! Password reset (legacy `password_resets_controller.rb`), with
//! server-side tokens:
//!
//! - a request always answers the same way, whether or not the address
//!   belongs to an account, and is counted per address and per client
//!   address either way; only verified addresses of accounts that may sign
//!   in get mail;
//! - a link is single use, expires after an hour, and a newer link or any
//!   completed reset invalidates the others;
//! - an account with two-factor authentication must pass it on the link
//!   before the new password is accepted;
//! - completing a reset revokes every session, half-finished sign-in,
//!   token, OAuth grant, SSH key and passkey of the account. It does not
//!   sign the user in.

use gitvault_core::StorageError;

use crate::limits::Limit;
use crate::model::{ClientInfo, ResetToken};
use crate::ports::{CredentialRevoker, Mail, Mailer, Revoked, SignInAccount, SignInAccounts, SignInStore};
use crate::recovery::RecoveryCodes;
use crate::secret::SecretToken;
use crate::service::{SignInPorts, SignInService};

/// The result of a reset request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResetRequest {
    /// "Check your email ...", whatever happened.
    Accepted,
    /// Too many requests for this address or client.
    RateLimited,
}

/// What the set-new-password page needs about a valid link.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResetLink {
    pub login: String,
    /// The account has two-factor authentication.
    pub two_factor_required: bool,
    /// The second factor was passed on this link recently.
    pub two_factor_passed: bool,
}

/// The result of a reset's second-factor step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResetTwoFactor {
    Passed,
    /// "Invalid two-factor code"
    Failed,
    /// The link is not valid.
    InvalidLink,
    RateLimited,
}

/// The result of setting the new password.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ResetOutcome {
    /// The password is set and everything was revoked.
    Done(Revoked),
    /// The link is unknown, used or expired.
    InvalidLink,
    /// The second factor has not been passed on this link.
    TwoFactorRequired,
    /// The password breaks the rules; the messages say how.
    Rejected(Vec<String>),
    RateLimited,
}

impl<P: SignInPorts> SignInService<P> {
    /// Handles `POST /password_reset`.
    ///
    /// # Parameters:
    /// - `email`: the submitted address.
    /// - `client`: where the request came from.
    ///
    /// # Returns
    /// [`ResetRequest::Accepted`] unless rate limited, whatever the address.
    ///
    /// # Errors
    /// When a store or the mailer fails.
    pub async fn request_reset(&self, email: &str, client: &ClientInfo) -> Result<ResetRequest, StorageError> {
        let email = email.trim();
        let email_key = format!("email:{}", email.to_lowercase());
        let ip_key = format!("ip:{}", client.ip);
        let checks = [(&Limit::RESET_EMAIL, email_key.as_str()), (&Limit::RESET_IP, ip_key.as_str())];
        if self.refused(&checks).await? {
            return Ok(ResetRequest::RateLimited);
        }
        self.hit_all(&checks).await?;
        if !email.contains('@') {
            return Ok(ResetRequest::Accepted);
        }
        let Some(account) = self.ports.accounts().find_by_verified_email(email).await?.filter(|a| a.can_sign_in) else {
            return Ok(ResetRequest::Accepted);
        };
        let to = account.verified_emails.iter().find(|e| e.eq_ignore_ascii_case(email)).cloned().unwrap_or_else(|| email.to_owned());
        let token = SecretToken::generate();
        let now = self.now();
        self.ports
            .store()
            .replace_reset_token(ResetToken { id: 0, user_id: account.id, hashed_token: token.hashed, created_at: now, expires_at: now + self.config.reset_secs })
            .await?;
        let link = format!("{}/password_reset/{}", self.config.web_base, token.raw);
        let body = format!(
            "Hey {},\n\nWe heard that you lost your GitVault password. Sorry about that!\n\nBut don't worry! You can use the following link to reset your password:\n\n{link}\n\nIf you don't use this link within 1 hour, it will expire. To get a new password reset link, visit {}/password_reset\n\nThanks,\nThe GitVault Team\n",
            account.login, self.config.web_base
        );
        self.ports.mailer().send(Mail { to, subject: "[GitVault] Please reset your password".into(), body }).await?;
        Ok(ResetRequest::Accepted)
    }

    /// The account and token behind a live reset link.
    async fn reset_link(&self, token: &str) -> Result<Option<(ResetToken, SignInAccount)>, StorageError> {
        if token.is_empty() || token.len() > 128 {
            return Ok(None);
        }
        let Some(record) = self.ports.store().reset_token(&SecretToken::hash_of(token)).await? else { return Ok(None) };
        if self.now() >= record.expires_at {
            return Ok(None);
        }
        let account = self.ports.accounts().account(record.user_id).await?.filter(|a| a.can_sign_in);
        Ok(account.map(|a| (record, a)))
    }

    /// Handles `GET /password_reset/:token`.
    ///
    /// # Parameters:
    /// - `token`: the token from the link.
    ///
    /// # Returns
    /// What the page needs, or `None` for an invalid link.
    ///
    /// # Errors
    /// When a store is unavailable.
    pub async fn check_reset(&self, token: &str) -> Result<Option<ResetLink>, StorageError> {
        let Some((record, account)) = self.reset_link(token).await? else { return Ok(None) };
        let two_factor_required = self.two_factor_enabled(account.id).await?;
        let two_factor_passed = self.reset_two_factor_passed(&record).await?;
        Ok(Some(ResetLink { login: account.login, two_factor_required, two_factor_passed }))
    }

    async fn reset_two_factor_passed(&self, record: &ResetToken) -> Result<bool, StorageError> {
        let at = self.ports.store().reset_two_factor_at(record.id).await?;
        Ok(at.is_some_and(|t| self.now() < t + self.config.reset_two_factor_secs))
    }

    /// Handles `POST /password_reset/:token/2fa`: an authenticator-app
    /// code or a recovery code.
    ///
    /// # Parameters:
    /// - `token`: the token from the link.
    /// - `code`: the submitted code.
    ///
    /// # Returns
    /// The outcome; see [`ResetTwoFactor`].
    ///
    /// # Errors
    /// When a store is unavailable.
    pub async fn reset_two_factor(&self, token: &str, code: &str) -> Result<ResetTwoFactor, StorageError> {
        let Some((record, account)) = self.reset_link(token).await? else { return Ok(ResetTwoFactor::InvalidLink) };
        let user_key = format!("user:{}", account.id);
        let checks = Self::two_factor_checks(&user_key);
        if self.refused(&checks).await? {
            return Ok(ResetTwoFactor::RateLimited);
        }
        let ok = if code.contains('-') || code.trim().len() == 10 {
            self.two_factor_enabled(account.id).await?
                && self.ports.store().consume_recovery_code(account.id, &RecoveryCodes::hash_of(code), self.now()).await?
        } else {
            self.verify_totp(account.id, code).await?
        };
        if !ok {
            self.hit_all(&checks).await?;
            return Ok(ResetTwoFactor::Failed);
        }
        self.ports.store().mark_reset_two_factor(record.id, self.now()).await?;
        Ok(ResetTwoFactor::Passed)
    }

    /// Handles `PUT /password_reset/:token`: sets the new password and
    /// revokes every credential of the account.
    ///
    /// # Parameters:
    /// - `token`: the token from the link.
    /// - `password`: the new password.
    /// - `confirmation`: its repetition.
    /// - `client`: where the request came from.
    ///
    /// # Returns
    /// The outcome; see [`ResetOutcome`].
    ///
    /// # Errors
    /// When a store, the revoker or the mailer fails. A revocation failure
    /// leaves the password unchanged.
    pub async fn complete_reset(&self, token: &str, password: &str, confirmation: &str, client: &ClientInfo) -> Result<ResetOutcome, StorageError> {
        let ip_key = format!("ip:{}", client.ip);
        let checks = [(&Limit::RESET_IP, ip_key.as_str())];
        if self.refused(&checks).await? {
            return Ok(ResetOutcome::RateLimited);
        }
        let Some((record, account)) = self.reset_link(token).await? else {
            self.hit_all(&checks).await?;
            return Ok(ResetOutcome::InvalidLink);
        };
        if self.two_factor_enabled(account.id).await? && !self.reset_two_factor_passed(&record).await? {
            return Ok(ResetOutcome::TwoFactorRequired);
        }
        let errors = self.config.policy.check(password, Some(confirmation), &account.login, self.ports.weak());
        if !errors.is_empty() {
            return Ok(ResetOutcome::Rejected(errors));
        }
        let Some(hash) = self.hasher.hash(password) else {
            return Ok(ResetOutcome::Rejected(vec![format!("Password is too long (maximum is {} characters)", self.config.policy.max_length)]));
        };
        if !self.ports.store().take_reset_token(record.id).await? {
            return Ok(ResetOutcome::InvalidLink);
        }
        let now = self.now();
        let user = account.id;
        let revoked = self.ports.revoker().revoke_all(user, now).await?;
        let store = self.ports.store();
        store.set_password_hash(user, &hash, now).await?;
        store.revoke_user_sessions(user, None, now).await?;
        store.delete_pending_for_user(user).await?;
        store.delete_reset_tokens(user).await?;
        store.delete_passkeys(user).await?;
        for limit in [&Limit::SHORT_LOGIN, &Limit::LONG_LOGIN] {
            store.clear_counter(&limit.key(&format!("login:{}", account.login.to_lowercase()))).await?;
        }
        for to in &account.verified_emails {
            let body = format!(
                "Hello {},\n\nWe wanted to let you know that your GitVault password was reset. Every session, personal access token, OAuth authorization, SSH key and passkey of your account was revoked.\n\nIf you did not perform this action, contact GitVault Support right away.\n",
                account.login
            );
            self.ports.mailer().send(Mail { to: to.clone(), subject: "[GitVault] Your password was reset".into(), body }).await?;
        }
        Ok(ResetOutcome::Done(revoked))
    }
}
