//! `gitvault_auth::TokenStore` over the legacy token tables.
//!
//! # Storage mapping
//!
//! | `StoredToken` | `oauth_accesses` (authnd) | fine-grained |
//! |---|---|---|
//! | `id` | `id` | `FINE_GRAINED_ID_FLAG \| user_programmatic_accesses.id` |
//! | `actor_id` | `user_id` | `user_programmatic_accesses.user_id` |
//! | `kind` | see [`oauth_kind`] | `FineGrained` |
//! | `hashed_token`, `token_last_eight` | same columns | `programmatic_access_tokens` (new table, authnd) |
//! | `access` | `Scopes` from `raw_data` (ZSON, [`crate::credentials::legacy::decode_scopes`]) | grants: `user_/organization_programmatic_access_grants` + their `permissions` rows |
//! | `expires_at` | `expires_at_timestamp` | `programmatic_access_tokens.expires_at_timestamp` |
//! | `accessed_at` | `accessed_at` | `user_programmatic_accesses.accessed_at` |
//! | `created_at` | `created_at` | `user_programmatic_accesses.created_at` |
//! | `app_token_expiration_enabled` | `integrations.user_token_expiration` (`Integration`) or `oauth_applications.token_expiration` (`OauthApplication`); `user_token_expiration_enabled?` (integration.rb:787-789, oauth_application.rb:705-707) | `false` |
//!
//! The two id spaces overlap, so fine-grained ids carry [`FINE_GRAINED_ID_FLAG`]
//! (bit 63); `bump(id)` uses it to pick the table.
//!
//! # Revocation
//!
//! As the domain port says: a classic PAT keeps its row with
//! `expires_at_timestamp = now` (`revoke_personal_access_token!`,
//! oauth_access.rb:804-818); other `oauth_accesses` rows are deleted. A
//! fine-grained token's hash row is deleted (authnd, one transaction with the
//! row locked), then the `user_programmatic_accesses` row, its grants and the
//! grants' `permissions` rows are deleted in one `permissions` transaction.
//! The hash goes first so a failure in between leaves a dead token, never a
//! live one.
//!
//! # Last use
//!
//! `bump` runs the legacy throttled statement verbatim (`OauthAccess#bump!`,
//! oauth_access.rb:1047-1056):
//! `UPDATE oauth_accesses SET accessed_at = :accessed_at WHERE id = :id AND
//! (accessed_at < :threshold OR accessed_at IS NULL)`, threshold = now - one
//! week. Fine-grained tokens get the same guard on
//! `user_programmatic_accesses` (`LastAccessible#bump!`,
//! packages/programmatic_access/app/models/concerns/last_accessible.rb:52-60,
//! which checks `bumped_within_throttling_period?` before `update!`).
//!
//! # Sync bridge
//!
//! The port is synchronous. Calls run on the runtime handle given to
//! [`MysqlTokenStore::new`]; from inside a Tokio runtime they use
//! `block_in_place`, which requires the multi-threaded runtime.

use std::collections::BTreeMap;
use std::future::Future;

use gitvault_auth::token::{
    FineGrantedAccess, Grant, PermissionLevel, RepositorySelection, Target, ACCESS_THROTTLING_SECS,
};
use gitvault_auth::{StoreError, StoredToken, TokenAccess, TokenKind, TokenStore};
use gitvault_core::StorageError;
use sqlx::Row;

use crate::credentials::apps::permission_rows;
use crate::credentials::legacy::{self, actor_type, application_type as app_type};
use crate::credentials::{bad_data, map_error, CredentialPools};
use gitvault_apps::Level;

/// Marks a `StoredToken.id` as a `user_programmatic_accesses` id.
pub const FINE_GRAINED_ID_FLAG: u64 = 1 << 63;

#[derive(Clone)]
pub struct MysqlTokenStore {
    pools: CredentialPools,
    runtime: tokio::runtime::Handle,
}

// ---------------------------------------------------------------------------
// Rows and pure mappings
// ---------------------------------------------------------------------------

/// The `oauth_accesses` columns this store reads. No `Debug`: holds a hash.
#[derive(Clone, PartialEq, Eq)]
pub struct OauthAccessRow {
    pub id: u64,
    pub user_id: i64,
    pub application_id: i64,
    pub application_type: Option<String>,
    pub installation_type: Option<String>,
    pub raw_data: Option<Vec<u8>>,
    pub hashed_token: String,
    pub token_last_eight: Option<String>,
    pub expires_at_timestamp: Option<i64>,
    pub accessed_at: Option<String>,
    pub created_at: Option<String>,
}

/// The token kind of an `oauth_accesses` row: `application_id = 0` is a
/// classic PAT (oauth_access.rb:438-440); `Integration` is a user-to-server
/// token (:1105-1107); `OauthApplication` is an OAuth token, in the legacy
/// hex format when created before 2021-04-05.
pub fn oauth_kind(
    application_id: i64,
    application_type: Option<&str>,
    created_at: u64,
) -> Result<TokenKind, StorageError> {
    if application_id == legacy::PERSONAL_TOKENS_APPLICATION_ID {
        return Ok(TokenKind::ClassicPat);
    }
    match application_type {
        Some(app_type::INTEGRATION) => Ok(TokenKind::UserToServer),
        Some(app_type::OAUTH_APPLICATION) if created_at < legacy::PREFIXED_TOKENS_SINCE => {
            Ok(TokenKind::LegacyHex)
        }
        Some(app_type::OAUTH_APPLICATION) => Ok(TokenKind::OAuth),
        other => Err(bad_data(format!(
            "unknown oauth_accesses.application_type {other:?}"
        ))),
    }
}

fn opt_time(s: Option<&str>) -> Result<Option<u64>, StorageError> {
    s.map(legacy::parse_datetime).transpose()
}

fn unix(v: Option<i64>) -> Result<Option<u64>, StorageError> {
    v.map(|t| u64::try_from(t).map_err(|_| bad_data("negative timestamp")))
        .transpose()
}

/// `oauth_accesses` row to `StoredToken`. Rows for scoped installations
/// (`installation_type` set, `VALID_INSTALLATION_TYPES`, oauth_access.rb:23)
/// are not user tokens and give `None`.
pub fn token_from_oauth_row(
    row: OauthAccessRow,
    app_token_expiration_enabled: bool,
) -> Result<Option<StoredToken>, StorageError> {
    if row.installation_type.is_some() {
        return Ok(None);
    }
    let created_at = opt_time(row.created_at.as_deref())?.unwrap_or(0);
    Ok(Some(StoredToken {
        id: row.id,
        actor_id: u64::try_from(row.user_id).map_err(|_| bad_data("negative user_id"))?,
        kind: oauth_kind(
            row.application_id,
            row.application_type.as_deref(),
            created_at,
        )?,
        hashed_token: row.hashed_token,
        token_last_eight: row.token_last_eight.unwrap_or_default(),
        access: TokenAccess::Scopes(legacy::decode_scopes(row.raw_data.as_deref())?),
        expires_at: unix(row.expires_at_timestamp)?,
        accessed_at: opt_time(row.accessed_at.as_deref())?,
        created_at,
        app_token_expiration_enabled,
    }))
}

fn permission_level(l: Level) -> PermissionLevel {
    match l {
        Level::Read => PermissionLevel::Read,
        Level::Write => PermissionLevel::Write,
        Level::Admin => PermissionLevel::Admin,
    }
}

/// One grant from its `permissions` rows (`ProgrammaticAccessGrant::AccessLevel`).
pub fn grant_from_rows(
    target: Target,
    rows: &[legacy::PermissionRow],
) -> Result<Grant, StorageError> {
    let d = legacy::decode_permissions(rows)?;
    let (selection, ids) = if d.all_repositories {
        (RepositorySelection::All, Vec::new())
    } else if !d.repository_ids.is_empty() {
        (
            RepositorySelection::Subset,
            d.repository_ids.into_iter().collect(),
        )
    } else {
        (RepositorySelection::None, Vec::new())
    };
    let permissions: BTreeMap<String, PermissionLevel> = d
        .permissions
        .into_iter()
        .map(|(k, v)| (k, permission_level(v)))
        .collect();
    Ok(Grant {
        target,
        repository_selection: selection,
        repository_ids: ids,
        permissions,
    })
}

/// The fine-grained columns this store reads. No `Debug`: holds a hash.
#[derive(Clone, PartialEq, Eq)]
pub struct FineGrainedRow {
    pub access_id: u64,
    pub user_id: u64,
    pub hashed_token: String,
    pub token_last_eight: Option<String>,
    pub expires_at_timestamp: Option<i64>,
    pub accessed_at: Option<String>,
    pub created_at: String,
}

pub fn token_from_fine_grained(
    row: FineGrainedRow,
    grants: Vec<Grant>,
) -> Result<StoredToken, StorageError> {
    if row.access_id & FINE_GRAINED_ID_FLAG != 0 {
        return Err(bad_data("user_programmatic_accesses id too large"));
    }
    Ok(StoredToken {
        id: FINE_GRAINED_ID_FLAG | row.access_id,
        actor_id: row.user_id,
        kind: TokenKind::FineGrained,
        hashed_token: row.hashed_token,
        token_last_eight: row.token_last_eight.unwrap_or_default(),
        access: TokenAccess::FineGrained(FineGrantedAccess { grants }),
        expires_at: unix(row.expires_at_timestamp)?,
        accessed_at: opt_time(row.accessed_at.as_deref())?,
        created_at: legacy::parse_datetime(&row.created_at)?,
        app_token_expiration_enabled: false,
    })
}

/// The `bump!` threshold: `ACCESS_THROTTLING.ago.to_formatted_s(:db)`.
pub fn bump_threshold(now: u64) -> String {
    legacy::format_datetime(now.saturating_sub(ACCESS_THROTTLING_SECS))
}

/// `OauthAccess#bump!` (oauth_access.rb:1052-1055), verbatim.
pub const BUMP_OAUTH_SQL: &str =
    "UPDATE oauth_accesses SET accessed_at = ? WHERE id = ? AND (accessed_at < ? OR accessed_at IS NULL)";
/// The same guard for fine-grained tokens.
pub const BUMP_FINE_GRAINED_SQL: &str =
    "UPDATE user_programmatic_accesses SET accessed_at = ? WHERE id = ? AND (accessed_at < ? OR accessed_at IS NULL)";

fn store_error(e: StorageError) -> StoreError {
    match e {
        StorageError::Conflict { .. } => StoreError::Conflict,
        _ => StoreError::Unavailable,
    }
}

// ---------------------------------------------------------------------------
// Store
// ---------------------------------------------------------------------------

impl MysqlTokenStore {
    /// `runtime` must be the runtime the pools were created on.
    pub fn new(pools: CredentialPools, runtime: tokio::runtime::Handle) -> Self {
        Self { pools, runtime }
    }

    fn block<T>(&self, f: impl Future<Output = Result<T, StorageError>>) -> Result<T, StoreError> {
        let r = if tokio::runtime::Handle::try_current().is_ok() {
            tokio::task::block_in_place(|| self.runtime.block_on(f))
        } else {
            self.runtime.block_on(f)
        };
        r.map_err(store_error)
    }

    async fn app_token_expiration(
        &self,
        application_id: i64,
        application_type: Option<&str>,
    ) -> Result<bool, StorageError> {
        let sql = match application_type {
            _ if application_id == legacy::PERSONAL_TOKENS_APPLICATION_ID => return Ok(false),
            Some(app_type::INTEGRATION) => {
                "SELECT user_token_expiration FROM integrations WHERE id = ?"
            }
            Some(app_type::OAUTH_APPLICATION) => {
                "SELECT token_expiration FROM oauth_applications WHERE id = ?"
            }
            _ => return Ok(false),
        };
        let v: Option<bool> = sqlx::query_scalar(sql)
            .bind(application_id)
            .fetch_optional(&self.pools.apps)
            .await
            .map_err(|e| map_error(&e, "integrations"))?;
        Ok(v.unwrap_or(false))
    }

    async fn find_oauth(&self, hashed: &str) -> Result<Option<StoredToken>, StorageError> {
        let r = sqlx::query(
            "SELECT id, user_id, application_id, application_type, installation_type, raw_data, \
             CAST(hashed_token AS CHAR) AS hashed_token, token_last_eight, expires_at_timestamp, \
             CAST(accessed_at AS CHAR) AS accessed_at, CAST(created_at AS CHAR) AS created_at \
             FROM oauth_accesses WHERE hashed_token = ?",
        )
        .bind(hashed.as_bytes())
        .fetch_optional(&self.pools.authnd)
        .await
        .map_err(|e| map_error(&e, "oauth_accesses"))?;
        let Some(r) = r else { return Ok(None) };
        let row = (|| -> Result<OauthAccessRow, sqlx::Error> {
            Ok(OauthAccessRow {
                id: r.try_get("id")?,
                user_id: r.try_get("user_id")?,
                application_id: r.try_get("application_id")?,
                application_type: r.try_get("application_type")?,
                installation_type: r.try_get("installation_type")?,
                raw_data: r.try_get("raw_data")?,
                hashed_token: r.try_get("hashed_token")?,
                token_last_eight: r.try_get("token_last_eight")?,
                expires_at_timestamp: r.try_get("expires_at_timestamp")?,
                accessed_at: r.try_get("accessed_at")?,
                created_at: r.try_get("created_at")?,
            })
        })()
        .map_err(|e| map_error(&e, "oauth_accesses"))?;
        let exp = self
            .app_token_expiration(row.application_id, row.application_type.as_deref())
            .await?;
        token_from_oauth_row(row, exp)
    }

    async fn grants(&self, access_id: u64) -> Result<Vec<Grant>, StorageError> {
        let user: Vec<(u64, u64)> = sqlx::query_as(
            "SELECT id, user_id FROM user_programmatic_access_grants WHERE user_programmatic_access_id = ? ORDER BY id",
        )
        .bind(access_id)
        .fetch_all(&self.pools.permissions)
        .await
        .map_err(|e| map_error(&e, "user_programmatic_access_grants"))?;
        let org: Vec<(u64, u64)> = sqlx::query_as(
            "SELECT id, organization_id FROM organization_programmatic_access_grants \
             WHERE user_programmatic_access_id = ? ORDER BY id",
        )
        .bind(access_id)
        .fetch_all(&self.pools.permissions)
        .await
        .map_err(|e| map_error(&e, "organization_programmatic_access_grants"))?;
        let mut out = Vec::new();
        for (gid, uid) in user {
            let rows =
                permission_rows(&self.pools.permissions, actor_type::USER_GRANT, gid).await?;
            out.push(grant_from_rows(Target::User(uid), &rows)?);
        }
        for (gid, oid) in org {
            let rows = permission_rows(&self.pools.permissions, actor_type::ORG_GRANT, gid).await?;
            out.push(grant_from_rows(Target::Organization(oid), &rows)?);
        }
        Ok(out)
    }

    async fn find_fine_grained(&self, hashed: &str) -> Result<Option<StoredToken>, StorageError> {
        let t: Option<(u64, String, Option<String>, Option<i64>)> = sqlx::query_as(
            "SELECT user_programmatic_access_id, CAST(hashed_token AS CHAR), token_last_eight, expires_at_timestamp \
             FROM programmatic_access_tokens WHERE hashed_token = ?",
        )
        .bind(hashed.as_bytes())
        .fetch_optional(&self.pools.authnd)
        .await
        .map_err(|e| map_error(&e, "programmatic_access_tokens"))?;
        let Some((access_id, hashed_token, last_eight, expires)) = t else {
            return Ok(None);
        };
        let a: Option<(u64, Option<String>, String)> = sqlx::query_as(
            "SELECT user_id, CAST(accessed_at AS CHAR), CAST(created_at AS CHAR) \
             FROM user_programmatic_accesses WHERE id = ?",
        )
        .bind(access_id)
        .fetch_optional(&self.pools.permissions)
        .await
        .map_err(|e| map_error(&e, "user_programmatic_accesses"))?;
        // A hash whose access is gone (revocation interrupted) is no token.
        let Some((user_id, accessed_at, created_at)) = a else {
            return Ok(None);
        };
        let grants = self.grants(access_id).await?;
        let row = FineGrainedRow {
            access_id,
            user_id,
            hashed_token,
            token_last_eight: last_eight,
            expires_at_timestamp: expires,
            accessed_at,
            created_at,
        };
        token_from_fine_grained(row, grants).map(Some)
    }

    async fn find(&self, hashed: &str) -> Result<Option<StoredToken>, StorageError> {
        if let Some(t) = self.find_oauth(hashed).await? {
            return Ok(Some(t));
        }
        self.find_fine_grained(hashed).await
    }

    async fn insert_token(&self, token: StoredToken) -> Result<(), StorageError> {
        match (token.kind, &token.access) {
            (TokenKind::ClassicPat, TokenAccess::Scopes(scopes)) => {
                sqlx::query(
                    "INSERT INTO oauth_accesses (id, user_id, application_id, application_type, raw_data, \
                     created_at, updated_at, accessed_at, hashed_token, token_last_eight, expires_at_timestamp) \
                     VALUES (?, ?, ?, ?, ?, ?, UTC_TIMESTAMP(), ?, ?, ?, ?)",
                )
                .bind(token.id)
                .bind(token.actor_id as i64)
                .bind(legacy::PERSONAL_TOKENS_APPLICATION_ID)
                .bind(app_type::OAUTH_APPLICATION)
                .bind(legacy::encode_scopes(scopes))
                .bind(legacy::format_datetime(token.created_at))
                .bind(token.accessed_at.map(legacy::format_datetime))
                .bind(token.hashed_token.as_bytes())
                .bind(&token.token_last_eight)
                .bind(token.expires_at.map(|t| t as i64))
                .execute(&self.pools.authnd)
                .await
                .map_err(|e| map_error(&e, "oauth_accesses"))?;
                Ok(())
            }
            (TokenKind::FineGrained, TokenAccess::FineGrained(_)) => {
                if token.id & FINE_GRAINED_ID_FLAG == 0 {
                    return Err(bad_data("fine-grained token id lacks FINE_GRAINED_ID_FLAG"));
                }
                let access_id = token.id & !FINE_GRAINED_ID_FLAG;
                let owner: Option<u64> = sqlx::query_scalar(
                    "SELECT user_id FROM user_programmatic_accesses WHERE id = ?",
                )
                .bind(access_id)
                .fetch_optional(&self.pools.permissions)
                .await
                .map_err(|e| map_error(&e, "user_programmatic_accesses"))?;
                if owner != Some(token.actor_id) {
                    return Err(bad_data(
                        "fine-grained token has no matching user_programmatic_accesses row",
                    ));
                }
                sqlx::query(
                    "INSERT INTO programmatic_access_tokens (user_programmatic_access_id, hashed_token, \
                     token_last_eight, expires_at_timestamp, created_at, updated_at) \
                     VALUES (?, ?, ?, ?, UTC_TIMESTAMP(6), UTC_TIMESTAMP(6))",
                )
                .bind(access_id)
                .bind(token.hashed_token.as_bytes())
                .bind(&token.token_last_eight)
                .bind(token.expires_at.map(|t| t as i64))
                .execute(&self.pools.authnd)
                .await
                .map_err(|e| map_error(&e, "programmatic_access_tokens"))?;
                Ok(())
            }
            _ => Err(bad_data(
                "this store inserts only classic PATs and fine-grained tokens",
            )),
        }
    }

    async fn revoke(&self, hashed: &str, now: u64) -> Result<bool, StorageError> {
        // oauth_accesses
        let mut tx = self
            .pools
            .authnd
            .begin()
            .await
            .map_err(|e| map_error(&e, "transaction"))?;
        let row: Option<(u64, i64)> = sqlx::query_as(
            "SELECT id, application_id FROM oauth_accesses WHERE hashed_token = ? AND installation_type IS NULL FOR UPDATE",
        )
        .bind(hashed.as_bytes())
        .fetch_optional(&mut *tx)
        .await
        .map_err(|e| map_error(&e, "oauth_accesses"))?;
        if let Some((id, app_id)) = row {
            let q = if app_id == legacy::PERSONAL_TOKENS_APPLICATION_ID {
                sqlx::query("UPDATE oauth_accesses SET expires_at_timestamp = ?, updated_at = UTC_TIMESTAMP() WHERE id = ?")
                    .bind(now as i64)
                    .bind(id)
            } else {
                sqlx::query("DELETE FROM oauth_accesses WHERE id = ?").bind(id)
            };
            q.execute(&mut *tx)
                .await
                .map_err(|e| map_error(&e, "oauth_accesses"))?;
            tx.commit()
                .await
                .map_err(|e| map_error(&e, "transaction"))?;
            return Ok(true);
        }

        // programmatic_access_tokens, in the same authnd transaction
        let access: Option<u64> = sqlx::query_scalar(
            "SELECT user_programmatic_access_id FROM programmatic_access_tokens WHERE hashed_token = ? FOR UPDATE",
        )
        .bind(hashed.as_bytes())
        .fetch_optional(&mut *tx)
        .await
        .map_err(|e| map_error(&e, "programmatic_access_tokens"))?;
        let Some(access_id) = access else {
            return Ok(false);
        };
        sqlx::query("DELETE FROM programmatic_access_tokens WHERE user_programmatic_access_id = ?")
            .bind(access_id)
            .execute(&mut *tx)
            .await
            .map_err(|e| map_error(&e, "programmatic_access_tokens"))?;
        tx.commit()
            .await
            .map_err(|e| map_error(&e, "transaction"))?;

        // the access, its grants and their permissions
        let mut tx = self
            .pools
            .permissions
            .begin()
            .await
            .map_err(|e| map_error(&e, "transaction"))?;
        sqlx::query("SELECT id FROM user_programmatic_accesses WHERE id = ? FOR UPDATE")
            .bind(access_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(|e| map_error(&e, "user_programmatic_accesses"))?;
        for (actor, table) in [
            (actor_type::USER_GRANT, "user_programmatic_access_grants"),
            (
                actor_type::ORG_GRANT,
                "organization_programmatic_access_grants",
            ),
        ] {
            let sql = format!(
                "DELETE p FROM permissions p JOIN {table} g ON p.actor_id = g.id \
                 WHERE p.actor_type = ? AND g.user_programmatic_access_id = ?"
            );
            sqlx::query(sqlx::AssertSqlSafe(sql))
                .bind(actor)
                .bind(access_id)
                .execute(&mut *tx)
                .await
                .map_err(|e| map_error(&e, "permissions"))?;
            let sql = format!("DELETE FROM {table} WHERE user_programmatic_access_id = ?");
            sqlx::query(sqlx::AssertSqlSafe(sql))
                .bind(access_id)
                .execute(&mut *tx)
                .await
                .map_err(|e| map_error(&e, table))?;
        }
        sqlx::query("DELETE FROM user_programmatic_accesses WHERE id = ?")
            .bind(access_id)
            .execute(&mut *tx)
            .await
            .map_err(|e| map_error(&e, "user_programmatic_accesses"))?;
        tx.commit()
            .await
            .map_err(|e| map_error(&e, "transaction"))?;
        Ok(true)
    }

    /// Revokes every live token acting as `actor` (password reset): each
    /// hash of the actor's `oauth_accesses` rows (installation tokens
    /// excluded, as in `find`) and fine-grained tokens is loaded, skipped
    /// when already expired, and revoked with [`MysqlTokenStore::revoke`]'s
    /// semantics.
    ///
    /// # Parameters:
    /// - `actor`: the user id.
    /// - `now`: Unix seconds.
    ///
    /// # Note
    /// One transaction per token, in the order `revoke` uses, so a failure
    /// part way leaves the remaining tokens alive and the caller's retry
    /// finishes the job.
    ///
    /// # Returns
    /// Ok() and how many tokens were revoked on success, Err() otherwise.
    ///
    /// # Errors
    /// When a table cannot be read or a revocation fails.
    async fn revoke_all(&self, actor: u64, now: u64) -> Result<u64, StorageError> {
        let mut hashes: Vec<Vec<u8>> =
            sqlx::query_scalar("SELECT hashed_token FROM oauth_accesses WHERE user_id = ? AND installation_type IS NULL")
                .bind(actor)
                .fetch_all(&self.pools.authnd)
                .await
                .map_err(|e| map_error(&e, "oauth_accesses"))?;
        let accesses: Vec<u64> = sqlx::query_scalar("SELECT id FROM user_programmatic_accesses WHERE user_id = ?")
            .bind(actor)
            .fetch_all(&self.pools.permissions)
            .await
            .map_err(|e| map_error(&e, "user_programmatic_accesses"))?;
        for access in accesses {
            let more: Vec<Vec<u8>> = sqlx::query_scalar(
                "SELECT hashed_token FROM programmatic_access_tokens WHERE user_programmatic_access_id = ?",
            )
            .bind(access)
            .fetch_all(&self.pools.authnd)
            .await
            .map_err(|e| map_error(&e, "programmatic_access_tokens"))?;
            hashes.extend(more);
        }
        let mut revoked = 0;
        for raw in hashes {
            let hashed = String::from_utf8(raw).map_err(|_| bad_data("hashed_token: not UTF-8"))?;
            let live = self.find(&hashed).await?.is_some_and(|t| t.actor_id == actor && !t.expired(now));
            if live && self.revoke(&hashed, now).await? {
                revoked += 1;
            }
        }
        Ok(revoked)
    }

    async fn bump_access(&self, id: u64, now: u64) -> Result<(), StorageError> {
        let (sql, pool, table, row_id) = if id & FINE_GRAINED_ID_FLAG != 0 {
            (
                BUMP_FINE_GRAINED_SQL,
                &self.pools.permissions,
                "user_programmatic_accesses",
                id & !FINE_GRAINED_ID_FLAG,
            )
        } else {
            (BUMP_OAUTH_SQL, &self.pools.authnd, "oauth_accesses", id)
        };
        sqlx::query(sql)
            .bind(legacy::format_datetime(now))
            .bind(row_id)
            .bind(bump_threshold(now))
            .execute(pool)
            .await
            .map(|_| ())
            .map_err(|e| map_error(&e, table))
    }
}

impl TokenStore for MysqlTokenStore {
    fn find_by_hash(&self, hashed: &str) -> Result<Option<StoredToken>, StoreError> {
        self.block(self.find(hashed))
    }

    fn insert(&self, token: StoredToken) -> Result<(), StoreError> {
        self.block(self.insert_token(token))
    }

    fn revoke_by_hash(&self, hashed: &str, now: u64) -> Result<bool, StoreError> {
        self.block(self.revoke(hashed, now))
    }

    fn bump(&self, id: u64, now: u64) -> Result<(), StoreError> {
        self.block(self.bump_access(id, now))
    }

    fn revoke_all_for_actor(&self, actor: u64, now: u64) -> Result<u64, StoreError> {
        self.block(self.revoke_all(actor, now))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn orow() -> OauthAccessRow {
        OauthAccessRow {
            id: 10,
            user_id: 2,
            application_id: 0,
            application_type: Some("OauthApplication".into()),
            installation_type: None,
            raw_data: Some(legacy::encode_scopes(&["repo".to_owned()])),
            hashed_token: "h".repeat(44),
            token_last_eight: Some("abcd1234".into()),
            expires_at_timestamp: Some(2_000_000_000),
            accessed_at: None,
            created_at: Some("2024-01-01 00:00:00".into()),
        }
    }

    #[test]
    fn kinds() {
        let after = legacy::PREFIXED_TOKENS_SINCE;
        assert_eq!(
            oauth_kind(0, Some("OauthApplication"), after).unwrap(),
            TokenKind::ClassicPat
        );
        assert_eq!(
            oauth_kind(5, Some("Integration"), after).unwrap(),
            TokenKind::UserToServer
        );
        assert_eq!(
            oauth_kind(5, Some("OauthApplication"), after).unwrap(),
            TokenKind::OAuth
        );
        assert_eq!(
            oauth_kind(5, Some("OauthApplication"), after - 1).unwrap(),
            TokenKind::LegacyHex
        );
        assert!(oauth_kind(5, None, after).is_err());
        assert!(oauth_kind(5, Some("Other"), after).is_err());
    }

    #[test]
    fn oauth_row_maps() {
        let t = token_from_oauth_row(orow(), false).unwrap().unwrap();
        assert_eq!(t.kind, TokenKind::ClassicPat);
        assert_eq!(t.actor_id, 2);
        assert_eq!(t.scopes().unwrap(), ["repo".to_owned()]);
        assert_eq!(t.expires_at, Some(2_000_000_000));
        assert_eq!(t.created_at, 1_704_067_200);
        let mut r = orow();
        r.installation_type = Some("ScopedIntegrationInstallation".into());
        assert!(token_from_oauth_row(r, false).unwrap().is_none());
        let mut r = orow();
        r.accessed_at = Some("bad".into());
        assert!(token_from_oauth_row(r, false).is_err());
    }

    #[test]
    fn grants_map() {
        let rows = vec![
            ("Repository/contents".to_owned(), 4, 1),
            ("Repository/metadata".to_owned(), 4, 0),
        ];
        let g = grant_from_rows(Target::User(1), &rows).unwrap();
        assert_eq!(g.repository_selection, RepositorySelection::Subset);
        assert_eq!(g.repository_ids, vec![4]);
        assert!(g.allows("contents", PermissionLevel::Write));
        let g = grant_from_rows(
            Target::Organization(1),
            &[("User/repositories/contents".into(), 1, 0)],
        )
        .unwrap();
        assert_eq!(g.repository_selection, RepositorySelection::All);
        let g = grant_from_rows(
            Target::Organization(1),
            &[("Organization/members".into(), 1, 0)],
        )
        .unwrap();
        assert_eq!(g.repository_selection, RepositorySelection::None);
    }

    #[test]
    fn fine_grained_maps_with_flagged_id() {
        let row = FineGrainedRow {
            access_id: 7,
            user_id: 3,
            hashed_token: "x".into(),
            token_last_eight: None,
            expires_at_timestamp: None,
            accessed_at: Some("2024-01-01 00:00:00.5".into()),
            created_at: "2023-01-01 00:00:00".into(),
        };
        let t = token_from_fine_grained(row, vec![]).unwrap();
        assert_eq!(t.id, FINE_GRAINED_ID_FLAG | 7);
        assert_eq!(t.kind, TokenKind::FineGrained);
        assert_eq!(t.accessed_at, Some(1_704_067_200));
    }

    #[test]
    fn bump_sql_and_threshold() {
        assert_eq!(
            BUMP_OAUTH_SQL,
            "UPDATE oauth_accesses SET accessed_at = ? WHERE id = ? AND (accessed_at < ? OR accessed_at IS NULL)"
        );
        assert_eq!(
            bump_threshold(1_704_067_200 + ACCESS_THROTTLING_SECS),
            "2024-01-01 00:00:00"
        );
        assert_eq!(bump_threshold(5), "1970-01-01 00:00:00");
    }

    #[test]
    fn store_errors_fail_closed() {
        assert_eq!(
            store_error(StorageError::Conflict { table: "t" }),
            StoreError::Conflict
        );
        assert_eq!(store_error(StorageError::Deadlock), StoreError::Unavailable);
    }
}
