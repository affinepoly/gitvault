//! Row decoding for the sign-in tables. Text columns are `varbinary`, so
//! they are read as bytes and checked as UTF-8.

use gitvault_core::error::StorageError;
use gitvault_signin::limits::Counter;
use gitvault_signin::model::{Passkey, PendingSignIn, ResetToken, TwoFactorRecord, WebSession};
use sqlx::mysql::MySqlRow;
use sqlx::Row;

use crate::map_error;

/// Decoders, one per table.
pub(super) struct Rows;

impl Rows {
    /// A `varbinary` column as text.
    pub(super) fn text(r: &MySqlRow, col: &str, table: &'static str) -> Result<String, StorageError> {
        let bytes: Vec<u8> = r.try_get(col).map_err(|e| map_error(&e, table))?;
        String::from_utf8(bytes).map_err(|_| StorageError::Other(format!("{table}.{col} is not UTF-8")))
    }

    fn get<'r, T: sqlx::Decode<'r, sqlx::MySql> + sqlx::Type<sqlx::MySql>>(r: &'r MySqlRow, col: &str, table: &'static str) -> Result<T, StorageError> {
        r.try_get(col).map_err(|e| map_error(&e, table))
    }

    pub(super) fn session(r: &MySqlRow) -> Result<WebSession, StorageError> {
        const T: &str = "user_sessions";
        Ok(WebSession {
            id: Self::get(r, "id", T)?,
            user_id: Self::get(r, "user_id", T)?,
            hashed_key: Self::text(r, "hashed_key", T)?,
            created_at: Self::get(r, "created_at", T)?,
            accessed_at: Self::get(r, "accessed_at", T)?,
            expires_at: Self::get(r, "expires_at", T)?,
            sudo_until: Self::get(r, "sudo_until", T)?,
            revoked_at: Self::get(r, "revoked_at", T)?,
            two_factor_verified: Self::get(r, "two_factor_verified", T)?,
            ip: Self::text(r, "ip", T)?,
            last_ip: Self::text(r, "last_ip", T)?,
            user_agent: Self::text(r, "user_agent", T)?,
        })
    }

    pub(super) fn pending(r: &MySqlRow) -> Result<PendingSignIn, StorageError> {
        const T: &str = "pending_sign_ins";
        let return_to: Option<Vec<u8>> = Self::get(r, "return_to", T)?;
        Ok(PendingSignIn {
            id: Self::get(r, "id", T)?,
            user_id: Self::get(r, "user_id", T)?,
            hashed_handle: Self::text(r, "hashed_handle", T)?,
            created_at: Self::get(r, "created_at", T)?,
            expires_at: Self::get(r, "expires_at", T)?,
            failures: Self::get(r, "failures", T)?,
            return_to: return_to.and_then(|b| String::from_utf8(b).ok()),
        })
    }

    pub(super) fn reset(r: &MySqlRow) -> Result<ResetToken, StorageError> {
        const T: &str = "password_reset_tokens";
        Ok(ResetToken {
            id: Self::get(r, "id", T)?,
            user_id: Self::get(r, "user_id", T)?,
            hashed_token: Self::text(r, "hashed_token", T)?,
            created_at: Self::get(r, "created_at", T)?,
            expires_at: Self::get(r, "expires_at", T)?,
        })
    }

    pub(super) fn two_factor(r: &MySqlRow) -> Result<TwoFactorRecord, StorageError> {
        const T: &str = "two_factor_credentials";
        Ok(TwoFactorRecord {
            user_id: Self::get(r, "user_id", T)?,
            otp_secret: Self::get(r, "otp_secret", T)?,
            enabled_at: Self::get(r, "enabled_at", T)?,
            last_step: Self::get(r, "last_step", T)?,
        })
    }

    pub(super) fn passkey(r: &MySqlRow) -> Result<Passkey, StorageError> {
        const T: &str = "passkeys";
        Ok(Passkey {
            id: Self::get(r, "id", T)?,
            user_id: Self::get(r, "user_id", T)?,
            nickname: Self::text(r, "nickname", T)?,
            credential_id: Self::text(r, "credential_id", T)?,
            created_at: Self::get(r, "created_at", T)?,
        })
    }

    pub(super) fn counter(r: &MySqlRow) -> Result<Counter, StorageError> {
        const T: &str = "sign_in_counters";
        Ok(Counter {
            count: Self::get(r, "count", T)?,
            window_start: Self::get(r, "window_start", T)?,
            banned_until: Self::get(r, "banned_until", T)?,
        })
    }
}
