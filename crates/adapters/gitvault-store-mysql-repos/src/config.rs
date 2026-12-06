//! `configuration_entries` reads with the legacy cascade.
//!
//! `Configuration#async_load_entries` (packages/substrate/app/models/configuration.rb:461-477)
//! walks the entries of the target and its configuration owners from lowest
//! priority up (`PRIORITY_ORDER_CASE`, :81-90: global 0, Business 1, User 2,
//! Repository 3); a `final` entry stops higher ones from replacing it.
//! Configuration owners: a repository's is its owner
//! (packages/repositories/app/models/repository/configuration_dependency.rb:20-22);
//! an organization's is its business, else global
//! (packages/orgs/app/models/organization/configuration_dependency.rb:116-118).

use std::collections::BTreeMap;

use gitvault_core::StorageError;
use sqlx::{MySqlPool, Row};

use crate::map_error;

/// One `configuration_entries` row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfigEntry {
    pub name: String,
    pub target_type: String,
    pub value: String,
    pub is_final: bool,
}

/// Organizations are `users` rows; their entries are `User` (STI base class),
/// `Organization` is accepted too.
fn priority(target_type: &str) -> Option<u8> {
    match target_type {
        "global" => Some(0),
        "Business" => Some(1),
        "User" | "Organization" => Some(2),
        "Repository" => Some(3),
        _ => None,
    }
}

/// Resolves the effective value of every name present. Pure.
pub fn resolve(mut entries: Vec<ConfigEntry>) -> BTreeMap<String, String> {
    entries.retain(|e| priority(&e.target_type).is_some());
    entries.sort_by_key(|e| priority(&e.target_type));
    let mut current: BTreeMap<String, ConfigEntry> = BTreeMap::new();
    for e in entries {
        if current.get(&e.name).is_some_and(|c| c.is_final) {
            continue;
        }
        current.insert(e.name.clone(), e);
    }
    current.into_iter().map(|(k, v)| (k, v.value)).collect()
}

/// The targets whose entries apply.
#[derive(Clone, Copy, Debug, Default)]
pub struct Targets {
    pub business: Option<u64>,
    pub user: Option<u64>,
    pub repository: Option<u64>,
}

/// Loads and resolves `names` for the targets.
pub async fn load(pool: &MySqlPool, names: &[&str], t: Targets) -> Result<BTreeMap<String, String>, StorageError> {
    if names.is_empty() {
        return Ok(BTreeMap::new());
    }
    let placeholders = vec!["?"; names.len()].join(", ");
    let sql = format!(
        "SELECT name, target_type, value, final FROM configuration_entries WHERE name IN ({placeholders}) AND ( \
           target_type = 'global' \
           OR (target_type = 'Business' AND target_id = ?) \
           OR (target_type IN ('User', 'Organization') AND target_id = ?) \
           OR (target_type = 'Repository' AND target_id = ?))"
    );
    // Built from constants and `?` placeholders only.
    let mut q = sqlx::query(sqlx::AssertSqlSafe(sql));
    for n in names {
        q = q.bind(*n);
    }
    // 0 matches nothing: ids start at 1.
    let rows = q
        .bind(t.business.unwrap_or(0))
        .bind(t.user.unwrap_or(0))
        .bind(t.repository.unwrap_or(0))
        .fetch_all(pool)
        .await
        .map_err(|e| map_error(&e, "configuration_entries"))?;
    let entries = rows
        .iter()
        .map(|r| {
            Ok(ConfigEntry {
                name: r.try_get("name")?,
                target_type: r.try_get("target_type")?,
                value: r.try_get("value")?,
                is_final: r.try_get("final")?,
            })
        })
        .collect::<Result<Vec<_>, sqlx::Error>>()
        .map_err(|e| map_error(&e, "configuration_entries"))?;
    Ok(resolve(entries))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(name: &str, t: &str, v: &str, f: bool) -> ConfigEntry {
        ConfigEntry { name: name.into(), target_type: t.into(), value: v.into(), is_final: f }
    }

    #[test]
    fn higher_priority_wins_unless_lower_is_final() {
        let r = resolve(vec![e("a", "User", "u", false), e("a", "global", "g", false), e("b", "Repository", "r", false)]);
        assert_eq!(r["a"], "u");
        assert_eq!(r["b"], "r");
        let r = resolve(vec![e("a", "User", "u", false), e("a", "Business", "b", true)]);
        assert_eq!(r["a"], "b");
        let r = resolve(vec![e("a", "Weird", "x", false)]);
        assert!(r.is_empty());
    }
}
