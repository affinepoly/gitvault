//! `gitvault_sso::store::SsoStore` over the legacy SAML tables
//! (`schemas/sso/0002_saml_identities.sql`, repository root).
//!
//! | Port data | Legacy table |
//! |---|---|
//! | providers | `organization_saml_providers`, `business_saml_providers` (one per target) |
//! | identities | `external_identities`, with `provider_id`/`provider_type` naming the provider row |
//! | identity attributes (`scim`, `saml` user data) | `external_identity_attributes`, one row per attribute, in id order |
//! | groups and members | `external_groups`, `external_identity_group_memberships` |
//! | credential authorizations | `organization_credential_authorizations` |
//! | sessions | `external_identity_sessions` |
//!
//! Times are `datetime` columns in UTC, read and written as Unix seconds.
//! GUIDs are MySQL `UUID()`s (time based, like legacy's
//! `SimpleUUID::UUID.new.to_guid`).
//!
//! Deviations, all for data the port does not model: a provider's `secret`
//! and `recovery_secret` are stored empty (the rewrite's recovery codes are
//! in `sso_recovery_codes`), `encrypted_key` is empty, and a credential
//! authorization's `hashed_token` and `integration_id` are `NULL`.
//! Organization providers have no provisioning columns, so those settings
//! read back as their defaults; enterprise providers have no `enforced` or
//! `session_length_in_minutes` column.

use gitvault_core::error::StorageError;
use gitvault_sso::credential::{CredentialAuthorization, CredentialRef};
use gitvault_sso::group::ExternalGroup;
use gitvault_sso::identity::ExternalIdentity;
use gitvault_sso::ids::{
    BusinessId, CredentialAuthorizationId, GroupId, Guid, IdentityId, OrgId, ProviderId, ProviderTarget, SessionId,
    UserId, UserSessionId,
};
use gitvault_sso::json::Json;
use gitvault_sso::provider::{DigestMethod, EncryptionMethod, SamlProvider, ScimProvisioningState, SignatureMethod};
use gitvault_sso::scim::{GroupFilter, IdentityFilter};
use gitvault_sso::session::ExternalIdentitySession;
use gitvault_sso::store::{IdentityQuery, SsoStore};
use gitvault_sso::user_data::{Attr, UserData};
use sqlx::mysql::MySqlRow;
use sqlx::{MySqlConnection, MySqlPool, Row};

use crate::map_error;

/// `datetime` from Unix seconds.
const AT: &str = "DATE_ADD('1970-01-01 00:00:00', INTERVAL ? SECOND)";

/// `ExternalIdentityAttribute::RAW_VALUE_THRESHOLD`.
const RAW_VALUE_THRESHOLD: usize = 255;

/// The identity columns, with the owner of the provider row.
const IDENTITY_SELECT: &str = "SELECT i.id, i.user_id, i.provider_type, op.organization_id AS org_id, bp.business_id AS biz_id, \
     i.guid, i.external_id, i.user_name, i.name_id, \
     TIMESTAMPDIFF(SECOND, '1970-01-01 00:00:00', i.created_at) AS created, \
     TIMESTAMPDIFF(SECOND, '1970-01-01 00:00:00', i.updated_at) AS updated, \
     TIMESTAMPDIFF(SECOND, '1970-01-01 00:00:00', i.disabled_at) AS disabled, \
     TIMESTAMPDIFF(SECOND, '1970-01-01 00:00:00', i.deleted_at) AS deleted \
     FROM external_identities i \
     LEFT JOIN organization_saml_providers op ON i.provider_type = 'Organization::SamlProvider' AND op.id = i.provider_id \
     LEFT JOIN business_saml_providers bp ON i.provider_type = 'Business::SamlProvider' AND bp.id = i.provider_id";

/// The group columns, with the owner of the provider row.
const GROUP_SELECT: &str = "SELECT g.id, g.provider_type, op.organization_id AS org_id, bp.business_id AS biz_id, \
     g.guid, g.external_id, g.display_name, \
     TIMESTAMPDIFF(SECOND, '1970-01-01 00:00:00', g.created_at) AS created, \
     TIMESTAMPDIFF(SECOND, '1970-01-01 00:00:00', g.updated_at) AS updated, \
     TIMESTAMPDIFF(SECOND, '1970-01-01 00:00:00', g.deleted_at) AS deleted \
     FROM external_groups g \
     LEFT JOIN organization_saml_providers op ON g.provider_type = 'Organization::SamlProvider' AND op.id = g.provider_id \
     LEFT JOIN business_saml_providers bp ON g.provider_type = 'Business::SamlProvider' AND bp.id = g.provider_id";

/// The credential authorization columns.
const AUTH_SELECT: &str = "SELECT id, organization_id, credential_id, credential_type, actor_id, jti, \
     expires_at_timestamp, token_last_eight, fingerprint_sha256, is_application, revoked_by_id, \
     TIMESTAMPDIFF(SECOND, '1970-01-01 00:00:00', created_at) AS created, \
     TIMESTAMPDIFF(SECOND, '1970-01-01 00:00:00', updated_at) AS updated, \
     TIMESTAMPDIFF(SECOND, '1970-01-01 00:00:00', revoked_at) AS revoked \
     FROM organization_credential_authorizations";

/// The SAML identity store in MySQL.
#[derive(Clone)]
pub struct MysqlSsoStore {
    pool: MySqlPool,
}

impl MysqlSsoStore {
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

    /// A storage error for a row that does not decode.
    fn bad(table: &str, what: impl std::fmt::Display) -> StorageError {
        StorageError::Other(format!("{table}: {what}"))
    }

    /// The provider table and its owner column for a target.
    ///
    /// # Parameters:
    /// - `target`: the owner.
    ///
    /// # Returns
    /// `(table, owner column, owner id)`.
    fn provider_table(target: ProviderTarget) -> (&'static str, &'static str, u64) {
        match target {
            ProviderTarget::Org(o) => ("organization_saml_providers", "organization_id", o.0),
            ProviderTarget::Business(b) => ("business_saml_providers", "business_id", b.0),
        }
    }

    /// The target of a row joined to both provider tables.
    ///
    /// # Parameters:
    /// - `row`: a row with `provider_type`, `org_id` and `biz_id`.
    /// - `table`: the table, for errors.
    ///
    /// # Returns
    /// The provider's owner.
    ///
    /// # Errors
    /// `StorageError::Other` when the provider row is gone or the type is unknown.
    fn row_target(row: &MySqlRow, table: &str) -> Result<ProviderTarget, StorageError> {
        let e = |x: sqlx::Error| Self::bad(table, x);
        let ty: String = row.try_get("provider_type").map_err(e)?;
        let org: Option<u64> = row.try_get("org_id").map_err(e)?;
        let biz: Option<u64> = row.try_get("biz_id").map_err(e)?;
        match (ty.as_str(), org, biz) {
            ("Organization::SamlProvider", Some(o), _) => Ok(ProviderTarget::Org(OrgId(o))),
            ("Business::SamlProvider", _, Some(b)) => Ok(ProviderTarget::Business(BusinessId(b))),
            _ => Err(Self::bad(table, format!("provider {ty} is gone"))),
        }
    }

    /// The provider row id of a target.
    ///
    /// # Parameters:
    /// - `conn`: the connection (or transaction).
    /// - `target`: the owner.
    ///
    /// # Returns
    /// The id of the target's provider, if it has one.
    ///
    /// # Errors
    /// The query's storage error.
    async fn provider_id(conn: &mut MySqlConnection, target: ProviderTarget) -> Result<Option<u64>, StorageError> {
        let (table, col, owner) = Self::provider_table(target);
        // Table and column names are constants.
        sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT id FROM {table} WHERE {col} = ? ORDER BY id LIMIT 1")))
            .bind(owner)
            .fetch_optional(conn)
            .await
            .map_err(|e| map_error(&e, table))
    }

    /// The provider row id of a target, which must exist.
    ///
    /// # Parameters:
    /// - `conn`: the connection (or transaction).
    /// - `target`: the owner.
    ///
    /// # Returns
    /// The id.
    ///
    /// # Errors
    /// `StorageError::Other` when the target has no provider.
    async fn require_provider(conn: &mut MySqlConnection, target: ProviderTarget) -> Result<u64, StorageError> {
        Self::provider_id(conn, target)
            .await?
            .ok_or_else(|| StorageError::Other(format!("no SAML provider for {target:?}")))
    }

    /// The `business_id` denormalized on identities and groups.
    fn business_of(target: ProviderTarget) -> Option<u64> {
        match target {
            ProviderTarget::Business(b) => Some(b.0),
            ProviderTarget::Org(_) => None,
        }
    }

    /// Decodes a provider row.
    ///
    /// # Parameters:
    /// - `row`: a row of either provider table, with `created`/`updated` seconds.
    /// - `target`: its owner.
    ///
    /// # Returns
    /// The provider.
    ///
    /// # Errors
    /// `StorageError::Other` for a column that does not decode.
    fn provider_from_row(row: &MySqlRow, target: ProviderTarget) -> Result<SamlProvider, StorageError> {
        let (table, _, _) = Self::provider_table(target);
        let e = |x: sqlx::Error| Self::bad(table, x);
        let org = matches!(target, ProviderTarget::Org(_));
        let signature: u64 = row.try_get("signature_method").map_err(e)?;
        let digest: u64 = row.try_get("digest_method").map_err(e)?;
        let encryption: u64 = row.try_get("encryption_method").map_err(e)?;
        let encryption_method = match encryption {
            0 => EncryptionMethod::default(),
            128 => EncryptionMethod::Aes128Cbc,
            192 => EncryptionMethod::Aes192Cbc,
            256 => EncryptionMethod::Aes256Cbc,
            n => return Err(Self::bad(table, format!("encryption_method {n}"))),
        };
        let mut p = SamlProvider::new(
            ProviderId(row.try_get("id").map_err(e)?),
            target,
            row.try_get::<String, _>("sso_url").map_err(e)?,
            row.try_get::<String, _>("idp_certificate").map_err(e)?,
            row.try_get("created").map_err(e)?,
        );
        p.issuer = row.try_get("issuer").map_err(e)?;
        p.signature_method =
            SignatureMethod::from_code(signature).ok_or_else(|| Self::bad(table, format!("signature_method {signature}")))?;
        p.digest_method = DigestMethod::from_code(digest).ok_or_else(|| Self::bad(table, format!("digest_method {digest}")))?;
        p.encrypted_assertions = row.try_get("encrypted_assertions").map_err(e)?;
        p.encryption_method = encryption_method;
        p.disable_admin_demote = row.try_get("disable_admin_demote").map_err(e)?;
        p.updated_at = row.try_get("updated").map_err(e)?;
        if org {
            p.enforced = row.try_get("enforced").map_err(e)?;
            p.session_length_in_minutes = row.try_get::<Option<u64>, _>("session_length_in_minutes").map_err(e)?.map(|m| m as i64);
        } else {
            p.provisioning_enabled = row.try_get("provisioning_enabled").map_err(e)?;
            p.saml_deprovisioning_enabled = row.try_get("saml_deprovisioning_enabled").map_err(e)?;
            p.scim_deprovisioning_enabled = row.try_get("scim_deprovisioning_enabled").map_err(e)?;
            p.scim_provisioning_state = match row.try_get::<i8, _>("scim_provisioning_state").map_err(e)? {
                1 => ScimProvisioningState::Enabled,
                _ => ScimProvisioningState::Disabled,
            };
        }
        Ok(p)
    }

    /// The text stored for an attribute value (legacy stores strings).
    fn attr_text(value: &Json) -> String {
        value.as_str().map(str::to_owned).unwrap_or_else(|| value.to_ruby_s())
    }

    /// Replaces an identity's attributes of one scheme.
    ///
    /// # Parameters:
    /// - `conn`: the transaction.
    /// - `identity`: the identity row.
    /// - `scheme`: `scim` or `saml`.
    /// - `data`: the attributes, stored in order.
    ///
    /// # Note
    /// Values over 255 bytes go to `raw_value`, with their SHA-256 in
    /// `value` (`ExternalIdentityAttribute#value=`). A repeated
    /// `(scheme, name, value)` is stored once (the unique key).
    ///
    /// # Errors
    /// A storage error from the writes.
    async fn put_attributes(conn: &mut MySqlConnection, identity: u64, scheme: &str, data: &UserData) -> Result<(), StorageError> {
        let err = |e: sqlx::Error| map_error(&e, "external_identity_attributes");
        sqlx::query("DELETE FROM external_identity_attributes WHERE external_identity_id = ? AND scheme = ?")
            .bind(identity)
            .bind(scheme)
            .execute(&mut *conn)
            .await
            .map_err(err)?;
        for a in data.attrs() {
            let text = Self::attr_text(&a.value);
            let raw = text.len() > RAW_VALUE_THRESHOLD;
            let metadata = if a.metadata.is_empty() {
                None
            } else {
                Some(serde_json::to_string(&Json::Object(a.metadata.clone())).map_err(|e| StorageError::Other(e.to_string()))?)
            };
            sqlx::query(
                "INSERT IGNORE INTO external_identity_attributes (external_identity_id, scheme, name, value, metadata_json, raw_value) \
                 VALUES (?, ?, ?, IF(?, SHA2(?, 256), ?), ?, ?)",
            )
            .bind(identity)
            .bind(scheme)
            .bind(&a.name)
            .bind(raw)
            .bind(&text)
            .bind(&text)
            .bind(metadata)
            .bind(raw.then(|| text.as_bytes().to_vec()))
            .execute(&mut *conn)
            .await
            .map_err(err)?;
        }
        Ok(())
    }

    /// `?, ?, ...` for `n` values.
    fn placeholders(n: usize) -> String {
        vec!["?"; n].join(", ")
    }

    /// Loads identities and their attributes.
    ///
    /// # Parameters:
    /// - `where_clause`: SQL after `WHERE` (constants and placeholders only).
    /// - `binds`: the values, in placeholder order.
    ///
    /// # Returns
    /// The identities, ordered by id.
    ///
    /// # Errors
    /// A storage error from the reads.
    async fn load_identities(&self, where_clause: &str, binds: Vec<Bind>) -> Result<Vec<ExternalIdentity>, StorageError> {
        let table = "external_identities";
        let sql = format!("{IDENTITY_SELECT} WHERE {where_clause} ORDER BY i.id");
        let mut q = sqlx::query(sqlx::AssertSqlSafe(sql));
        for b in binds {
            q = b.bind_to(q);
        }
        let rows = q.fetch_all(&self.pool).await.map_err(|e| map_error(&e, table))?;
        let mut out = Vec::with_capacity(rows.len());
        for row in &rows {
            let e = |x: sqlx::Error| Self::bad(table, x);
            out.push(ExternalIdentity {
                id: IdentityId(row.try_get("id").map_err(e)?),
                guid: Guid(row.try_get("guid").map_err(e)?),
                provider: Self::row_target(row, table)?,
                user: row.try_get::<Option<u64>, _>("user_id").map_err(e)?.map(UserId),
                external_id: row.try_get("external_id").map_err(e)?,
                user_name: row.try_get("user_name").map_err(e)?,
                name_id: row.try_get("name_id").map_err(e)?,
                scim: UserData::default(),
                saml: UserData::default(),
                created_at: row.try_get("created").map_err(e)?,
                updated_at: row.try_get("updated").map_err(e)?,
                disabled_at: row.try_get("disabled").map_err(e)?,
                deleted_at: row.try_get("deleted").map_err(e)?,
            });
        }
        if out.is_empty() {
            return Ok(out);
        }
        let sql = format!(
            "SELECT external_identity_id, scheme, name, value, metadata_json, raw_value FROM external_identity_attributes \
             WHERE external_identity_id IN ({}) ORDER BY id",
            Self::placeholders(out.len())
        );
        let mut q = sqlx::query(sqlx::AssertSqlSafe(sql));
        for i in &out {
            q = q.bind(i.id.0);
        }
        let rows = q.fetch_all(&self.pool).await.map_err(|e| map_error(&e, "external_identity_attributes"))?;
        let mut scim: Vec<Vec<Attr>> = vec![Vec::new(); out.len()];
        let mut saml: Vec<Vec<Attr>> = vec![Vec::new(); out.len()];
        for row in &rows {
            let e = |x: sqlx::Error| Self::bad("external_identity_attributes", x);
            let id: u64 = row.try_get("external_identity_id").map_err(e)?;
            let scheme: String = row.try_get("scheme").map_err(e)?;
            let raw: Option<Vec<u8>> = row.try_get("raw_value").map_err(e)?;
            let value = match raw {
                Some(r) => String::from_utf8(r).map_err(|_| Self::bad("external_identity_attributes", "raw_value is not UTF-8"))?,
                None => row.try_get("value").map_err(e)?,
            };
            let metadata = match row.try_get::<Option<String>, _>("metadata_json").map_err(e)? {
                Some(t) if !t.is_empty() => Json::parse(&t)
                    .map_err(|x| Self::bad("external_identity_attributes", x))?
                    .as_object()
                    .map(<[(String, Json)]>::to_vec)
                    .unwrap_or_default(),
                _ => Vec::new(),
            };
            let attr = Attr { name: row.try_get("name").map_err(e)?, value: Json::String(value), metadata };
            let Some(pos) = out.iter().position(|i| i.id.0 == id) else { continue };
            match scheme.as_str() {
                "scim" => scim[pos].push(attr),
                "saml" => saml[pos].push(attr),
                _ => {}
            }
        }
        for ((i, sc), sa) in out.iter_mut().zip(scim).zip(saml) {
            i.scim = UserData::new(sc);
            i.saml = UserData::new(sa);
        }
        Ok(out)
    }

    /// Loads groups and their members.
    ///
    /// # Parameters:
    /// - `where_clause`: SQL after `WHERE` (constants and placeholders only).
    /// - `binds`: the values, in placeholder order.
    ///
    /// # Returns
    /// The groups, ordered by id.
    ///
    /// # Errors
    /// A storage error from the reads.
    async fn load_groups(&self, where_clause: &str, binds: Vec<Bind>) -> Result<Vec<ExternalGroup>, StorageError> {
        let table = "external_groups";
        let sql = format!("{GROUP_SELECT} WHERE {where_clause} ORDER BY g.id");
        let mut q = sqlx::query(sqlx::AssertSqlSafe(sql));
        for b in binds {
            q = b.bind_to(q);
        }
        let rows = q.fetch_all(&self.pool).await.map_err(|e| map_error(&e, table))?;
        let mut out = Vec::with_capacity(rows.len());
        for row in &rows {
            let e = |x: sqlx::Error| Self::bad(table, x);
            out.push(ExternalGroup {
                id: GroupId(row.try_get("id").map_err(e)?),
                guid: Guid(row.try_get("guid").map_err(e)?),
                provider: Self::row_target(row, table)?,
                external_id: row.try_get("external_id").map_err(e)?,
                display_name: row.try_get("display_name").map_err(e)?,
                members: Vec::new(),
                created_at: row.try_get("created").map_err(e)?,
                updated_at: row.try_get("updated").map_err(e)?,
                deleted_at: row.try_get("deleted").map_err(e)?,
            });
        }
        if out.is_empty() {
            return Ok(out);
        }
        let sql = format!(
            "SELECT external_group_id, external_identity_id FROM external_identity_group_memberships \
             WHERE external_group_id IN ({}) ORDER BY id",
            Self::placeholders(out.len())
        );
        let mut q = sqlx::query(sqlx::AssertSqlSafe(sql));
        for g in &out {
            q = q.bind(g.id.0);
        }
        let rows = q.fetch_all(&self.pool).await.map_err(|e| map_error(&e, "external_identity_group_memberships"))?;
        for row in &rows {
            let e = |x: sqlx::Error| Self::bad("external_identity_group_memberships", x);
            let group: i32 = row.try_get("external_group_id").map_err(e)?;
            let identity: i32 = row.try_get("external_identity_id").map_err(e)?;
            if let Some(g) = out.iter_mut().find(|g| g.id.0 == group as u64) {
                g.members.push(IdentityId(identity as u64));
            }
        }
        Ok(out)
    }

    /// Replaces a group's members, keeping the rows of members that stay.
    ///
    /// # Parameters:
    /// - `conn`: the transaction.
    /// - `group`: the group row.
    /// - `members`: the members, new ones added in this order.
    ///
    /// # Errors
    /// A storage error from the writes.
    async fn put_members(conn: &mut MySqlConnection, group: u64, members: &[IdentityId]) -> Result<(), StorageError> {
        let err = |e: sqlx::Error| map_error(&e, "external_identity_group_memberships");
        let sql = if members.is_empty() {
            "DELETE FROM external_identity_group_memberships WHERE external_group_id = ?".to_owned()
        } else {
            format!(
                "DELETE FROM external_identity_group_memberships WHERE external_group_id = ? AND external_identity_id NOT IN ({})",
                Self::placeholders(members.len())
            )
        };
        let mut q = sqlx::query(sqlx::AssertSqlSafe(sql)).bind(group);
        for m in members {
            q = q.bind(m.0);
        }
        q.execute(&mut *conn).await.map_err(err)?;
        for m in members {
            sqlx::query(
                "INSERT IGNORE INTO external_identity_group_memberships (external_group_id, external_identity_id, created_at, updated_at) \
                 VALUES (?, ?, UTC_TIMESTAMP(), UTC_TIMESTAMP())",
            )
            .bind(group)
            .bind(m.0)
            .execute(&mut *conn)
            .await
            .map_err(err)?;
        }
        Ok(())
    }

    /// Deletes identities and what hangs off them.
    ///
    /// # Parameters:
    /// - `conn`: the transaction.
    /// - `where_clause`: selects `external_identities` rows (alias-free; constants and placeholders).
    /// - `binds`: the values.
    ///
    /// # Errors
    /// A storage error from the writes.
    async fn delete_identities_where(conn: &mut MySqlConnection, where_clause: &str, binds: &[u64]) -> Result<(), StorageError> {
        for (table, col) in [
            ("external_identity_attributes", "external_identity_id"),
            ("external_identity_sessions", "external_identity_id"),
            ("external_identity_group_memberships", "external_identity_id"),
        ] {
            let sql = format!("DELETE FROM {table} WHERE {col} IN (SELECT id FROM external_identities WHERE {where_clause})");
            let mut q = sqlx::query(sqlx::AssertSqlSafe(sql));
            for b in binds {
                q = q.bind(*b);
            }
            q.execute(&mut *conn).await.map_err(|e| map_error(&e, table))?;
        }
        let mut q = sqlx::query(sqlx::AssertSqlSafe(format!("DELETE FROM external_identities WHERE {where_clause}")));
        for b in binds {
            q = q.bind(*b);
        }
        q.execute(&mut *conn).await.map_err(|e| map_error(&e, "external_identities"))?;
        Ok(())
    }

    /// `StatelessAuthenticationToken.synthetic_id` (FNV-1a 64 over the JTI,
    /// top bit cleared): the `credential_id` of a JTI row.
    fn synthetic_id(jti: &str) -> u64 {
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for b in jti.bytes() {
            hash = (hash ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
        }
        hash & 0x7FFF_FFFF_FFFF_FFFF
    }

    /// A JTI as its 16 bytes (`UUIDType#serialize`).
    fn jti_bytes(jti: &str) -> Result<Vec<u8>, StorageError> {
        let hex: String = jti.chars().filter(|c| *c != '-').collect();
        if hex.len() != 32 {
            return Err(StorageError::Other(format!("jti {jti:?} is not a UUID")));
        }
        (0..16)
            .map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16))
            .collect::<Result<Vec<u8>, _>>()
            .map_err(|_| StorageError::Other(format!("jti {jti:?} is not a UUID")))
    }

    /// 16 bytes as a lowercase GUID (`UUIDType#deserialize`).
    fn jti_text(bytes: &[u8]) -> String {
        let h: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        if h.len() != 32 {
            return h;
        }
        format!("{}-{}-{}-{}-{}", &h[0..8], &h[8..12], &h[12..16], &h[16..20], &h[20..32])
    }

    /// Loads credential authorizations.
    ///
    /// # Parameters:
    /// - `where_clause`: SQL after `WHERE` (constants and placeholders only).
    /// - `binds`: the values.
    ///
    /// # Returns
    /// The authorizations, ordered by id.
    ///
    /// # Errors
    /// A storage error from the read, or a row that does not decode.
    async fn load_auths(&self, where_clause: &str, binds: Vec<Bind>) -> Result<Vec<CredentialAuthorization>, StorageError> {
        let table = "organization_credential_authorizations";
        let mut q = sqlx::query(sqlx::AssertSqlSafe(format!("{AUTH_SELECT} WHERE {where_clause} ORDER BY id")));
        for b in binds {
            q = b.bind_to(q);
        }
        let rows = q.fetch_all(&self.pool).await.map_err(|e| map_error(&e, table))?;
        rows.iter()
            .map(|row| {
                let e = |x: sqlx::Error| Self::bad(table, x);
                let ty: String = row.try_get("credential_type").map_err(e)?;
                let id: u64 = row.try_get("credential_id").map_err(e)?;
                let jti: Option<Vec<u8>> = row.try_get("jti").map_err(e)?;
                let credential = match (ty.as_str(), jti) {
                    ("JTI", Some(j)) => CredentialRef::Jti(Self::jti_text(&j)),
                    ("OauthAccess", _) => CredentialRef::OauthAccess(id),
                    ("PublicKey", _) => CredentialRef::PublicKey(id),
                    (other, _) => return Err(Self::bad(table, format!("credential_type {other}"))),
                };
                let fingerprint: Option<Vec<u8>> = row.try_get("fingerprint_sha256").map_err(e)?;
                Ok(CredentialAuthorization {
                    id: CredentialAuthorizationId(row.try_get("id").map_err(e)?),
                    org: OrgId(row.try_get("organization_id").map_err(e)?),
                    credential,
                    actor: UserId(row.try_get("actor_id").map_err(e)?),
                    is_application: row.try_get("is_application").map_err(e)?,
                    token_last_eight: row.try_get("token_last_eight").map_err(e)?,
                    fingerprint_sha256: fingerprint.map(|f| String::from_utf8_lossy(&f).into_owned()),
                    expires_at: row.try_get("expires_at_timestamp").map_err(e)?,
                    created_at: row.try_get("created").map_err(e)?,
                    updated_at: row.try_get("updated").map_err(e)?,
                    revoked_at: row.try_get("revoked").map_err(e)?,
                    revoked_by: row.try_get::<Option<u64>, _>("revoked_by_id").map_err(e)?.map(UserId),
                })
            })
            .collect()
    }

    /// Writes the columns of a credential authorization.
    ///
    /// # Parameters:
    /// - `auth`: the authorization; `auth.id.0 == 0` inserts.
    ///
    /// # Returns
    /// The row id.
    ///
    /// # Errors
    /// `Conflict` on a duplicate fingerprint; another storage error from the write.
    async fn write_auth(&self, auth: &CredentialAuthorization) -> Result<u64, StorageError> {
        let table = "organization_credential_authorizations";
        let (credential_id, jti) = match &auth.credential {
            CredentialRef::OauthAccess(id) | CredentialRef::PublicKey(id) => (*id, None),
            CredentialRef::Jti(j) => (Self::synthetic_id(j), Some(Self::jti_bytes(j)?)),
        };
        let sql = if auth.id.0 == 0 {
            format!(
                "INSERT INTO {table} (organization_id, credential_id, credential_type, actor_id, actor_type, jti, \
                 expires_at_timestamp, token_last_eight, fingerprint_sha256, is_application, revoked_by_id, \
                 created_at, updated_at, revoked_at) VALUES (?, ?, ?, ?, 'User', ?, ?, ?, ?, ?, ?, {AT}, {AT}, {AT})"
            )
        } else {
            format!(
                "UPDATE {table} SET organization_id = ?, credential_id = ?, credential_type = ?, actor_id = ?, jti = ?, \
                 expires_at_timestamp = ?, token_last_eight = ?, fingerprint_sha256 = ?, is_application = ?, \
                 revoked_by_id = ?, created_at = {AT}, updated_at = {AT}, revoked_at = {AT} WHERE id = ?"
            )
        };
        let mut q = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(auth.org.0)
            .bind(credential_id)
            .bind(auth.credential.credential_type().as_str())
            .bind(auth.actor.0)
            .bind(jti)
            .bind(auth.expires_at)
            .bind(auth.token_last_eight.as_deref())
            .bind(auth.fingerprint_sha256.as_deref().map(str::as_bytes))
            .bind(auth.is_application)
            .bind(auth.revoked_by.map(|u| u.0))
            .bind(auth.created_at)
            .bind(auth.updated_at)
            .bind(auth.revoked_at);
        if auth.id.0 != 0 {
            q = q.bind(auth.id.0);
        }
        let r = q.execute(&self.pool).await.map_err(|e| map_error(&e, table))?;
        Ok(if auth.id.0 == 0 { r.last_insert_id() } else { auth.id.0 })
    }

    /// Writes an identity's row and attributes in a transaction.
    ///
    /// # Parameters:
    /// - `identity`: the identity; `identity.id.0 == 0` inserts with a new GUID.
    ///
    /// # Returns
    /// The row id.
    ///
    /// # Errors
    /// `Conflict` on a unique key (provider and user, provider and external
    /// id); `Other` when the target has no provider; another storage error.
    async fn write_identity(&self, identity: &ExternalIdentity) -> Result<u64, StorageError> {
        let table = "external_identities";
        let err = |e: sqlx::Error| map_error(&e, table);
        let mut tx = self.pool.begin().await.map_err(err)?;
        let provider = Self::require_provider(&mut tx, identity.provider).await?;
        let id = if identity.id.0 == 0 {
            let sql = format!(
                "INSERT INTO external_identities (user_id, provider_id, provider_type, guid, external_id, user_name, name_id, \
                 business_id, created_at, updated_at, disabled_at, deleted_at) \
                 VALUES (?, ?, ?, UUID(), ?, ?, ?, ?, {AT}, {AT}, {AT}, {AT})"
            );
            sqlx::query(sqlx::AssertSqlSafe(sql))
                .bind(identity.user.map(|u| u.0))
                .bind(provider)
                .bind(identity.provider.provider_type())
                .bind(identity.external_id.as_deref())
                .bind(identity.user_name.as_deref())
                .bind(identity.name_id.as_deref())
                .bind(Self::business_of(identity.provider))
                .bind(identity.created_at)
                .bind(identity.updated_at)
                .bind(identity.disabled_at)
                .bind(identity.deleted_at)
                .execute(&mut *tx)
                .await
                .map_err(err)?
                .last_insert_id()
        } else {
            let sql = format!(
                "UPDATE external_identities SET user_id = ?, provider_id = ?, provider_type = ?, external_id = ?, user_name = ?, \
                 name_id = ?, business_id = ?, created_at = {AT}, updated_at = {AT}, disabled_at = {AT}, deleted_at = {AT} \
                 WHERE id = ?"
            );
            sqlx::query(sqlx::AssertSqlSafe(sql))
                .bind(identity.user.map(|u| u.0))
                .bind(provider)
                .bind(identity.provider.provider_type())
                .bind(identity.external_id.as_deref())
                .bind(identity.user_name.as_deref())
                .bind(identity.name_id.as_deref())
                .bind(Self::business_of(identity.provider))
                .bind(identity.created_at)
                .bind(identity.updated_at)
                .bind(identity.disabled_at)
                .bind(identity.deleted_at)
                .bind(identity.id.0)
                .execute(&mut *tx)
                .await
                .map_err(err)?;
            identity.id.0
        };
        Self::put_attributes(&mut tx, id, "scim", &identity.scim).await?;
        Self::put_attributes(&mut tx, id, "saml", &identity.saml).await?;
        tx.commit().await.map_err(err)?;
        Ok(id)
    }

    /// Writes a group's row and members in a transaction.
    ///
    /// # Parameters:
    /// - `group`: the group; `group.id.0 == 0` inserts with a new GUID.
    ///
    /// # Returns
    /// The row id.
    ///
    /// # Errors
    /// `Conflict` when the external id is taken under the provider; `Other`
    /// when the target has no provider; another storage error.
    async fn write_group(&self, group: &ExternalGroup) -> Result<u64, StorageError> {
        let table = "external_groups";
        let err = |e: sqlx::Error| map_error(&e, table);
        let mut tx = self.pool.begin().await.map_err(err)?;
        let provider = Self::require_provider(&mut tx, group.provider).await?;
        let id = if group.id.0 == 0 {
            let sql = format!(
                "INSERT INTO external_groups (provider_id, provider_type, external_id, display_name, guid, business_id, \
                 created_at, updated_at, deleted_at) VALUES (?, ?, ?, ?, UUID(), ?, {AT}, {AT}, {AT})"
            );
            sqlx::query(sqlx::AssertSqlSafe(sql))
                .bind(provider)
                .bind(group.provider.provider_type())
                .bind(&group.external_id)
                .bind(&group.display_name)
                .bind(Self::business_of(group.provider))
                .bind(group.created_at)
                .bind(group.updated_at)
                .bind(group.deleted_at)
                .execute(&mut *tx)
                .await
                .map_err(err)?
                .last_insert_id()
        } else {
            let sql = format!(
                "UPDATE external_groups SET provider_id = ?, provider_type = ?, external_id = ?, display_name = ?, \
                 business_id = ?, created_at = {AT}, updated_at = {AT}, deleted_at = {AT} WHERE id = ?"
            );
            sqlx::query(sqlx::AssertSqlSafe(sql))
                .bind(provider)
                .bind(group.provider.provider_type())
                .bind(&group.external_id)
                .bind(&group.display_name)
                .bind(Self::business_of(group.provider))
                .bind(group.created_at)
                .bind(group.updated_at)
                .bind(group.deleted_at)
                .bind(group.id.0)
                .execute(&mut *tx)
                .await
                .map_err(err)?;
            group.id.0
        };
        Self::put_members(&mut tx, id, &group.members).await?;
        tx.commit().await.map_err(err)?;
        Ok(id)
    }
}

/// A bound value of a dynamic query.
enum Bind {
    U64(u64),
    Text(String),
}

impl Bind {
    /// Binds the value.
    ///
    /// # Parameters:
    /// - `q`: the query.
    ///
    /// # Returns
    /// The query with the value bound.
    fn bind_to<'q>(
        self,
        q: sqlx::query::Query<'q, sqlx::MySql, sqlx::mysql::MySqlArguments>,
    ) -> sqlx::query::Query<'q, sqlx::MySql, sqlx::mysql::MySqlArguments> {
        match self {
            Bind::U64(v) => q.bind(v),
            Bind::Text(v) => q.bind(v),
        }
    }
}

impl SsoStore for MysqlSsoStore {
    async fn provider(&self, target: ProviderTarget) -> Result<Option<SamlProvider>, StorageError> {
        let (table, col, owner) = Self::provider_table(target);
        let sql = format!(
            "SELECT *, TIMESTAMPDIFF(SECOND, '1970-01-01 00:00:00', created_at) AS created, \
             TIMESTAMPDIFF(SECOND, '1970-01-01 00:00:00', updated_at) AS updated \
             FROM {table} WHERE {col} = ? ORDER BY id LIMIT 1"
        );
        let row = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(owner)
            .fetch_optional(&self.pool)
            .await
            .map_err(|e| map_error(&e, table))?;
        row.map(|r| Self::provider_from_row(&r, target)).transpose()
    }

    async fn save_provider(&self, p: SamlProvider) -> Result<(), StorageError> {
        let (table, col, owner) = Self::provider_table(p.target);
        let err = |e: sqlx::Error| map_error(&e, table);
        let mut tx = self.pool.begin().await.map_err(err)?;
        let existing = Self::provider_id(&mut tx, p.target).await?;
        let extra_cols = match p.target {
            ProviderTarget::Org(_) => "enforced = ?, session_length_in_minutes = ?",
            ProviderTarget::Business(_) => {
                "provisioning_enabled = ?, saml_deprovisioning_enabled = ?, scim_deprovisioning_enabled = ?, scim_provisioning_state = ?"
            }
        };
        let common = format!(
            "sso_url = ?, issuer = ?, idp_certificate = ?, disable_admin_demote = ?, digest_method = ?, signature_method = ?, \
             encrypted_assertions = ?, encryption_method = ?, created_at = {AT}, updated_at = {AT}, {extra_cols}"
        );
        let sql = match existing {
            Some(_) => format!("UPDATE {table} SET {common} WHERE id = ?"),
            None => format!(
                "INSERT INTO {table} SET {col} = ?, secret = '', recovery_secret = '', {common}"
            ),
        };
        let mut q = sqlx::query(sqlx::AssertSqlSafe(sql));
        if existing.is_none() {
            q = q.bind(owner);
        }
        q = q
            .bind(&p.sso_url)
            .bind(p.issuer.as_deref())
            .bind(&p.idp_certificate)
            .bind(p.disable_admin_demote)
            .bind(p.digest_method.code())
            .bind(p.signature_method.code())
            .bind(p.encrypted_assertions)
            .bind(p.encryption_method.code())
            .bind(p.created_at)
            .bind(p.updated_at);
        q = match p.target {
            ProviderTarget::Org(_) => q.bind(p.enforced).bind(p.session_length_in_minutes.map(|m| m.max(0) as u64)),
            ProviderTarget::Business(_) => q
                .bind(p.provisioning_enabled)
                .bind(p.saml_deprovisioning_enabled)
                .bind(p.scim_deprovisioning_enabled)
                .bind(match p.scim_provisioning_state {
                    ScimProvisioningState::Disabled => 0i8,
                    ScimProvisioningState::Enabled => 1i8,
                }),
        };
        if let Some(id) = existing {
            q = q.bind(id);
        }
        q.execute(&mut *tx).await.map_err(err)?;
        tx.commit().await.map_err(err)
    }

    async fn delete_provider(&self, target: ProviderTarget) -> Result<bool, StorageError> {
        let (table, _, _) = Self::provider_table(target);
        let err = |e: sqlx::Error| map_error(&e, table);
        let mut tx = self.pool.begin().await.map_err(err)?;
        let Some(id) = Self::provider_id(&mut tx, target).await? else { return Ok(false) };
        let ty = target.provider_type();
        let ty_id = |q: sqlx::query::Query<'static, sqlx::MySql, sqlx::mysql::MySqlArguments>| q.bind(ty).bind(id);
        // Identities under the provider, with their attributes, sessions and memberships.
        let where_clause = match target {
            ProviderTarget::Org(_) => "provider_type = 'Organization::SamlProvider' AND provider_id = ?",
            ProviderTarget::Business(_) => "provider_type = 'Business::SamlProvider' AND provider_id = ?",
        };
        Self::delete_identities_where(&mut tx, where_clause, &[id]).await?;
        ty_id(sqlx::query(
            "DELETE FROM external_identity_group_memberships WHERE external_group_id IN \
             (SELECT id FROM external_groups WHERE provider_type = ? AND provider_id = ?)",
        ))
        .execute(&mut *tx)
        .await
        .map_err(|e| map_error(&e, "external_identity_group_memberships"))?;
        ty_id(sqlx::query("DELETE FROM external_groups WHERE provider_type = ? AND provider_id = ?"))
            .execute(&mut *tx)
            .await
            .map_err(|e| map_error(&e, "external_groups"))?;
        sqlx::query(sqlx::AssertSqlSafe(format!("DELETE FROM {table} WHERE id = ?")))
            .bind(id)
            .execute(&mut *tx)
            .await
            .map_err(err)?;
        tx.commit().await.map_err(err)?;
        Ok(true)
    }

    async fn identities(&self, target: ProviderTarget, query: IdentityQuery) -> Result<Vec<ExternalIdentity>, StorageError> {
        let mut conn = self.pool.acquire().await.map_err(|e| map_error(&e, "external_identities"))?;
        let Some(provider) = Self::provider_id(&mut conn, target).await? else { return Ok(Vec::new()) };
        drop(conn);
        let mut binds = vec![Bind::Text(target.provider_type().to_owned()), Bind::U64(provider)];
        // The columns' collation (utf8mb3_general_ci, PAD SPACE) compares as `ci_eq` does.
        let extra = match query {
            IdentityQuery::All => "",
            IdentityQuery::User(u) => {
                binds.push(Bind::U64(u.0));
                " AND i.user_id = ?"
            }
            IdentityQuery::NameId(n) => {
                binds.push(Bind::Text(n));
                " AND i.name_id = ?"
            }
            IdentityQuery::Filter(IdentityFilter::Guid(g)) => {
                binds.push(Bind::Text(g));
                " AND i.guid = ?"
            }
            IdentityQuery::Filter(IdentityFilter::ExternalId(x)) => {
                binds.push(Bind::Text(x));
                " AND i.external_id = ?"
            }
            IdentityQuery::Filter(IdentityFilter::UserName(u)) => {
                binds.push(Bind::Text(u));
                " AND i.user_name = ?"
            }
            IdentityQuery::Filter(IdentityFilter::Attribute { name, value }) => {
                binds.push(Bind::Text(name));
                binds.push(Bind::Text(value));
                " AND EXISTS (SELECT 1 FROM external_identity_attributes a WHERE a.external_identity_id = i.id \
                 AND a.scheme = 'scim' AND a.name = ? AND a.value = ?)"
            }
        };
        self.load_identities(&format!("i.provider_type = ? AND i.provider_id = ?{extra}"), binds).await
    }

    async fn identity_by_guid<'a>(&'a self, target: ProviderTarget, guid: &'a str) -> Result<Option<ExternalIdentity>, StorageError> {
        let found = self.identities(target, IdentityQuery::Filter(IdentityFilter::Guid(guid.to_owned()))).await?;
        Ok(found.into_iter().next())
    }

    async fn identities_by_ids<'a>(&'a self, ids: &'a [IdentityId]) -> Result<Vec<ExternalIdentity>, StorageError> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let found = self
            .load_identities(&format!("i.id IN ({})", Self::placeholders(ids.len())), ids.iter().map(|i| Bind::U64(i.0)).collect())
            .await?;
        Ok(ids.iter().filter_map(|id| found.iter().find(|i| i.id == *id).cloned()).collect())
    }

    async fn insert_identity(&self, identity: ExternalIdentity) -> Result<ExternalIdentity, StorageError> {
        let id = self.write_identity(&ExternalIdentity { id: IdentityId(0), ..identity }).await?;
        self.load_identities("i.id = ?", vec![Bind::U64(id)])
            .await?
            .into_iter()
            .next()
            .ok_or_else(|| StorageError::Other("external_identities: inserted row is gone".into()))
    }

    async fn update_identity(&self, identity: ExternalIdentity) -> Result<(), StorageError> {
        self.write_identity(&identity).await.map(|_| ())
    }

    async fn delete_identity(&self, id: IdentityId) -> Result<(), StorageError> {
        let err = |e: sqlx::Error| map_error(&e, "external_identities");
        let mut tx = self.pool.begin().await.map_err(err)?;
        Self::delete_identities_where(&mut tx, "id = ?", &[id.0]).await?;
        tx.commit().await.map_err(err)
    }

    async fn groups(&self, target: ProviderTarget, filter: Option<GroupFilter>) -> Result<Vec<ExternalGroup>, StorageError> {
        let mut conn = self.pool.acquire().await.map_err(|e| map_error(&e, "external_groups"))?;
        let Some(provider) = Self::provider_id(&mut conn, target).await? else { return Ok(Vec::new()) };
        drop(conn);
        let mut binds = vec![Bind::Text(target.provider_type().to_owned()), Bind::U64(provider)];
        let extra = match filter {
            None => "",
            Some(GroupFilter::Guid(x)) => {
                binds.push(Bind::Text(x));
                " AND g.guid = ?"
            }
            Some(GroupFilter::ExternalId(x)) => {
                binds.push(Bind::Text(x));
                " AND g.external_id = ?"
            }
            Some(GroupFilter::DisplayName(x)) => {
                binds.push(Bind::Text(x));
                " AND g.display_name = ?"
            }
            Some(GroupFilter::Unsupported) => return Ok(Vec::new()),
        };
        self.load_groups(&format!("g.provider_type = ? AND g.provider_id = ?{extra}"), binds).await
    }

    async fn group_by_guid<'a>(&'a self, target: ProviderTarget, guid: &'a str) -> Result<Option<ExternalGroup>, StorageError> {
        Ok(self.groups(target, Some(GroupFilter::Guid(guid.to_owned()))).await?.into_iter().next())
    }

    async fn insert_group(&self, group: ExternalGroup) -> Result<ExternalGroup, StorageError> {
        let id = self.write_group(&ExternalGroup { id: GroupId(0), ..group }).await?;
        self.load_groups("g.id = ?", vec![Bind::U64(id)])
            .await?
            .into_iter()
            .next()
            .ok_or_else(|| StorageError::Other("external_groups: inserted row is gone".into()))
    }

    async fn update_group(&self, group: ExternalGroup) -> Result<(), StorageError> {
        self.write_group(&group).await.map(|_| ())
    }

    async fn credential_authorizations(&self, org: OrgId) -> Result<Vec<CredentialAuthorization>, StorageError> {
        self.load_auths("organization_id = ?", vec![Bind::U64(org.0)]).await
    }

    async fn authorizations_for_credential<'a>(&'a self, credential: &'a CredentialRef) -> Result<Vec<CredentialAuthorization>, StorageError> {
        match credential {
            CredentialRef::Jti(j) => {
                let bytes = Self::jti_bytes(j)?;
                // `jti` is binary; bound as hex to keep `Bind` small.
                let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
                self.load_auths("credential_type = 'JTI' AND jti = UNHEX(?)", vec![Bind::Text(hex)]).await
            }
            other => {
                self.load_auths(
                    "credential_type = ? AND credential_id = ?",
                    vec![
                        Bind::Text(other.credential_type().as_str().to_owned()),
                        Bind::U64(other.credential_id().unwrap_or_default()),
                    ],
                )
                .await
            }
        }
    }

    async fn credential_authorization(&self, id: CredentialAuthorizationId) -> Result<Option<CredentialAuthorization>, StorageError> {
        Ok(self.load_auths("id = ?", vec![Bind::U64(id.0)]).await?.into_iter().next())
    }

    async fn insert_credential_authorization(&self, auth: CredentialAuthorization) -> Result<CredentialAuthorization, StorageError> {
        let id = self.write_auth(&CredentialAuthorization { id: CredentialAuthorizationId(0), ..auth.clone() }).await?;
        Ok(CredentialAuthorization { id: CredentialAuthorizationId(id), ..auth })
    }

    async fn update_credential_authorization(&self, auth: CredentialAuthorization) -> Result<(), StorageError> {
        self.write_auth(&auth).await.map(|_| ())
    }

    async fn delete_credential_authorizations<'a>(&'a self, actor: UserId, orgs: &'a [OrgId]) -> Result<usize, StorageError> {
        if orgs.is_empty() {
            return Ok(0);
        }
        let sql = format!(
            "DELETE FROM organization_credential_authorizations WHERE actor_id = ? AND organization_id IN ({})",
            Self::placeholders(orgs.len())
        );
        let mut q = sqlx::query(sqlx::AssertSqlSafe(sql)).bind(actor.0);
        for o in orgs {
            q = q.bind(o.0);
        }
        let r = q.execute(&self.pool).await.map_err(|e| map_error(&e, "organization_credential_authorizations"))?;
        Ok(r.rows_affected() as usize)
    }

    async fn sessions(&self, identity: IdentityId) -> Result<Vec<ExternalIdentitySession>, StorageError> {
        let table = "external_identity_sessions";
        let rows = sqlx::query(
            "SELECT id, user_session_id, external_identity_id, \
             TIMESTAMPDIFF(SECOND, '1970-01-01 00:00:00', expires_at) AS expires, \
             TIMESTAMPDIFF(SECOND, '1970-01-01 00:00:00', created_at) AS created \
             FROM external_identity_sessions WHERE external_identity_id = ? ORDER BY id",
        )
        .bind(identity.0)
        .fetch_all(&self.pool)
        .await
        .map_err(|e| map_error(&e, table))?;
        rows.iter()
            .map(|r| {
                let e = |x: sqlx::Error| Self::bad(table, x);
                Ok(ExternalIdentitySession {
                    id: SessionId(r.try_get("id").map_err(e)?),
                    user_session_id: UserSessionId(r.try_get("user_session_id").map_err(e)?),
                    external_identity_id: IdentityId(r.try_get("external_identity_id").map_err(e)?),
                    expires_at: r.try_get("expires").map_err(e)?,
                    created_at: r.try_get("created").map_err(e)?,
                })
            })
            .collect()
    }

    async fn insert_session(&self, session: ExternalIdentitySession) -> Result<ExternalIdentitySession, StorageError> {
        let sql = format!(
            "INSERT INTO external_identity_sessions (user_session_id, external_identity_id, expires_at, created_at, updated_at) \
             VALUES (?, ?, {AT}, {AT}, {AT})"
        );
        let r = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(session.user_session_id.0)
            .bind(session.external_identity_id.0)
            .bind(session.expires_at)
            .bind(session.created_at)
            .bind(session.created_at)
            .execute(&self.pool)
            .await
            .map_err(|e| map_error(&e, "external_identity_sessions"))?;
        Ok(ExternalIdentitySession { id: SessionId(r.last_insert_id()), ..session })
    }
}
