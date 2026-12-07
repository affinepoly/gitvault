//! Read and write whole rulesets (a `repository_rulesets` row with its
//! rules, conditions and bypass actors), for the rulesets API. The
//! `ruleset` module is the push rule engine's reader over the same rows.
//!
//! The row type is neutral ([`RulesetRow`]): the API crate's record type
//! cannot be named here (it depends on `gitvault-api`, which depends on this
//! crate), so `gitvault-app` converts.
//!
//! | Field | Storage (`schemas/rulesets/0001_baseline.sql`) |
//! |---|---|
//! | ruleset | `repository_rulesets` (`source_type`, `source_id`, `name`, `target`, `enforcement`) |
//! | `rules` | `repository_rule_configurations` (`rule_type`, JSON `parameters`), in id order |
//! | `conditions` | `repository_rule_conditions` (`target`, JSON `parameters`, `condition_type` `fnmatch` as legacy writes it, `repository_rule_condition.rb:25`), in id order |
//! | `bypass_actors` | `repository_ruleset_bypass_actors` (`type`, `actor_type`, `actor_id`, `bypass_mode`), in id order |
//!
//! MySQL's JSON type does not keep object key order, so parameters read
//! back with their keys sorted the way MySQL stores them.
//!
//! [`MysqlRulesetRows::save`] replaces the children in the same transaction
//! as the row.

use gitvault_core::StorageError;
use serde_json::Value;
use sqlx::{MySql, MySqlPool, Row, Transaction};

use crate::repos::map_error;

/// One rule: its type and its parameters.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RuleRow {
    pub rule_type: String,
    pub parameters: Option<Value>,
}

/// One condition: the legacy target number (`condition_target`) and its
/// parameters.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ConditionRow {
    pub target: u8,
    pub parameters: Value,
}

/// One bypass actor: the legacy `type` (`UserBypassActor`, ...), the
/// polymorphic actor and the legacy `bypass_mode` number.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BypassRow {
    pub kind: String,
    pub actor_type: Option<String>,
    pub actor_id: Option<u64>,
    pub bypass_mode: u8,
}

/// A ruleset with its children. `target` and `enforcement` are the legacy
/// numbers (`legacy::ruleset_target`, `legacy::ruleset_enforcement`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RulesetRow {
    /// 0 to insert.
    pub id: u64,
    pub source_type: String,
    pub source_id: u64,
    pub name: String,
    pub target: u8,
    pub enforcement: u8,
    /// Unix seconds; set by the store.
    pub created_at: i64,
    pub updated_at: i64,
    pub rules: Vec<RuleRow>,
    pub conditions: Vec<ConditionRow>,
    pub bypass_actors: Vec<BypassRow>,
}

/// The ruleset rows on the `repositories` keyspace pool.
#[derive(Clone)]
pub struct MysqlRulesetRows {
    pool: MySqlPool,
}

const EPOCH: &str = "'1970-01-01 00:00:00'";

impl MysqlRulesetRows {
    /// The store over the database holding the ruleset tables.
    ///
    /// # Parameters:
    /// - `pool`: the `repositories` keyspace.
    ///
    /// # Returns
    /// The store.
    pub fn new(pool: MySqlPool) -> Self {
        Self { pool }
    }

    /// Every ruleset of a source.
    ///
    /// # Parameters:
    /// - `source_types`: the `source_type` values that name the source:
    ///   `["Repository"]`, or for an organization `["User", "Organization"]`.
    /// - `source_id`: the repository or organization id.
    ///
    /// # Note
    /// Legacy stores an organization source as `User`, the polymorphic base
    /// class (`Organization < User`); `Organization` is accepted as well.
    ///
    /// # Returns
    /// Ok() and the rulesets with their children, in id order, on success,
    /// Err() otherwise.
    ///
    /// # Errors
    /// On a database error or a parameters column that is not JSON.
    pub async fn list(&self, source_types: &[&str], source_id: u64) -> Result<Vec<RulesetRow>, StorageError> {
        if source_types.is_empty() {
            return Ok(Vec::new());
        }
        let marks = vec!["?"; source_types.len()].join(", ");
        let sql = format!(
            "SELECT id, source_type, name, CAST(target AS UNSIGNED) AS target, CAST(enforcement AS UNSIGNED) AS enforcement, \
             TIMESTAMPDIFF(SECOND, {EPOCH}, created_at) AS c, TIMESTAMPDIFF(SECOND, {EPOCH}, updated_at) AS u \
             FROM repository_rulesets WHERE source_type IN ({marks}) AND source_id = ? ORDER BY id"
        );
        let mut q = sqlx::query(sqlx::AssertSqlSafe(sql));
        for t in source_types {
            q = q.bind(*t);
        }
        let rows = q
            .bind(source_id)
            .fetch_all(&self.pool)
            .await
            .map_err(Self::se("repository_rulesets"))?;
        let mut out = Vec::with_capacity(rows.len());
        for r in &rows {
            let decode = || -> Result<RulesetRow, sqlx::Error> {
                Ok(RulesetRow {
                    id: r.try_get("id")?,
                    source_type: r.try_get("source_type")?,
                    source_id,
                    name: r.try_get("name")?,
                    target: r.try_get::<u64, _>("target")? as u8,
                    enforcement: r.try_get::<u64, _>("enforcement")? as u8,
                    created_at: r.try_get("c")?,
                    updated_at: r.try_get("u")?,
                    ..RulesetRow::default()
                })
            };
            let mut row = decode().map_err(Self::se("repository_rulesets"))?;
            self.load_children(&mut row).await?;
            out.push(row);
        }
        Ok(out)
    }

    /// Inserts (`id` 0) or updates a ruleset and replaces its children, in
    /// one transaction.
    ///
    /// # Parameters:
    /// - `row`: the ruleset.
    ///
    /// # Returns
    /// Ok() and the stored row (id and timestamps set) on success, Err()
    /// otherwise.
    ///
    /// # Errors
    /// `Conflict` when another ruleset of the source has the name (case
    /// insensitive, as the column's collation); `Other` when updating an id
    /// that is not this source's.
    ///
    /// # Note
    /// An organization source is matched under both spellings (`User`,
    /// `Organization`); new rows use `row.source_type`, which should be
    /// `User` as legacy writes it.
    pub async fn save(&self, mut row: RulesetRow) -> Result<RulesetRow, StorageError> {
        let mut tx = self.pool.begin().await.map_err(Self::se("repository_rulesets"))?;
        let clash: Option<u64> = sqlx::query_scalar(
            "SELECT id FROM repository_rulesets WHERE source_type IN (?, ?) AND source_id = ? AND name = ? FOR UPDATE",
        )
        .bind(Self::aliases(&row.source_type)[0])
        .bind(Self::aliases(&row.source_type)[1])
        .bind(row.source_id)
        .bind(&row.name)
        .fetch_optional(&mut *tx)
        .await
        .map_err(Self::se("repository_rulesets"))?;
        if clash.is_some_and(|id| id != row.id) {
            return Err(StorageError::Conflict { table: "repository_rulesets" });
        }
        if row.id == 0 {
            let res = sqlx::query(
                "INSERT INTO repository_rulesets (name, source_id, source_type, enforcement, target, created_at, updated_at) \
                 VALUES (?, ?, ?, ?, ?, UTC_TIMESTAMP(6), UTC_TIMESTAMP(6))",
            )
            .bind(&row.name)
            .bind(row.source_id)
            .bind(&row.source_type)
            .bind(row.enforcement)
            .bind(row.target)
            .execute(&mut *tx)
            .await
            .map_err(Self::se("repository_rulesets"))?;
            row.id = res.last_insert_id();
        } else {
            let res = sqlx::query(
                "UPDATE repository_rulesets SET name = ?, enforcement = ?, target = ?, updated_at = UTC_TIMESTAMP(6) \
                 WHERE id = ? AND source_type IN (?, ?) AND source_id = ?",
            )
            .bind(&row.name)
            .bind(row.enforcement)
            .bind(row.target)
            .bind(row.id)
            .bind(Self::aliases(&row.source_type)[0])
            .bind(Self::aliases(&row.source_type)[1])
            .bind(row.source_id)
            .execute(&mut *tx)
            .await
            .map_err(Self::se("repository_rulesets"))?;
            // CLIENT_FOUND_ROWS: a matched row counts even when unchanged.
            if res.rows_affected() == 0 {
                return Err(StorageError::Other("ruleset not found".into()));
            }
        }
        Self::delete_children(&mut tx, row.id).await?;
        Self::insert_children(&mut tx, &row).await?;
        let (c, u): (i64, i64) = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT TIMESTAMPDIFF(SECOND, {EPOCH}, created_at), TIMESTAMPDIFF(SECOND, {EPOCH}, updated_at) \
             FROM repository_rulesets WHERE id = ?"
        )))
        .bind(row.id)
        .fetch_one(&mut *tx)
        .await
        .map_err(Self::se("repository_rulesets"))?;
        row.created_at = c;
        row.updated_at = u;
        tx.commit().await.map_err(Self::se("repository_rulesets"))?;
        Ok(row)
    }

    /// Deletes a ruleset and its children, in one transaction.
    ///
    /// # Parameters:
    /// - `source_type`: `Repository`, or `User` (or `Organization`) for an
    ///   organization; both organization spellings match.
    /// - `source_id`: the source's id.
    /// - `id`: the ruleset.
    ///
    /// # Returns
    /// Ok(true) when deleted, Ok(false) when the source has no such
    /// ruleset, Err() otherwise.
    ///
    /// # Errors
    /// On a database error.
    pub async fn delete(&self, source_type: &str, source_id: u64, id: u64) -> Result<bool, StorageError> {
        let mut tx = self.pool.begin().await.map_err(Self::se("repository_rulesets"))?;
        let gone = sqlx::query("DELETE FROM repository_rulesets WHERE id = ? AND source_type IN (?, ?) AND source_id = ?")
            .bind(id)
            .bind(Self::aliases(source_type)[0])
            .bind(Self::aliases(source_type)[1])
            .bind(source_id)
            .execute(&mut *tx)
            .await
            .map_err(Self::se("repository_rulesets"))?
            .rows_affected();
        if gone == 0 {
            return Ok(false);
        }
        Self::delete_children(&mut tx, id).await?;
        tx.commit().await.map_err(Self::se("repository_rulesets"))?;
        Ok(true)
    }

    // ------------------------------------------------------------ helpers

    /// The two spellings of a source type: an organization is `User` or
    /// `Organization`; any other type is itself twice.
    fn aliases(source_type: &str) -> [&str; 2] {
        match source_type {
            "User" | "Organization" => ["User", "Organization"],
            other => [other, other],
        }
    }

    fn se(table: &'static str) -> impl Fn(sqlx::Error) -> StorageError {
        move |e| map_error(&e, table)
    }

    fn json(v: Option<String>, column: &str) -> Result<Option<Value>, StorageError> {
        v.map(|s| serde_json::from_str(&s).map_err(|e| StorageError::Other(format!("{column}: {e}")))).transpose()
    }

    async fn load_children(&self, row: &mut RulesetRow) -> Result<(), StorageError> {
        let rules: Vec<(String, Option<String>)> = sqlx::query_as(
            "SELECT rule_type, CAST(parameters AS CHAR) FROM repository_rule_configurations \
             WHERE repository_ruleset_id = ? ORDER BY id",
        )
        .bind(row.id)
        .fetch_all(&self.pool)
        .await
        .map_err(Self::se("repository_rule_configurations"))?;
        for (rule_type, p) in rules {
            row.rules.push(RuleRow { rule_type, parameters: Self::json(p, "repository_rule_configurations.parameters")? });
        }
        let conditions: Vec<(u64, String)> = sqlx::query_as(
            "SELECT CAST(target AS UNSIGNED), CAST(parameters AS CHAR) FROM repository_rule_conditions \
             WHERE repository_ruleset_id = ? ORDER BY id",
        )
        .bind(row.id)
        .fetch_all(&self.pool)
        .await
        .map_err(Self::se("repository_rule_conditions"))?;
        for (target, p) in conditions {
            let parameters = Self::json(Some(p), "repository_rule_conditions.parameters")?.unwrap_or(Value::Null);
            row.conditions.push(ConditionRow { target: target as u8, parameters });
        }
        let actors: Vec<(String, Option<String>, Option<u64>, u64)> = sqlx::query_as(
            "SELECT type, actor_type, actor_id, CAST(bypass_mode AS UNSIGNED) FROM repository_ruleset_bypass_actors \
             WHERE repository_ruleset_id = ? ORDER BY id",
        )
        .bind(row.id)
        .fetch_all(&self.pool)
        .await
        .map_err(Self::se("repository_ruleset_bypass_actors"))?;
        row.bypass_actors = actors
            .into_iter()
            .map(|(kind, actor_type, actor_id, mode)| BypassRow { kind, actor_type, actor_id, bypass_mode: mode as u8 })
            .collect();
        Ok(())
    }

    async fn delete_children(tx: &mut Transaction<'_, MySql>, id: u64) -> Result<(), StorageError> {
        for (table, sql) in [
            ("repository_rule_configurations", "DELETE FROM repository_rule_configurations WHERE repository_ruleset_id = ?"),
            ("repository_rule_conditions", "DELETE FROM repository_rule_conditions WHERE repository_ruleset_id = ?"),
            ("repository_ruleset_bypass_actors", "DELETE FROM repository_ruleset_bypass_actors WHERE repository_ruleset_id = ?"),
        ] {
            sqlx::query(sql).bind(id).execute(&mut **tx).await.map_err(Self::se(table))?;
        }
        Ok(())
    }

    async fn insert_children(tx: &mut Transaction<'_, MySql>, row: &RulesetRow) -> Result<(), StorageError> {
        for rule in &row.rules {
            sqlx::query(
                "INSERT INTO repository_rule_configurations (parameters, rule_type, created_at, updated_at, repository_ruleset_id) \
                 VALUES (CAST(? AS JSON), ?, UTC_TIMESTAMP(6), UTC_TIMESTAMP(6), ?)",
            )
            .bind(rule.parameters.as_ref().map(Value::to_string))
            .bind(&rule.rule_type)
            .bind(row.id)
            .execute(&mut **tx)
            .await
            .map_err(Self::se("repository_rule_configurations"))?;
        }
        for c in &row.conditions {
            sqlx::query(
                "INSERT INTO repository_rule_conditions (parameters, target, condition_type, repository_ruleset_id, \
                 created_at, updated_at) VALUES (CAST(? AS JSON), ?, 'fnmatch', ?, UTC_TIMESTAMP(6), UTC_TIMESTAMP(6))",
            )
            .bind(c.parameters.to_string())
            .bind(c.target)
            .bind(row.id)
            .execute(&mut **tx)
            .await
            .map_err(Self::se("repository_rule_conditions"))?;
        }
        for b in &row.bypass_actors {
            sqlx::query(
                "INSERT INTO repository_ruleset_bypass_actors (repository_ruleset_id, actor_id, actor_type, bypass_mode, \
                 type, created_at, updated_at) VALUES (?, ?, ?, ?, ?, UTC_TIMESTAMP(6), UTC_TIMESTAMP(6))",
            )
            .bind(row.id)
            .bind(b.actor_id)
            .bind(&b.actor_type)
            .bind(b.bypass_mode)
            .bind(&b.kind)
            .execute(&mut **tx)
            .await
            .map_err(Self::se("repository_ruleset_bypass_actors"))?;
        }
        Ok(())
    }
}
