//! MySQL implementation of `gitvault_signin::SignInStore`, over the tables
//! of `schemas/signin/0001_signin.sql` (repository root).
//!
//! Every method that must be atomic is one statement or one transaction:
//! claiming a TOTP step and consuming a recovery code are conditional
//! `UPDATE`s, taking a pending sign-in or a reset token is a `DELETE` whose
//! affected-row count decides, and counter hits lock their row
//! (`SELECT ... FOR UPDATE`) before writing.

mod rows;

use gitvault_core::error::StorageError;
use gitvault_signin::limits::{Counter, Limit};
use gitvault_signin::model::{Passkey, PendingSignIn, ResetToken, TwoFactorRecord, WebSession};
use gitvault_signin::SignInStore;
use sqlx::mysql::MySqlRow;
use sqlx::{MySqlPool, Row};

use crate::map_error;
use rows::Rows;

/// The sign-in store in MySQL.
#[derive(Clone)]
pub struct MysqlSignInStore {
    pool: MySqlPool,
}

impl MysqlSignInStore {
    /// A store over a pool.
    ///
    /// # Parameters:
    /// - `pool`: a pool on the database holding the sign-in tables.
    ///
    /// # Returns
    /// The store.
    pub fn new(pool: MySqlPool) -> Self {
        Self { pool }
    }

    async fn sessions_where(&self, sql: &'static str, id: u64) -> Result<Vec<WebSession>, StorageError> {
        let rows = sqlx::query(sql).bind(id).fetch_all(&self.pool).await.map_err(|e| map_error(&e, "user_sessions"))?;
        rows.iter().map(Rows::session).collect()
    }

    /// One counted attempt, as `Counter::hit` computes it, in one upsert:
    /// MySQL applies the assignments left to right, so `banned_until` and
    /// `count` see the old window. The row lock taken by the upsert is
    /// held until commit, so the read returns this attempt's result.
    async fn hit_once(&self, key: &str, limit: &Limit, now: u64) -> Result<Counter, sqlx::Error> {
        let mut tx = self.pool.begin().await?;
        sqlx::query(
            "INSERT INTO sign_in_counters (counter_key, count, window_start, banned_until) \
             VALUES (?, 1, ?, IF(1 >= ?, ? + ?, NULL)) \
             ON DUPLICATE KEY UPDATE \
             banned_until = IF(IF(? >= window_start + ?, 1, count + 1) >= ?, ? + ?, banned_until), \
             count = IF(? >= window_start + ?, 1, count + 1), \
             window_start = IF(? >= window_start + ?, ?, window_start)",
        )
        .bind(key.as_bytes())
        .bind(now)
        .bind(limit.max)
        .bind(now)
        .bind(limit.ban_secs)
        .bind(now)
        .bind(limit.window_secs)
        .bind(limit.max)
        .bind(now)
        .bind(limit.ban_secs)
        .bind(now)
        .bind(limit.window_secs)
        .bind(now)
        .bind(limit.window_secs)
        .bind(now)
        .execute(&mut *tx)
        .await?;
        let row: MySqlRow = sqlx::query("SELECT count, window_start, banned_until FROM sign_in_counters WHERE counter_key = ?")
            .bind(key.as_bytes())
            .fetch_one(&mut *tx)
            .await?;
        tx.commit().await?;
        Rows::counter(&row).map_err(|e| sqlx::Error::Protocol(format!("{e:?}")))
    }

    /// Whether MySQL chose this transaction as a deadlock victim (1213) or
    /// timed it out waiting for a lock (1205).
    fn deadlocked(e: &sqlx::Error) -> bool {
        match e {
            sqlx::Error::Database(db) => db
                .try_downcast_ref::<sqlx::mysql::MySqlDatabaseError>()
                .is_some_and(|m| matches!(m.number(), 1213 | 1205)),
            _ => false,
        }
    }

    async fn affected(&self, q: sqlx::query::Query<'_, sqlx::MySql, sqlx::mysql::MySqlArguments>, table: &'static str) -> Result<u64, StorageError> {
        Ok(q.execute(&self.pool).await.map_err(|e| map_error(&e, table))?.rows_affected())
    }
}

/// Columns of `user_sessions`, in [`Rows::session`] order.
const SESSION_COLUMNS: &str =
    "id, user_id, hashed_key, created_at, accessed_at, expires_at, sudo_until, revoked_at, two_factor_verified, ip, last_ip, user_agent";

impl SignInStore for MysqlSignInStore {
    async fn password_hash(&self, user: u64) -> Result<Option<String>, StorageError> {
        let row = sqlx::query("SELECT password_hash FROM user_password_hashes WHERE user_id = ?")
            .bind(user)
            .fetch_optional(&self.pool)
            .await
            .map_err(|e| map_error(&e, "user_password_hashes"))?;
        row.map(|r| Rows::text(&r, "password_hash", "user_password_hashes")).transpose()
    }

    async fn set_password_hash(&self, user: u64, hash: &str, now: u64) -> Result<(), StorageError> {
        sqlx::query(
            "INSERT INTO user_password_hashes (user_id, password_hash, updated_at) VALUES (?, ?, ?) \
             ON DUPLICATE KEY UPDATE password_hash = VALUES(password_hash), updated_at = VALUES(updated_at)",
        )
        .bind(user)
        .bind(hash.as_bytes())
        .bind(now)
        .execute(&self.pool)
        .await
        .map_err(|e| map_error(&e, "user_password_hashes"))?;
        Ok(())
    }

    async fn insert_session(&self, mut session: WebSession) -> Result<WebSession, StorageError> {
        let r = sqlx::query(
            "INSERT INTO user_sessions (user_id, hashed_key, created_at, accessed_at, expires_at, sudo_until, revoked_at, \
             two_factor_verified, ip, last_ip, user_agent) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(session.user_id)
        .bind(session.hashed_key.as_bytes())
        .bind(session.created_at)
        .bind(session.accessed_at)
        .bind(session.expires_at)
        .bind(session.sudo_until)
        .bind(session.revoked_at)
        .bind(session.two_factor_verified)
        .bind(session.ip.as_bytes())
        .bind(session.last_ip.as_bytes())
        .bind(session.user_agent.as_bytes())
        .execute(&self.pool)
        .await
        .map_err(|e| map_error(&e, "user_sessions"))?;
        session.id = r.last_insert_id();
        Ok(session)
    }

    async fn session_by_key(&self, hashed_key: &str) -> Result<Option<WebSession>, StorageError> {
        let sql = format!("SELECT {SESSION_COLUMNS} FROM user_sessions WHERE hashed_key = ?");
        let row = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(hashed_key.as_bytes())
            .fetch_optional(&self.pool)
            .await
            .map_err(|e| map_error(&e, "user_sessions"))?;
        row.as_ref().map(Rows::session).transpose()
    }

    async fn session(&self, id: u64) -> Result<Option<WebSession>, StorageError> {
        Ok(self
            .sessions_where(
                "SELECT id, user_id, hashed_key, created_at, accessed_at, expires_at, sudo_until, revoked_at, two_factor_verified, \
                 ip, last_ip, user_agent FROM user_sessions WHERE id = ?",
                id,
            )
            .await?
            .pop())
    }

    async fn sessions_for_user(&self, user: u64) -> Result<Vec<WebSession>, StorageError> {
        self.sessions_where(
            "SELECT id, user_id, hashed_key, created_at, accessed_at, expires_at, sudo_until, revoked_at, two_factor_verified, \
             ip, last_ip, user_agent FROM user_sessions WHERE user_id = ? ORDER BY created_at DESC, id DESC",
            user,
        )
        .await
    }

    async fn touch_session(&self, id: u64, now: u64, ip: &str) -> Result<(), StorageError> {
        let q = sqlx::query("UPDATE user_sessions SET accessed_at = ?, last_ip = ? WHERE id = ?").bind(now).bind(ip.as_bytes()).bind(id);
        self.affected(q, "user_sessions").await.map(|_| ())
    }

    async fn rotate_session(&self, id: u64, new_hashed_key: &str, sudo_until: Option<u64>) -> Result<bool, StorageError> {
        let q = sqlx::query(
            "UPDATE user_sessions SET hashed_key = ?, sudo_until = COALESCE(?, sudo_until) WHERE id = ? AND revoked_at IS NULL",
        )
        .bind(new_hashed_key.as_bytes())
        .bind(sudo_until)
        .bind(id);
        Ok(self.affected(q, "user_sessions").await? == 1)
    }

    async fn extend_sudo(&self, id: u64, sudo_until: u64) -> Result<(), StorageError> {
        let q = sqlx::query("UPDATE user_sessions SET sudo_until = ? WHERE id = ? AND revoked_at IS NULL").bind(sudo_until).bind(id);
        self.affected(q, "user_sessions").await.map(|_| ())
    }

    async fn revoke_session(&self, id: u64, now: u64) -> Result<bool, StorageError> {
        let q = sqlx::query("UPDATE user_sessions SET revoked_at = ? WHERE id = ? AND revoked_at IS NULL").bind(now).bind(id);
        Ok(self.affected(q, "user_sessions").await? == 1)
    }

    async fn revoke_user_sessions(&self, user: u64, except: Option<u64>, now: u64) -> Result<u64, StorageError> {
        let q = sqlx::query("UPDATE user_sessions SET revoked_at = ? WHERE user_id = ? AND revoked_at IS NULL AND id <> ?")
            .bind(now)
            .bind(user)
            // Ids start at 1, so 0 keeps nothing back.
            .bind(except.unwrap_or(0));
        self.affected(q, "user_sessions").await
    }

    async fn insert_pending(&self, mut pending: PendingSignIn) -> Result<PendingSignIn, StorageError> {
        let r = sqlx::query(
            "INSERT INTO pending_sign_ins (user_id, hashed_handle, created_at, expires_at, failures, return_to) VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(pending.user_id)
        .bind(pending.hashed_handle.as_bytes())
        .bind(pending.created_at)
        .bind(pending.expires_at)
        .bind(pending.failures)
        .bind(pending.return_to.as_deref().map(str::as_bytes))
        .execute(&self.pool)
        .await
        .map_err(|e| map_error(&e, "pending_sign_ins"))?;
        pending.id = r.last_insert_id();
        Ok(pending)
    }

    async fn pending_by_handle(&self, hashed_handle: &str) -> Result<Option<PendingSignIn>, StorageError> {
        let row = sqlx::query(
            "SELECT id, user_id, hashed_handle, created_at, expires_at, failures, return_to FROM pending_sign_ins WHERE hashed_handle = ?",
        )
        .bind(hashed_handle.as_bytes())
        .fetch_optional(&self.pool)
        .await
        .map_err(|e| map_error(&e, "pending_sign_ins"))?;
        row.as_ref().map(Rows::pending).transpose()
    }

    async fn fail_pending(&self, id: u64) -> Result<u32, StorageError> {
        let map = |e: sqlx::Error| map_error(&e, "pending_sign_ins");
        let mut tx = self.pool.begin().await.map_err(map)?;
        sqlx::query("UPDATE pending_sign_ins SET failures = failures + 1 WHERE id = ?").bind(id).execute(&mut *tx).await.map_err(map)?;
        let row = sqlx::query("SELECT failures FROM pending_sign_ins WHERE id = ?").bind(id).fetch_optional(&mut *tx).await.map_err(map)?;
        tx.commit().await.map_err(map)?;
        match row {
            Some(r) => r.try_get::<u32, _>("failures").map_err(map),
            None => Ok(0),
        }
    }

    async fn take_pending(&self, id: u64) -> Result<bool, StorageError> {
        Ok(self.affected(sqlx::query("DELETE FROM pending_sign_ins WHERE id = ?").bind(id), "pending_sign_ins").await? == 1)
    }

    async fn delete_pending_for_user(&self, user: u64) -> Result<(), StorageError> {
        self.affected(sqlx::query("DELETE FROM pending_sign_ins WHERE user_id = ?").bind(user), "pending_sign_ins").await.map(|_| ())
    }

    async fn replace_reset_token(&self, mut token: ResetToken) -> Result<ResetToken, StorageError> {
        let map = |e: sqlx::Error| map_error(&e, "password_reset_tokens");
        let mut tx = self.pool.begin().await.map_err(map)?;
        sqlx::query("DELETE FROM password_reset_tokens WHERE user_id = ?").bind(token.user_id).execute(&mut *tx).await.map_err(map)?;
        let r = sqlx::query("INSERT INTO password_reset_tokens (user_id, hashed_token, created_at, expires_at) VALUES (?, ?, ?, ?)")
            .bind(token.user_id)
            .bind(token.hashed_token.as_bytes())
            .bind(token.created_at)
            .bind(token.expires_at)
            .execute(&mut *tx)
            .await
            .map_err(map)?;
        tx.commit().await.map_err(map)?;
        token.id = r.last_insert_id();
        Ok(token)
    }

    async fn reset_token(&self, hashed_token: &str) -> Result<Option<ResetToken>, StorageError> {
        let row = sqlx::query("SELECT id, user_id, hashed_token, created_at, expires_at FROM password_reset_tokens WHERE hashed_token = ?")
            .bind(hashed_token.as_bytes())
            .fetch_optional(&self.pool)
            .await
            .map_err(|e| map_error(&e, "password_reset_tokens"))?;
        row.as_ref().map(Rows::reset).transpose()
    }

    async fn mark_reset_two_factor(&self, id: u64, now: u64) -> Result<(), StorageError> {
        let q = sqlx::query("UPDATE password_reset_tokens SET two_factor_at = ? WHERE id = ?").bind(now).bind(id);
        self.affected(q, "password_reset_tokens").await.map(|_| ())
    }

    async fn reset_two_factor_at(&self, id: u64) -> Result<Option<u64>, StorageError> {
        let row = sqlx::query("SELECT two_factor_at FROM password_reset_tokens WHERE id = ?")
            .bind(id)
            .fetch_optional(&self.pool)
            .await
            .map_err(|e| map_error(&e, "password_reset_tokens"))?;
        match row {
            Some(r) => r.try_get::<Option<u64>, _>("two_factor_at").map_err(|e| map_error(&e, "password_reset_tokens")),
            None => Ok(None),
        }
    }

    async fn take_reset_token(&self, id: u64) -> Result<bool, StorageError> {
        Ok(self.affected(sqlx::query("DELETE FROM password_reset_tokens WHERE id = ?").bind(id), "password_reset_tokens").await? == 1)
    }

    async fn delete_reset_tokens(&self, user: u64) -> Result<(), StorageError> {
        let q = sqlx::query("DELETE FROM password_reset_tokens WHERE user_id = ?").bind(user);
        self.affected(q, "password_reset_tokens").await.map(|_| ())
    }

    async fn two_factor(&self, user: u64) -> Result<Option<TwoFactorRecord>, StorageError> {
        let row = sqlx::query("SELECT user_id, otp_secret, enabled_at, last_step FROM two_factor_credentials WHERE user_id = ?")
            .bind(user)
            .fetch_optional(&self.pool)
            .await
            .map_err(|e| map_error(&e, "two_factor_credentials"))?;
        row.as_ref().map(Rows::two_factor).transpose()
    }

    async fn put_two_factor(&self, record: TwoFactorRecord) -> Result<(), StorageError> {
        sqlx::query(
            "INSERT INTO two_factor_credentials (user_id, otp_secret, enabled_at, last_step) VALUES (?, ?, ?, ?) \
             ON DUPLICATE KEY UPDATE otp_secret = VALUES(otp_secret), enabled_at = VALUES(enabled_at), last_step = VALUES(last_step)",
        )
        .bind(record.user_id)
        .bind(&record.otp_secret)
        .bind(record.enabled_at)
        .bind(record.last_step)
        .execute(&self.pool)
        .await
        .map_err(|e| map_error(&e, "two_factor_credentials"))?;
        Ok(())
    }

    async fn delete_two_factor(&self, user: u64) -> Result<(), StorageError> {
        let map = |e: sqlx::Error| map_error(&e, "two_factor_credentials");
        let mut tx = self.pool.begin().await.map_err(map)?;
        sqlx::query("DELETE FROM two_factor_credentials WHERE user_id = ?").bind(user).execute(&mut *tx).await.map_err(map)?;
        sqlx::query("DELETE FROM two_factor_recovery_codes WHERE user_id = ?").bind(user).execute(&mut *tx).await.map_err(map)?;
        tx.commit().await.map_err(map)
    }

    async fn claim_totp_step(&self, user: u64, step: u64) -> Result<bool, StorageError> {
        let q = sqlx::query("UPDATE two_factor_credentials SET last_step = ? WHERE user_id = ? AND (last_step IS NULL OR last_step < ?)")
            .bind(step)
            .bind(user)
            .bind(step);
        Ok(self.affected(q, "two_factor_credentials").await? == 1)
    }

    async fn set_recovery_codes(&self, user: u64, hashes: &[String]) -> Result<(), StorageError> {
        let map = |e: sqlx::Error| map_error(&e, "two_factor_recovery_codes");
        let mut tx = self.pool.begin().await.map_err(map)?;
        sqlx::query("DELETE FROM two_factor_recovery_codes WHERE user_id = ?").bind(user).execute(&mut *tx).await.map_err(map)?;
        for h in hashes {
            sqlx::query("INSERT INTO two_factor_recovery_codes (user_id, hashed_code) VALUES (?, ?)")
                .bind(user)
                .bind(h.as_bytes())
                .execute(&mut *tx)
                .await
                .map_err(map)?;
        }
        tx.commit().await.map_err(map)
    }

    async fn consume_recovery_code(&self, user: u64, hash: &str, now: u64) -> Result<bool, StorageError> {
        let q = sqlx::query("UPDATE two_factor_recovery_codes SET used_at = ? WHERE user_id = ? AND hashed_code = ? AND used_at IS NULL LIMIT 1")
            .bind(now)
            .bind(user)
            .bind(hash.as_bytes());
        Ok(self.affected(q, "two_factor_recovery_codes").await? == 1)
    }

    async fn recovery_codes_left(&self, user: u64) -> Result<u32, StorageError> {
        let r = sqlx::query("SELECT COUNT(*) AS n FROM two_factor_recovery_codes WHERE user_id = ? AND used_at IS NULL")
            .bind(user)
            .fetch_one(&self.pool)
            .await
            .map_err(|e| map_error(&e, "two_factor_recovery_codes"))?;
        let n: i64 = r.try_get("n").map_err(|e| map_error(&e, "two_factor_recovery_codes"))?;
        Ok(u32::try_from(n).unwrap_or(u32::MAX))
    }

    async fn passkeys(&self, user: u64) -> Result<Vec<Passkey>, StorageError> {
        let rows = sqlx::query("SELECT id, user_id, nickname, credential_id, created_at FROM passkeys WHERE user_id = ? ORDER BY id")
            .bind(user)
            .fetch_all(&self.pool)
            .await
            .map_err(|e| map_error(&e, "passkeys"))?;
        rows.iter().map(Rows::passkey).collect()
    }

    async fn insert_passkey(&self, mut key: Passkey) -> Result<Passkey, StorageError> {
        let r = sqlx::query("INSERT INTO passkeys (user_id, nickname, credential_id, created_at) VALUES (?, ?, ?, ?)")
            .bind(key.user_id)
            .bind(key.nickname.as_bytes())
            .bind(key.credential_id.as_bytes())
            .bind(key.created_at)
            .execute(&self.pool)
            .await
            .map_err(|e| map_error(&e, "passkeys"))?;
        key.id = r.last_insert_id();
        Ok(key)
    }

    async fn delete_passkeys(&self, user: u64) -> Result<u64, StorageError> {
        self.affected(sqlx::query("DELETE FROM passkeys WHERE user_id = ?").bind(user), "passkeys").await
    }

    async fn counter(&self, key: &str) -> Result<Counter, StorageError> {
        let row = sqlx::query("SELECT count, window_start, banned_until FROM sign_in_counters WHERE counter_key = ?")
            .bind(key.as_bytes())
            .fetch_optional(&self.pool)
            .await
            .map_err(|e| map_error(&e, "sign_in_counters"))?;
        Ok(row.as_ref().map(Rows::counter).transpose()?.unwrap_or_default())
    }

    async fn hit(&self, key: &str, limit: &Limit, now: u64) -> Result<Counter, StorageError> {
        // A deadlock between concurrent first hits on a new key is retried;
        // a rolled-back attempt counted nothing.
        let mut attempt = 0;
        loop {
            match self.hit_once(key, limit, now).await {
                Err(e) if attempt < 3 && Self::deadlocked(&e) => attempt += 1,
                Err(e) => return Err(map_error(&e, "sign_in_counters")),
                Ok(c) => return Ok(c),
            }
        }
    }

    async fn clear_counter(&self, key: &str) -> Result<(), StorageError> {
        let q = sqlx::query("DELETE FROM sign_in_counters WHERE counter_key = ?").bind(key.as_bytes());
        self.affected(q, "sign_in_counters").await.map(|_| ())
    }
}
