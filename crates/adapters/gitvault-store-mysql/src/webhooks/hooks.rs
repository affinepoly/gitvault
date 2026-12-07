//! `HookStore` over the legacy hooks tables.
//!
//! # Storage mapping
//!
//! | `Hook` field | Legacy storage |
//! |---|---|
//! | `id` | `hooks.id` |
//! | `target` | `hooks.installation_target_type` / `installation_target_id` ([`crate::webhooks::legacy`]); Organization is stored as "User" (hook.rb:109) |
//! | `name` | `hooks.name` (`NULL` reads as `""`) |
//! | `active` | `hooks.active` (`tinyint(1) DEFAULT '0'`, `NULL` reads as `false`) |
//! | `events` | `hook_event_subscriptions.name` where `subscriber_type = 'Hook'` (hook.rb:44-48), ordered by id |
//! | `config` | `hook_config_attributes` `key` / `value`; blank values are not stored and are skipped on read (hook_config_attribute.rb:45, :83) |
//!
//! Not modelled, kept untouched on update and left to their defaults on
//! insert: `confirmed`, `creator_id`, `oauth_application_id`,
//! `pinned_api_version`. `created_at` / `updated_at` are set to UTC now.
//!
//! `hook_config_attributes.value` is encrypted (legacy: `encrypts :value`,
//! hook_config_attribute.rb:6). Values pass through a [`ConfigCodec`]; the
//! implementation for `gitvault_secrets::AeadCodec` encrypts every value with
//! the column key of [`CONFIG_COLUMN`], bound to the hook id and config key,
//! and refuses Active Record ciphertext rather than returning it.
//!
//! # Atomicity
//!
//! [`MysqlHookStore::save`] runs in one transaction: it locks the target's
//! hook rows (`SELECT ... FOR UPDATE` on `index_hooks_installation_target`,
//! whose next-key locks also block concurrent inserts for the same target),
//! loads them as siblings, runs the caller's validation (hook limit,
//! duplicates: `gitvault_webhooks::hook::validate`), and then writes the
//! `hooks` row and the config / subscription diffs. Legacy saves the same
//! three tables in one Active Record transaction (`autosave: true`,
//! hook.rb:44-52). [`MysqlHookStore::delete`] removes the three tables' rows in
//! one transaction.

use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;

use gitvault_core::{RepoId, StorageError};
use gitvault_webhooks::consumer::HookStore;
use gitvault_webhooks::events::TargetKind;
use gitvault_webhooks::hook::{Hook, HookError, HookTarget};
use sqlx::mysql::MySqlRow;
use sqlx::{MySqlConnection, MySqlPool, Row};

use gitvault_secrets::{SecretCodec, SecretField};

use crate::webhooks::legacy::{self, SUBSCRIBER_HOOK};
use crate::webhooks::{bad_data, map_error, port_error};

/// The column [`ConfigCodec`] values are stored in.
pub const CONFIG_COLUMN: &str = "hook_config_attributes.value";

/// Encrypts and decrypts `hook_config_attributes.value`.
pub trait ConfigCodec: Send + Sync {
    /// Encodes one config value.
    ///
    /// # Parameters:
    /// - `hook_id`: the hook the value belongs to.
    /// - `key`: the config key.
    /// - `value`: the plaintext.
    ///
    /// # Returns
    /// The bytes to store.
    ///
    /// # Errors
    /// When the value cannot be encoded.
    fn encode(&self, hook_id: u64, key: &str, value: &str) -> Result<Vec<u8>, StorageError>;

    /// Decodes one stored config value.
    ///
    /// # Parameters:
    /// - `hook_id`: the hook the row belongs to.
    /// - `key`: the config key.
    /// - `raw`: the stored bytes.
    ///
    /// # Returns
    /// The plaintext.
    ///
    /// # Errors
    /// When the bytes do not decode for this hook and key (fail closed).
    fn decode(&self, hook_id: u64, key: &str, raw: &[u8]) -> Result<String, StorageError>;
}

impl<T: SecretCodec> ConfigCodec for T {
    fn encode(&self, hook_id: u64, key: &str, value: &str) -> Result<Vec<u8>, StorageError> {
        SecretCodec::encode(self, SecretField::new(CONFIG_COLUMN, &format!("{hook_id}/{key}")), value)
    }

    fn decode(&self, hook_id: u64, key: &str, raw: &[u8]) -> Result<String, StorageError> {
        SecretCodec::decode(self, SecretField::new(CONFIG_COLUMN, &format!("{hook_id}/{key}")), raw)
            .map_err(|_| bad_data(format!("hook {hook_id} config {key:?} does not decrypt")))
    }
}

// ---------------------------------------------------------------------------
// Rows and pure mappings
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HookRow {
    pub id: u64,
    pub name: Option<String>,
    pub active: Option<bool>,
    pub target_type: String,
    pub target_id: u64,
}

/// Ruby `blank?` for strings.
fn blank(s: &str) -> bool {
    s.trim().is_empty()
}

/// Builds a `Hook` from its rows. `config` holds decoded `(key, value)`
/// pairs; `events` the subscription names in id order. See
/// [`legacy::target_kind_from`] for `user_is_org`.
pub fn hook_from_rows(
    row: HookRow,
    config: Vec<(String, String)>,
    events: Vec<String>,
    user_is_org: Option<bool>,
) -> Result<Hook, StorageError> {
    let kind = legacy::target_kind_from(&row.target_type, user_is_org)?;
    Ok(Hook {
        id: Some(row.id),
        target: HookTarget { kind, id: row.target_id },
        name: row.name.unwrap_or_default(),
        active: row.active.unwrap_or(false),
        events,
        config: config.into_iter().filter(|(_, v)| !blank(v)).collect(),
    })
}

/// A change to `hook_config_attributes`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConfigOp {
    Delete { id: u64 },
    Update { id: u64, key: String, value: String },
    Insert { key: String, value: String },
}

/// Diff of existing `(id, key, decoded value)` rows against the desired
/// config (`set_config`, hook_config_attribute.rb:57-73). Blank desired
/// values are removals.
pub fn config_ops(existing: &[(u64, String, String)], desired: &BTreeMap<String, String>) -> Vec<ConfigOp> {
    let desired: BTreeMap<&str, &str> =
        desired.iter().filter(|(_, v)| !blank(v)).map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let mut ops = Vec::new();
    let mut seen = BTreeSet::new();
    for (id, key, value) in existing {
        match desired.get(key.as_str()) {
            Some(want) if seen.insert(key.as_str()) => {
                if value != want {
                    ops.push(ConfigOp::Update { id: *id, key: key.clone(), value: (*want).to_owned() });
                }
            }
            _ => ops.push(ConfigOp::Delete { id: *id }),
        }
    }
    for (k, v) in desired {
        if !seen.contains(k) {
            ops.push(ConfigOp::Insert { key: k.to_owned(), value: v.to_owned() });
        }
    }
    ops
}

/// Diff of existing `(id, name)` subscriptions against the desired names
/// (`names=`, hook_event_subscription.rb:45-56: unique, order kept).
/// Returns `(ids to delete, names to insert)`.
pub fn event_ops(existing: &[(u64, String)], desired: &[String]) -> (Vec<u64>, Vec<String>) {
    let mut want = Vec::new();
    for n in desired {
        if !want.contains(n) {
            want.push(n.clone());
        }
    }
    let mut keep = BTreeSet::new();
    let mut delete = Vec::new();
    for (id, name) in existing {
        if want.contains(name) && keep.insert(name.clone()) {
            continue;
        }
        delete.push(*id);
    }
    let insert = want.into_iter().filter(|n| !keep.contains(n)).collect();
    (delete, insert)
}

// ---------------------------------------------------------------------------
// Queries
// ---------------------------------------------------------------------------

fn se(table: &'static str) -> impl Fn(sqlx::Error) -> StorageError {
    move |e| map_error(&e, table)
}

const HOOK_COLUMNS: &str = "id, name, active, installation_target_type, installation_target_id";

fn hook_row(r: &MySqlRow) -> Result<HookRow, sqlx::Error> {
    Ok(HookRow {
        id: r.try_get("id")?,
        name: r.try_get("name")?,
        active: r.try_get("active")?,
        target_type: r.try_get("installation_target_type")?,
        target_id: r.try_get("installation_target_id")?,
    })
}

fn placeholders(n: usize) -> String {
    vec!["?"; n].join(", ")
}

/// Config rows `(id, hook_id, key, raw value)` for `hook_ids`.
async fn config_rows(
    conn: &mut MySqlConnection,
    hook_ids: &[u64],
    lock: bool,
) -> Result<Vec<(u64, u64, String, Vec<u8>)>, StorageError> {
    if hook_ids.is_empty() {
        return Ok(Vec::new());
    }
    // Built from constants and `?` placeholders only.
    let sql = format!(
        "SELECT id, hook_id, `key`, value FROM hook_config_attributes WHERE hook_id IN ({}) ORDER BY id{}",
        placeholders(hook_ids.len()),
        if lock { " FOR UPDATE" } else { "" }
    );
    let mut q = sqlx::query(sqlx::AssertSqlSafe(sql));
    for id in hook_ids {
        q = q.bind(*id);
    }
    let rows = q.fetch_all(&mut *conn).await.map_err(se("hook_config_attributes"))?;
    rows.iter()
        .map(|r| Ok((r.try_get("id")?, r.try_get("hook_id")?, r.try_get("key")?, r.try_get("value")?)))
        .collect::<Result<_, sqlx::Error>>()
        .map_err(se("hook_config_attributes"))
}

/// Subscription rows `(id, hook_id, name)` for `hook_ids`.
async fn event_rows(conn: &mut MySqlConnection, hook_ids: &[u64], lock: bool) -> Result<Vec<(u64, u64, String)>, StorageError> {
    if hook_ids.is_empty() {
        return Ok(Vec::new());
    }
    // Built from constants and `?` placeholders only.
    let sql = format!(
        "SELECT id, subscriber_id, name FROM hook_event_subscriptions \
         WHERE subscriber_type = ? AND subscriber_id IN ({}) ORDER BY id{}",
        placeholders(hook_ids.len()),
        if lock { " FOR UPDATE" } else { "" }
    );
    let mut q = sqlx::query(sqlx::AssertSqlSafe(sql)).bind(SUBSCRIBER_HOOK);
    for id in hook_ids {
        q = q.bind(*id);
    }
    let rows = q.fetch_all(&mut *conn).await.map_err(se("hook_event_subscriptions"))?;
    rows.iter()
        .map(|r| Ok((r.try_get("id")?, r.try_get("subscriber_id")?, r.try_get("name")?)))
        .collect::<Result<_, sqlx::Error>>()
        .map_err(se("hook_event_subscriptions"))
}

#[derive(Clone)]
pub struct MysqlHookStore<C> {
    /// `hooks` keyspace.
    pool: MySqlPool,
    /// `usersd`, only to tell an organization from a user for a "User" row
    /// loaded by id ([`MysqlHookStore::get`]).
    users: Option<MySqlPool>,
    codec: C,
}

impl<C: ConfigCodec> MysqlHookStore<C> {
    pub fn with_codec(pool: MySqlPool, codec: C) -> Self {
        Self { pool, users: None, codec }
    }

    /// Adds the `usersd` pool used by [`MysqlHookStore::get`] for "User" rows.
    pub fn with_users(mut self, users: MySqlPool) -> Self {
        self.users = Some(users);
        self
    }

    /// Loads full hooks for `rows`, preserving their order.
    async fn assemble(
        &self,
        conn: &mut MySqlConnection,
        rows: Vec<HookRow>,
        user_is_org: Option<bool>,
        lock: bool,
    ) -> Result<Vec<Hook>, StorageError> {
        let ids: Vec<u64> = rows.iter().map(|r| r.id).collect();
        let mut configs: BTreeMap<u64, Vec<(String, String)>> = BTreeMap::new();
        for (_, hook_id, key, raw) in config_rows(conn, &ids, lock).await? {
            let value = self.codec.decode(hook_id, &key, &raw)?;
            configs.entry(hook_id).or_default().push((key, value));
        }
        let mut events: BTreeMap<u64, Vec<String>> = BTreeMap::new();
        for (_, hook_id, name) in event_rows(conn, &ids, lock).await? {
            events.entry(hook_id).or_default().push(name);
        }
        rows.into_iter()
            .map(|r| {
                let id = r.id;
                hook_from_rows(r, configs.remove(&id).unwrap_or_default(), events.remove(&id).unwrap_or_default(), user_is_org)
            })
            .collect()
    }

    async fn target_rows(conn: &mut MySqlConnection, target: HookTarget, lock: bool) -> Result<Vec<HookRow>, StorageError> {
        // Built from constants only.
        let sql = format!(
            "SELECT {HOOK_COLUMNS} FROM hooks WHERE installation_target_id = ? AND installation_target_type = ? ORDER BY id{}",
            if lock { " FOR UPDATE" } else { "" }
        );
        let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(target.id)
            .bind(legacy::target_type_for(target.kind))
            .fetch_all(&mut *conn)
            .await
            .map_err(se("hooks"))?;
        rows.iter().map(hook_row).collect::<Result<_, _>>().map_err(se("hooks"))
    }

    /// Every hook installed on `target` (active or not), in id order.
    /// User and organization hooks share the stored type "User": loading
    /// either kind returns the rows for that id, labelled with the asked kind.
    pub async fn hooks_for_target(&self, target: HookTarget) -> Result<Vec<Hook>, StorageError> {
        let mut conn = self.pool.acquire().await.map_err(se("hooks"))?;
        let rows = Self::target_rows(&mut conn, target, false).await?;
        self.assemble(&mut conn, rows, Some(target.kind == TargetKind::Organization), false).await
    }

    /// One hook by id. A "User" row needs the `usersd` pool ([`Self::with_users`]).
    pub async fn get(&self, id: u64) -> Result<Option<Hook>, StorageError> {
        let mut conn = self.pool.acquire().await.map_err(se("hooks"))?;
        let sql = format!("SELECT {HOOK_COLUMNS} FROM hooks WHERE id = ?");
        let row = sqlx::query(sqlx::AssertSqlSafe(sql)).bind(id).fetch_optional(&mut *conn).await.map_err(se("hooks"))?;
        let Some(row) = row.as_ref().map(hook_row).transpose().map_err(se("hooks"))? else {
            return Ok(None);
        };
        let user_is_org = if row.target_type == legacy::target_type::USER {
            Some(self.user_is_org(row.target_id).await?)
        } else {
            None
        };
        Ok(self.assemble(&mut conn, vec![row], user_is_org, false).await?.pop())
    }

    /// `users.type` (STI) for a "User" target, from `usersd`.
    async fn user_is_org(&self, user_id: u64) -> Result<bool, StorageError> {
        let users = self
            .users
            .as_ref()
            .ok_or_else(|| bad_data("hook targets a User row; MysqlHookStore needs the usersd pool (with_users)"))?;
        let ty: Option<Option<String>> = sqlx::query_scalar("SELECT type FROM users WHERE id = ?")
            .bind(user_id)
            .fetch_optional(users)
            .await
            .map_err(se("users"))?;
        let Some(ty) = ty else {
            return Err(bad_data(format!("hook target user {user_id} does not exist")));
        };
        match ty.as_deref().or(Some("User")) {
            Some("Organization") => Ok(true),
            // STI subclasses of User: organization.rb:13, bot.rb:11, mannequin.rb:12,
            // programmatic_access_bot.rb:4; a NULL type is a plain User.
            Some("User") | Some("Bot") | Some("Mannequin") | Some("ProgrammaticAccessBot") => Ok(false),
            other => Err(bad_data(format!("unknown users.type {other:?}"))),
        }
    }

    /// `created_at` and `updated_at` of hooks, in Unix seconds.
    ///
    /// # Parameters:
    /// - `ids`: the hooks.
    ///
    /// # Returns
    /// Ok() and the times by hook id (missing hooks are absent; a NULL
    /// legacy column reads as 0, or as `created_at` for `updated_at`) on
    /// success, Err() otherwise.
    ///
    /// # Errors
    /// When the table cannot be read.
    pub async fn timestamps(&self, ids: &[u64]) -> Result<BTreeMap<u64, (i64, i64)>, StorageError> {
        let mut out = BTreeMap::new();
        for &id in ids {
            let row: Option<(Option<i64>, Option<i64>)> = sqlx::query_as(
                "SELECT TIMESTAMPDIFF(SECOND, '1970-01-01 00:00:00', created_at), \
                 TIMESTAMPDIFF(SECOND, '1970-01-01 00:00:00', updated_at) FROM hooks WHERE id = ?",
            )
            .bind(id)
            .fetch_optional(&self.pool)
            .await
            .map_err(se("hooks"))?;
            if let Some((c, u)) = row {
                out.insert(id, (c.unwrap_or(0), u.or(c).unwrap_or(0)));
            }
        }
        Ok(out)
    }

    /// Saves `hook` in one transaction (see the module docs). `check` gets the
    /// hook and its locked siblings (the target's other hooks) and returns
    /// validation errors; any error rolls back and is returned as `Ok(Err(_))`.
    /// Returns the hook id.
    pub async fn save<F>(&self, hook: &mut Hook, check: F) -> Result<Result<u64, Vec<HookError>>, StorageError>
    where
        F: FnOnce(&mut Hook, &[Hook]) -> Vec<HookError>,
    {
        let mut tx = self.pool.begin().await.map_err(se("transaction"))?;
        let rows = Self::target_rows(&mut tx, hook.target, true).await?;
        if let Some(id) = hook.id {
            if !rows.iter().any(|r| r.id == id) {
                return Err(bad_data(format!("hook {id} does not exist on {}", hook.target.parent_id())));
            }
        }
        let is_org = Some(hook.target.kind == TargetKind::Organization);
        let siblings: Vec<Hook> = self
            .assemble(&mut tx, rows, is_org, true)
            .await?
            .into_iter()
            .filter(|h| h.id != hook.id)
            .collect();
        let errors = check(hook, &siblings);
        if !errors.is_empty() {
            return Ok(Err(errors));
        }

        let id = match hook.id {
            Some(id) => {
                sqlx::query("UPDATE hooks SET name = ?, active = ?, updated_at = UTC_TIMESTAMP() WHERE id = ?")
                    .bind(&hook.name)
                    .bind(hook.active)
                    .bind(id)
                    .execute(&mut *tx)
                    .await
                    .map_err(se("hooks"))?;
                id
            }
            None => sqlx::query(
                "INSERT INTO hooks (name, active, installation_target_type, installation_target_id, created_at, updated_at) \
                 VALUES (?, ?, ?, ?, UTC_TIMESTAMP(), UTC_TIMESTAMP())",
            )
            .bind(&hook.name)
            .bind(hook.active)
            .bind(legacy::target_type_for(hook.target.kind))
            .bind(hook.target.id)
            .execute(&mut *tx)
            .await
            .map_err(se("hooks"))?
            .last_insert_id(),
        };

        // Siblings were loaded without this hook, so read its own rows again (already locked).
        let mut existing = Vec::new();
        for (row_id, _, key, raw) in config_rows(&mut tx, &[id], true).await? {
            let value = self.codec.decode(id, &key, &raw)?;
            existing.push((row_id, key, value));
        }
        for op in config_ops(&existing, &hook.config) {
            match op {
                ConfigOp::Delete { id: row } => {
                    sqlx::query("DELETE FROM hook_config_attributes WHERE id = ?").bind(row).execute(&mut *tx).await
                }
                ConfigOp::Update { id: row, key, value } => {
                    sqlx::query("UPDATE hook_config_attributes SET value = ? WHERE id = ?")
                        .bind(self.codec.encode(id, &key, &value)?)
                        .bind(row)
                        .execute(&mut *tx)
                        .await
                }
                ConfigOp::Insert { key, value } => {
                    sqlx::query("INSERT INTO hook_config_attributes (hook_id, `key`, value) VALUES (?, ?, ?)")
                        .bind(id)
                        .bind(&key)
                        .bind(self.codec.encode(id, &key, &value)?)
                        .execute(&mut *tx)
                        .await
                }
            }
            .map_err(se("hook_config_attributes"))?;
        }

        let existing: Vec<(u64, String)> =
            event_rows(&mut tx, &[id], true).await?.into_iter().map(|(row, _, name)| (row, name)).collect();
        let (delete, insert) = event_ops(&existing, &hook.events);
        for row in delete {
            sqlx::query("DELETE FROM hook_event_subscriptions WHERE id = ?")
                .bind(row)
                .execute(&mut *tx)
                .await
                .map_err(se("hook_event_subscriptions"))?;
        }
        for name in insert {
            sqlx::query(
                "INSERT INTO hook_event_subscriptions (subscriber_id, subscriber_type, name, created_at) \
                 VALUES (?, ?, ?, UTC_TIMESTAMP())",
            )
            .bind(id)
            .bind(SUBSCRIBER_HOOK)
            .bind(&name)
            .execute(&mut *tx)
            .await
            .map_err(se("hook_event_subscriptions"))?;
        }

        tx.commit().await.map_err(se("transaction"))?;
        hook.id = Some(id);
        Ok(Ok(id))
    }

    /// Deletes a hook and its config and subscriptions in one transaction.
    /// Delivery records are kept. Returns whether the hook existed.
    pub async fn delete(&self, id: u64) -> Result<bool, StorageError> {
        let mut tx = self.pool.begin().await.map_err(se("transaction"))?;
        sqlx::query("DELETE FROM hook_event_subscriptions WHERE subscriber_type = ? AND subscriber_id = ?")
            .bind(SUBSCRIBER_HOOK)
            .bind(id)
            .execute(&mut *tx)
            .await
            .map_err(se("hook_event_subscriptions"))?;
        sqlx::query("DELETE FROM hook_config_attributes WHERE hook_id = ?")
            .bind(id)
            .execute(&mut *tx)
            .await
            .map_err(se("hook_config_attributes"))?;
        let n = sqlx::query("DELETE FROM hooks WHERE id = ?")
            .bind(id)
            .execute(&mut *tx)
            .await
            .map_err(se("hooks"))?
            .rows_affected();
        tx.commit().await.map_err(se("transaction"))?;
        Ok(n > 0)
    }
}

#[allow(clippy::manual_async_fn)] // explicit `Send` future, as the trait requires
impl<C: ConfigCodec> HookStore for MysqlHookStore<C> {
    fn hooks_for_repo<'a>(&'a self, repo: RepoId) -> impl Future<Output = Result<Vec<Hook>, String>> + Send + 'a {
        async move {
            self.hooks_for_target(HookTarget { kind: TargetKind::Repository, id: repo.get() }).await.map_err(port_error)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(ty: &str) -> HookRow {
        HookRow { id: 5, name: None, active: None, target_type: ty.into(), target_id: 42 }
    }

    #[test]
    fn hook_from_rows_maps_nulls_and_skips_blank_config() {
        let h = hook_from_rows(
            row("Repository"),
            vec![("url".into(), "https://x.test".into()), ("secret".into(), "  ".into())],
            vec!["push".into(), "issues".into()],
            None,
        )
        .unwrap();
        assert_eq!(h.id, Some(5));
        assert_eq!(h.target, HookTarget { kind: TargetKind::Repository, id: 42 });
        assert_eq!(h.name, "");
        assert!(!h.active);
        assert_eq!(h.events, vec!["push", "issues"]);
        assert_eq!(h.config.len(), 1);
        assert_eq!(h.url(), Some("https://x.test"));
    }

    #[test]
    fn hook_from_rows_resolves_user_rows() {
        assert_eq!(hook_from_rows(row("User"), vec![], vec![], Some(true)).unwrap().target.kind, TargetKind::Organization);
        assert!(hook_from_rows(row("User"), vec![], vec![], None).is_err());
        assert!(hook_from_rows(row("Team"), vec![], vec![], None).is_err());
    }

    #[test]
    fn config_diff() {
        let existing = vec![
            (1, "url".to_string(), "https://a".to_string()),
            (2, "secret".to_string(), "s".to_string()),
            (3, "content_type".to_string(), "json".to_string()),
        ];
        let desired: BTreeMap<String, String> =
            [("url", "https://b"), ("secret", ""), ("content_type", "json"), ("insecure_ssl", "0")]
                .into_iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect();
        assert_eq!(
            config_ops(&existing, &desired),
            vec![
                ConfigOp::Update { id: 1, key: "url".into(), value: "https://b".into() },
                ConfigOp::Delete { id: 2 },
                ConfigOp::Insert { key: "insecure_ssl".into(), value: "0".into() },
            ]
        );
    }

    #[test]
    fn events_diff_dedupes() {
        let existing = vec![(1, "push".to_string()), (2, "issues".to_string()), (3, "push".to_string())];
        let desired = vec!["push".to_string(), "create".to_string(), "create".to_string()];
        assert_eq!(event_ops(&existing, &desired), (vec![2, 3], vec!["create".to_string()]));
    }

    #[test]
    fn config_values_are_encrypted_per_hook_and_key() {
        let c = gitvault_secrets::AeadCodec::ephemeral();
        let raw = ConfigCodec::encode(&c, 5, "secret", "s3cr3t").unwrap();
        assert!(!String::from_utf8_lossy(&raw).contains("s3cr3t"));
        assert_eq!(ConfigCodec::decode(&c, 5, "secret", &raw).unwrap(), "s3cr3t");
        assert!(ConfigCodec::decode(&c, 6, "secret", &raw).is_err());
        assert!(ConfigCodec::decode(&c, 5, "url", &raw).is_err());
        assert!(ConfigCodec::decode(&c, 5, "secret", br#"{"p":"abc","h":{"iv":"x"}}"#).is_err());
        assert!(ConfigCodec::decode(&c, 5, "url", b"https://x").is_err());
    }
}
