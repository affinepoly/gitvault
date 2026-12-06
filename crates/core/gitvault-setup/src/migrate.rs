//! Schema migrations (fundamental 03): every `schemas/<domain>/` directory
//! with a `schema.toml`, applied in `depends_on` order, forward only.
//!
//! Applied files are tracked per keyspace in `gitvault_schema_migrations`
//! (domain, filename, checksum). The legacy Rails `schema_migrations` table
//! (one `version` column) is left alone so a legacy database can share the
//! keyspace. An applied file whose checksum changed is an error: a bad
//! migration is fixed by a new one (fundamental 03, decision 8).

use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::path::Path;

use gitvault_core::StorageError;
use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::env::ResetAuthorization;
use crate::outcome::{Outcome, SetupError, StepReport};

/// One SQL file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Migration {
    /// The schema directory name (several directories may share a keyspace).
    pub domain: String,
    pub file: String,
    pub sql: String,
    /// Lowercase hex SHA-256 of the file bytes.
    pub checksum: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppliedMigration {
    pub domain: String,
    pub file: String,
    pub checksum: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SchemaDomain {
    pub name: String,
    pub keyspace: String,
    pub depends_on: Vec<String>,
    pub migrations: Vec<Migration>,
}

/// Persistence for migrations. One adapter may hold several keyspaces.
pub trait MigrationStore: Send + Sync {
    /// Every file recorded as applied in `keyspace`. Creates the tracking
    /// table if needed.
    fn applied<'a>(
        &'a self,
        keyspace: &'a str,
    ) -> impl Future<Output = Result<Vec<AppliedMigration>, StorageError>> + Send + 'a;

    /// Runs the file and records it.
    fn apply<'a>(
        &'a self,
        keyspace: &'a str,
        migration: &'a Migration,
    ) -> impl Future<Output = Result<(), StorageError>> + Send + 'a;

    /// Drops every table of the keyspace, the tracking table included.
    /// Only reachable through [`reset`], which needs a [`ResetAuthorization`].
    fn drop_all<'a>(&'a self, keyspace: &'a str) -> impl Future<Output = Result<(), StorageError>> + Send + 'a;
}

#[derive(Deserialize)]
struct SchemaToml {
    keyspace: String,
    #[serde(default)]
    depends_on: Vec<String>,
}

pub fn checksum(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// `NNNN_description.sql` (fundamental 03, decision 1).
fn is_migration_file(name: &str) -> bool {
    let b = name.as_bytes();
    name.ends_with(".sql") && b.len() > 9 && b[..4].iter().all(u8::is_ascii_digit) && b[4] == b'_'
}

/// Reads every `<root>/<dir>/schema.toml` and its SQL files, ordered so each
/// domain comes after its `depends_on` (ties broken by name).
pub fn load_schemas(root: &Path) -> Result<Vec<SchemaDomain>, SetupError> {
    let mut domains = BTreeMap::new();
    let entries = std::fs::read_dir(root).map_err(|e| SetupError::Schema(format!("{}: {e}", root.display())))?;
    for entry in entries {
        let dir = entry?.path();
        let toml_path = dir.join("schema.toml");
        if !toml_path.is_file() {
            continue;
        }
        let name = dir.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_owned();
        let text = std::fs::read_to_string(&toml_path)?;
        let parsed: SchemaToml =
            toml::from_str(&text).map_err(|e| SetupError::Schema(format!("{name}/schema.toml: {e}")))?;
        let mut files: Vec<String> = std::fs::read_dir(&dir)?
            .filter_map(|e| e.ok()?.file_name().into_string().ok())
            .filter(|n| n.ends_with(".sql"))
            .collect();
        files.sort();
        let mut numbers = BTreeSet::new();
        let mut migrations = Vec::new();
        for file in files {
            if !is_migration_file(&file) {
                return Err(SetupError::Schema(format!("{name}/{file}: not named NNNN_description.sql")));
            }
            if !numbers.insert(file[..4].to_owned()) {
                return Err(SetupError::Schema(format!("{name}/{file}: duplicate migration number")));
            }
            let bytes = std::fs::read(dir.join(&file))?;
            let sql = String::from_utf8(bytes.clone())
                .map_err(|_| SetupError::Schema(format!("{name}/{file}: not UTF-8")))?;
            migrations.push(Migration { domain: name.clone(), file, sql, checksum: checksum(&bytes) });
        }
        domains.insert(
            name.clone(),
            SchemaDomain { name, keyspace: parsed.keyspace, depends_on: parsed.depends_on, migrations },
        );
    }
    order(domains)
}

/// Kahn's algorithm over `depends_on`, smallest name first.
fn order(mut domains: BTreeMap<String, SchemaDomain>) -> Result<Vec<SchemaDomain>, SetupError> {
    for d in domains.values() {
        for dep in &d.depends_on {
            if !domains.contains_key(dep) {
                return Err(SetupError::Schema(format!("{}: depends_on unknown schema {dep:?}", d.name)));
            }
        }
    }
    let mut out = Vec::new();
    let mut done = BTreeSet::new();
    while !domains.is_empty() {
        let next = domains
            .values()
            .find(|d| d.depends_on.iter().all(|dep| done.contains(dep)))
            .map(|d| d.name.clone())
            .ok_or_else(|| {
                SetupError::Schema(format!("depends_on cycle among {:?}", domains.keys().collect::<Vec<_>>()))
            })?;
        done.insert(next.clone());
        out.push(domains.remove(&next).expect("present"));
    }
    Ok(out)
}

/// Applies every pending file. A second run reports every domain unchanged.
pub async fn migrate<M: MigrationStore>(store: &M, domains: &[SchemaDomain]) -> Result<Vec<StepReport>, SetupError> {
    let mut reports = Vec::new();
    for d in domains {
        let applied: BTreeMap<String, String> = store
            .applied(&d.keyspace)
            .await?
            .into_iter()
            .filter(|a| a.domain == d.name)
            .map(|a| (a.file, a.checksum))
            .collect();
        for file in applied.keys() {
            if !d.migrations.iter().any(|m| &m.file == file) {
                return Err(SetupError::Schema(format!(
                    "{}/{file} is recorded as applied but missing on disk (migrations are forward-only)",
                    d.name
                )));
            }
        }
        let mut ran = Vec::new();
        for m in &d.migrations {
            match applied.get(&m.file) {
                Some(sum) if *sum == m.checksum => {}
                Some(_) => {
                    return Err(SetupError::Schema(format!(
                        "{}/{} changed after it was applied; add a new migration instead",
                        d.name, m.file
                    )))
                }
                None => {
                    store.apply(&d.keyspace, m).await?;
                    ran.push(m.file.clone());
                }
            }
        }
        let step = format!("migrate {} ({})", d.name, d.keyspace);
        reports.push(if ran.is_empty() {
            StepReport::new(step, Outcome::Unchanged, format!("{} applied", d.migrations.len()))
        } else {
            StepReport::new(step, Outcome::Created, format!("applied {}", ran.join(", ")))
        });
    }
    Ok(reports)
}

/// Drops every keyspace the domains use, dependents first.
pub async fn reset<M: MigrationStore>(
    store: &M,
    domains: &[SchemaDomain],
    _auth: &ResetAuthorization,
) -> Result<Vec<StepReport>, SetupError> {
    let mut seen = BTreeSet::new();
    let mut reports = Vec::new();
    for d in domains.iter().rev() {
        if seen.insert(d.keyspace.clone()) {
            store.drop_all(&d.keyspace).await?;
            reports.push(StepReport::new(format!("reset {}", d.keyspace), Outcome::Updated, "dropped all tables"));
        }
    }
    Ok(reports)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(dir: &Path, rel: &str, body: &str) {
        let p = dir.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, body).unwrap();
    }

    #[test]
    fn orders_by_depends_on_and_rejects_bad_input() {
        let t = tempfile::tempdir().unwrap();
        write(t.path(), "b/schema.toml", "keyspace = \"k\"\n");
        write(t.path(), "b/0001_x.sql", "CREATE TABLE b (id int);");
        write(t.path(), "a/schema.toml", "keyspace = \"k\"\ndepends_on = [\"b\"]\n");
        write(t.path(), "a/0001_x.sql", "CREATE TABLE a (id int);");
        write(t.path(), "notes/readme.txt", "ignored");
        let d = load_schemas(t.path()).unwrap();
        assert_eq!(d.iter().map(|d| d.name.as_str()).collect::<Vec<_>>(), ["b", "a"]);

        write(t.path(), "b/schema.toml", "keyspace = \"k\"\ndepends_on = [\"a\"]\n");
        assert!(matches!(load_schemas(t.path()), Err(SetupError::Schema(m)) if m.contains("cycle")));
        write(t.path(), "b/schema.toml", "keyspace = \"k\"\ndepends_on = [\"zz\"]\n");
        assert!(matches!(load_schemas(t.path()), Err(SetupError::Schema(m)) if m.contains("unknown")));
        write(t.path(), "b/schema.toml", "keyspace = \"k\"\n");
        write(t.path(), "b/bad.sql", "");
        assert!(matches!(load_schemas(t.path()), Err(SetupError::Schema(m)) if m.contains("NNNN")));
    }

    #[test]
    fn repository_schemas_load() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../schemas");
        let d = load_schemas(&root).unwrap();
        let pos = |n: &str| d.iter().position(|x| x.name == n).unwrap();
        assert!(pos("repositories") < pos("rulesets"));
        assert!(d.iter().all(|x| !x.migrations.is_empty()));
    }
}
