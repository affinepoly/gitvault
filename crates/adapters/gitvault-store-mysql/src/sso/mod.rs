//! MySQL implementations of the SSO sign-in ports of `gitvault-sso`
//! (`LoginStateStore`, `RecoveryCodeStore`, `OidcProviderStore`), over the
//! tables of `schemas/sso/0001_sso.sql` (repository root), and of its
//! `SsoStore` over the legacy SAML tables ([`saml`]).
//!
//! Single use is decided by the database: taking a pending request and
//! redeeming a recovery code are `DELETE`s whose affected-row count
//! decides, and claiming an assertion id is an `INSERT` that a duplicate
//! key refuses (after expired keys are swept).

use gitvault_core::error::StorageError;
use gitvault_sso::ids::{BusinessId, OrgId, ProviderTarget};
use gitvault_sso::login::{LoginStateStore, PendingSsoRequest, SsoProtocol};
use gitvault_sso::oidc::{OidcProvider, OidcProviderStore};
use gitvault_sso::recovery::RecoveryCodeStore;
use sqlx::mysql::MySqlRow;
use sqlx::{MySqlPool, Row};

use crate::map_error;

pub mod saml;

pub use saml::MysqlSsoStore;

/// The SSO sign-in stores in MySQL.
#[derive(Clone)]
pub struct MysqlSsoLogin {
    pool: MySqlPool,
}

impl MysqlSsoLogin {
    /// A store over a pool.
    ///
    /// # Parameters:
    /// - `pool`: a pool on the database holding the SSO tables.
    ///
    /// # Returns
    /// The store.
    pub fn new(pool: MySqlPool) -> Self {
        Self { pool }
    }

    fn target(t: ProviderTarget) -> (u8, u64) {
        match t {
            ProviderTarget::Org(o) => (0, o.0),
            ProviderTarget::Business(b) => (1, b.0),
        }
    }

    fn text(row: &MySqlRow, col: &str) -> Result<Option<String>, StorageError> {
        let raw: Option<Vec<u8>> = row.try_get(col).map_err(|e| map_error(&e, "sso"))?;
        raw.map(|v| String::from_utf8(v).map_err(|_| StorageError::Other(format!("{col}: not UTF-8")))).transpose()
    }

    fn required(row: &MySqlRow, col: &str) -> Result<String, StorageError> {
        Self::text(row, col)?.ok_or_else(|| StorageError::Other(format!("{col}: NULL")))
    }

    fn request(row: &MySqlRow) -> Result<PendingSsoRequest, StorageError> {
        let get_u = |c: &str| -> Result<u64, StorageError> { row.try_get::<u64, _>(c).map_err(|e| map_error(&e, "sso_pending_requests")) };
        let protocol = match row.try_get::<u8, _>("protocol").map_err(|e| map_error(&e, "sso_pending_requests"))? {
            0 => SsoProtocol::Saml,
            1 => SsoProtocol::Oidc,
            n => return Err(StorageError::Other(format!("sso_pending_requests.protocol {n}"))),
        };
        let target = match row.try_get::<u8, _>("target_type").map_err(|e| map_error(&e, "sso_pending_requests"))? {
            0 => ProviderTarget::Org(OrgId(get_u("target_id")?)),
            1 => ProviderTarget::Business(BusinessId(get_u("target_id")?)),
            n => return Err(StorageError::Other(format!("sso_pending_requests.target_type {n}"))),
        };
        Ok(PendingSsoRequest {
            protocol,
            state_hash: Self::required(row, "state_hash")?,
            browser_hash: Self::required(row, "browser_hash")?,
            request_id: Self::text(row, "request_id")?,
            nonce_hash: Self::text(row, "nonce_hash")?,
            code_verifier: Self::text(row, "code_verifier")?,
            target,
            return_to: Self::text(row, "return_to")?,
            expires_at: row.try_get("expires_at").map_err(|e| map_error(&e, "sso_pending_requests"))?,
        })
    }
}

impl LoginStateStore for MysqlSsoLogin {
    async fn put_request(&self, r: PendingSsoRequest) -> Result<(), StorageError> {
        let (tt, tid) = Self::target(r.target);
        let protocol: u8 = match r.protocol {
            SsoProtocol::Saml => 0,
            SsoProtocol::Oidc => 1,
        };
        // Expired requests go first, so abandoned sign-ins do not pile up.
        sqlx::query("DELETE FROM sso_pending_requests WHERE expires_at < ? LIMIT 100")
            .bind(r.expires_at - 7200)
            .execute(&self.pool)
            .await
            .map_err(|e| map_error(&e, "sso_pending_requests"))?;
        sqlx::query(
            "INSERT INTO sso_pending_requests \
             (state_hash, protocol, browser_hash, request_id, nonce_hash, code_verifier, target_type, target_id, return_to, expires_at) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(r.state_hash.as_bytes())
        .bind(protocol)
        .bind(r.browser_hash.as_bytes())
        .bind(r.request_id.as_deref().map(str::as_bytes))
        .bind(r.nonce_hash.as_deref().map(str::as_bytes))
        .bind(r.code_verifier.as_deref().map(str::as_bytes))
        .bind(tt)
        .bind(tid)
        .bind(r.return_to.as_deref().map(str::as_bytes))
        .bind(r.expires_at)
        .execute(&self.pool)
        .await
        .map_err(|e| map_error(&e, "sso_pending_requests"))?;
        Ok(())
    }

    async fn take_request(&self, state_hash: &str) -> Result<Option<PendingSsoRequest>, StorageError> {
        let mut tx = self.pool.begin().await.map_err(|e| map_error(&e, "sso_pending_requests"))?;
        let row = sqlx::query("SELECT * FROM sso_pending_requests WHERE state_hash = ? FOR UPDATE")
            .bind(state_hash.as_bytes())
            .fetch_optional(&mut *tx)
            .await
            .map_err(|e| map_error(&e, "sso_pending_requests"))?;
        let Some(row) = row else { return Ok(None) };
        let deleted = sqlx::query("DELETE FROM sso_pending_requests WHERE state_hash = ?")
            .bind(state_hash.as_bytes())
            .execute(&mut *tx)
            .await
            .map_err(|e| map_error(&e, "sso_pending_requests"))?;
        if deleted.rows_affected() != 1 {
            return Ok(None);
        }
        let request = Self::request(&row)?;
        tx.commit().await.map_err(|e| map_error(&e, "sso_pending_requests"))?;
        Ok(Some(request))
    }

    async fn claim_assertion(&self, key: &str, until: i64, now: i64) -> Result<bool, StorageError> {
        sqlx::query("DELETE FROM sso_assertion_replays WHERE expires_at <= ? LIMIT 100")
            .bind(now)
            .execute(&self.pool)
            .await
            .map_err(|e| map_error(&e, "sso_assertion_replays"))?;
        let r = sqlx::query("INSERT IGNORE INTO sso_assertion_replays (assertion_key, expires_at) VALUES (?, ?)")
            .bind(key.as_bytes())
            .bind(until)
            .execute(&self.pool)
            .await
            .map_err(|e| map_error(&e, "sso_assertion_replays"))?;
        Ok(r.rows_affected() == 1)
    }
}

impl RecoveryCodeStore for MysqlSsoLogin {
    async fn replace_codes(&self, target: ProviderTarget, hashes: Vec<String>) -> Result<(), StorageError> {
        let (tt, tid) = Self::target(target);
        let mut tx = self.pool.begin().await.map_err(|e| map_error(&e, "sso_recovery_codes"))?;
        sqlx::query("DELETE FROM sso_recovery_codes WHERE target_type = ? AND target_id = ?")
            .bind(tt)
            .bind(tid)
            .execute(&mut *tx)
            .await
            .map_err(|e| map_error(&e, "sso_recovery_codes"))?;
        for h in &hashes {
            sqlx::query("INSERT IGNORE INTO sso_recovery_codes (target_type, target_id, code_hash) VALUES (?, ?, ?)")
                .bind(tt)
                .bind(tid)
                .bind(h.as_bytes())
                .execute(&mut *tx)
                .await
                .map_err(|e| map_error(&e, "sso_recovery_codes"))?;
        }
        tx.commit().await.map_err(|e| map_error(&e, "sso_recovery_codes"))
    }

    async fn redeem_code<'a>(&'a self, target: ProviderTarget, hash: &'a str) -> Result<bool, StorageError> {
        let (tt, tid) = Self::target(target);
        let r = sqlx::query("DELETE FROM sso_recovery_codes WHERE target_type = ? AND target_id = ? AND code_hash = ?")
            .bind(tt)
            .bind(tid)
            .bind(hash.as_bytes())
            .execute(&self.pool)
            .await
            .map_err(|e| map_error(&e, "sso_recovery_codes"))?;
        Ok(r.rows_affected() == 1)
    }

    async fn remaining_codes(&self, target: ProviderTarget) -> Result<usize, StorageError> {
        let (tt, tid) = Self::target(target);
        let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM sso_recovery_codes WHERE target_type = ? AND target_id = ?")
            .bind(tt)
            .bind(tid)
            .fetch_one(&self.pool)
            .await
            .map_err(|e| map_error(&e, "sso_recovery_codes"))?;
        Ok(usize::try_from(n).unwrap_or(0))
    }
}

impl OidcProviderStore for MysqlSsoLogin {
    async fn oidc_provider(&self, business: BusinessId) -> Result<Option<OidcProvider>, StorageError> {
        let row = sqlx::query("SELECT * FROM business_oidc_providers WHERE business_id = ?")
            .bind(business.0)
            .fetch_optional(&self.pool)
            .await
            .map_err(|e| map_error(&e, "business_oidc_providers"))?;
        let Some(row) = row else { return Ok(None) };
        let get_i = |c: &str| -> Result<i64, StorageError> { row.try_get(c).map_err(|e| map_error(&e, "business_oidc_providers")) };
        Ok(Some(OidcProvider {
            business,
            issuer: Self::required(&row, "issuer")?,
            client_id: Self::required(&row, "client_id")?,
            client_secret: row.try_get("client_secret").map_err(|e| map_error(&e, "business_oidc_providers"))?,
            subject_claim: Self::required(&row, "subject_claim")?,
            created_at: get_i("created_at")?,
            updated_at: get_i("updated_at")?,
        }))
    }

    async fn save_oidc_provider(&self, p: OidcProvider) -> Result<(), StorageError> {
        sqlx::query(
            "INSERT INTO business_oidc_providers (business_id, issuer, client_id, client_secret, subject_claim, created_at, updated_at) \
             VALUES (?, ?, ?, ?, ?, ?, ?) \
             ON DUPLICATE KEY UPDATE issuer = VALUES(issuer), client_id = VALUES(client_id), client_secret = VALUES(client_secret), \
             subject_claim = VALUES(subject_claim), updated_at = VALUES(updated_at)",
        )
        .bind(p.business.0)
        .bind(p.issuer.as_bytes())
        .bind(p.client_id.as_bytes())
        .bind(p.client_secret.as_deref())
        .bind(p.subject_claim.as_bytes())
        .bind(p.created_at)
        .bind(p.updated_at)
        .execute(&self.pool)
        .await
        .map_err(|e| map_error(&e, "business_oidc_providers"))?;
        Ok(())
    }

    async fn delete_oidc_provider(&self, business: BusinessId) -> Result<bool, StorageError> {
        let r = sqlx::query("DELETE FROM business_oidc_providers WHERE business_id = ?")
            .bind(business.0)
            .execute(&self.pool)
            .await
            .map_err(|e| map_error(&e, "business_oidc_providers"))?;
        Ok(r.rows_affected() == 1)
    }
}
