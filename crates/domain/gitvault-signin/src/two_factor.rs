//! Two-factor settings: setting up an authenticator app, enabling it with a
//! first code, recovery codes, and turning it off. Every change revokes the
//! user's other sessions and re-keys the current one; callers require sudo
//! mode first.

use gitvault_core::StorageError;

use crate::codec::{SecretCodec, SecretField};
use crate::model::TwoFactorRecord;
use crate::ports::SignInStore;
use crate::recovery::RecoveryCodes;
use crate::service::{CurrentSession, IssuedSession, SignInPorts, SignInService};
use crate::totp::Totp;

/// The codec column of TOTP secrets.
pub const OTP_SECRET_COLUMN: &str = "two_factor_credentials.otp_secret";

/// What the set-up page shows.
#[derive(Clone, PartialEq, Eq)]
pub struct TwoFactorSetup {
    /// Base32 secret, for manual entry.
    pub secret: String,
    /// `otpauth://` URI, for the QR code.
    pub provisioning_uri: String,
}

impl std::fmt::Debug for TwoFactorSetup {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("TwoFactorSetup([REDACTED])")
    }
}

/// Two-factor state for the settings page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TwoFactorStatus {
    pub enabled: bool,
    pub recovery_codes_left: u32,
}

/// Why a two-factor change was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TwoFactorError {
    /// Already on (set-up) or not set up (enable, disable, codes).
    WrongState,
    /// The confirmation code did not verify.
    InvalidCode,
    /// The session was revoked meanwhile.
    SessionGone,
}

/// The result of enabling two-factor authentication.
#[derive(Clone, PartialEq, Eq)]
pub struct TwoFactorEnabled {
    /// The recovery codes, shown once.
    pub recovery: RecoveryCodes,
    /// The re-keyed current session.
    pub issued: IssuedSession,
}

impl std::fmt::Debug for TwoFactorEnabled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TwoFactorEnabled").field("issued", &self.issued).finish_non_exhaustive()
    }
}

impl<P: SignInPorts> SignInService<P> {
    /// Two-factor state of a user.
    ///
    /// # Parameters:
    /// - `user`: the user id.
    ///
    /// # Returns
    /// Whether it is enabled and how many recovery codes are left.
    ///
    /// # Errors
    /// When the store is unavailable.
    pub async fn two_factor_status(&self, user: u64) -> Result<TwoFactorStatus, StorageError> {
        let enabled = self.two_factor_enabled(user).await?;
        let left = if enabled { self.ports.store().recovery_codes_left(user).await? } else { 0 };
        Ok(TwoFactorStatus { enabled, recovery_codes_left: left })
    }

    /// Starts setting up an authenticator app: stores a new secret that is
    /// not active until [`SignInService::enable_two_factor`] verifies a code.
    ///
    /// # Parameters:
    /// - `current`: the signed-in session (in sudo mode).
    ///
    /// # Returns
    /// The secret and its provisioning URI.
    ///
    /// # Errors
    /// `Ok(Err(WrongState))` when already enabled; `Err` on store failure.
    pub async fn begin_two_factor_setup(&self, current: &CurrentSession) -> Result<Result<TwoFactorSetup, TwoFactorError>, StorageError> {
        let user = current.account.id;
        if self.two_factor_enabled(user).await? {
            return Ok(Err(TwoFactorError::WrongState));
        }
        let secret = Totp::generate_secret();
        let row = user.to_string();
        let encoded = self.ports.codec().encode(SecretField::new(OTP_SECRET_COLUMN, &row), &secret)?;
        self.ports.store().put_two_factor(TwoFactorRecord { user_id: user, otp_secret: encoded, enabled_at: None, last_step: None }).await?;
        let provisioning_uri = Totp::provisioning_uri(&self.config.issuer, &current.account.login, &secret);
        Ok(Ok(TwoFactorSetup { secret, provisioning_uri }))
    }

    /// Enables the authenticator app set up before, once a first code
    /// verifies. Issues recovery codes, revokes the user's other sessions
    /// and re-keys the current one.
    ///
    /// # Parameters:
    /// - `current`: the signed-in session (in sudo mode).
    /// - `code`: a code from the app.
    ///
    /// # Returns
    /// The recovery codes and the re-keyed session.
    ///
    /// # Errors
    /// `Ok(Err(..))` for a refused change; `Err` on store failure.
    pub async fn enable_two_factor(&self, current: &CurrentSession, code: &str) -> Result<Result<TwoFactorEnabled, TwoFactorError>, StorageError> {
        let user = current.account.id;
        let Some(mut record) = self.ports.store().two_factor(user).await? else { return Ok(Err(TwoFactorError::WrongState)) };
        if record.enabled_at.is_some() {
            return Ok(Err(TwoFactorError::WrongState));
        }
        if !self.check_code(&record.otp_secret, user, code).await? {
            return Ok(Err(TwoFactorError::InvalidCode));
        }
        let recovery = RecoveryCodes::generate();
        self.ports.store().set_recovery_codes(user, &recovery.hashes).await?;
        record.enabled_at = Some(self.now());
        record.last_step = self.ports.store().two_factor(user).await?.and_then(|r| r.last_step);
        self.ports.store().put_two_factor(record).await?;
        self.ports.store().revoke_user_sessions(user, Some(current.session.id), self.now()).await?;
        match self.rotate(current, None).await? {
            Some(issued) => Ok(Ok(TwoFactorEnabled { recovery, issued })),
            None => Ok(Err(TwoFactorError::SessionGone)),
        }
    }

    /// Turns two-factor authentication off, revoking the user's other
    /// sessions and re-keying the current one.
    ///
    /// # Parameters:
    /// - `current`: the signed-in session (in sudo mode).
    ///
    /// # Returns
    /// The re-keyed session.
    ///
    /// # Errors
    /// `Ok(Err(..))` for a refused change; `Err` on store failure.
    pub async fn disable_two_factor(&self, current: &CurrentSession) -> Result<Result<IssuedSession, TwoFactorError>, StorageError> {
        let user = current.account.id;
        if self.ports.store().two_factor(user).await?.is_none() {
            return Ok(Err(TwoFactorError::WrongState));
        }
        self.ports.store().delete_two_factor(user).await?;
        self.ports.store().delete_pending_for_user(user).await?;
        self.ports.store().revoke_user_sessions(user, Some(current.session.id), self.now()).await?;
        Ok(self.rotate(current, None).await?.ok_or(TwoFactorError::SessionGone))
    }

    /// Replaces the recovery codes (the old ones stop working).
    ///
    /// # Parameters:
    /// - `current`: the signed-in session (in sudo mode).
    ///
    /// # Returns
    /// The new codes, shown once.
    ///
    /// # Errors
    /// `Ok(Err(WrongState))` without two-factor; `Err` on store failure.
    pub async fn regenerate_recovery_codes(&self, current: &CurrentSession) -> Result<Result<RecoveryCodes, TwoFactorError>, StorageError> {
        let user = current.account.id;
        if !self.two_factor_enabled(user).await? {
            return Ok(Err(TwoFactorError::WrongState));
        }
        let recovery = RecoveryCodes::generate();
        self.ports.store().set_recovery_codes(user, &recovery.hashes).await?;
        Ok(Ok(recovery))
    }
}
