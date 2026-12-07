//! `gitvault-admin secrets ...`: key generation and re-encryption of the
//! secret columns.
//!
//! ```text
//! gitvault-admin secrets keygen <dir>          add a key (the newest key encrypts new writes)
//! gitvault-admin secrets reencrypt [--dry-run] rewrite every secret value under the newest key
//! ```
//!
//! `reencrypt` reads the key ring from `GITVAULT_SECRETS_KEYRING` and the
//! database from the MySQL URL settings ([`crate::config`]). Values that are
//! still plaintext (stored before encryption was enabled) are encrypted;
//! values under an older key are re-encrypted; each row is replaced only if
//! it did not change meanwhile. Keys and values are never printed.

use std::future::Future;
use std::io::Write;
use std::path::{Path, PathBuf};

use gitvault_core::StorageError;
use gitvault_secrets::{AeadCodec, Keyring, PlaintextReads, Reencryptor, SecretRow, SecretRows};
use sqlx::{MySqlPool, Row};

/// A `secrets` subcommand.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SecretsCommand {
    /// Writes a new key into the directory.
    Keygen { dir: PathBuf },
    /// Re-encrypts every secret column under the newest key.
    Reencrypt { dry_run: bool },
}

impl SecretsCommand {
    /// Parses the arguments after `secrets`.
    ///
    /// # Parameters:
    /// - `rest`: the arguments.
    ///
    /// # Returns
    /// The command.
    ///
    /// # Errors
    /// A usage message.
    pub fn parse(rest: &[String]) -> Result<Self, String> {
        match rest {
            [cmd, dir] if cmd == "keygen" && !dir.starts_with('-') => Ok(Self::Keygen { dir: PathBuf::from(dir) }),
            [cmd] if cmd == "reencrypt" => Ok(Self::Reencrypt { dry_run: false }),
            [cmd, flag] if cmd == "reencrypt" && flag == "--dry-run" => Ok(Self::Reencrypt { dry_run: true }),
            _ => Err("secrets takes `keygen <dir>` or `reencrypt [--dry-run]`".into()),
        }
    }

    /// Writes a new key.
    ///
    /// # Parameters:
    /// - `dir`: the key directory (created owner-only when missing).
    /// - `out`: where the new key id is reported.
    ///
    /// # Errors
    /// When the directory is malformed or the key cannot be written.
    pub fn keygen(dir: &Path, out: &mut dyn Write) -> Result<(), String> {
        let id = Keyring::write_new_key(dir).map_err(|e| format!("keygen: {e}"))?;
        writeln!(out, "wrote key {id} (new writes use it once the services restart)").map_err(|e| e.to_string())
    }

    /// Re-encrypts the columns of `rows`.
    ///
    /// # Parameters:
    /// - `keyring`: the key ring (newest key encrypts).
    /// - `rows`: the secret columns.
    /// - `dry_run`: count only.
    /// - `out`: where the per-column report goes.
    ///
    /// # Errors
    /// When the store fails, or a value does not decrypt with any key.
    pub async fn reencrypt<S: SecretRows>(keyring: Keyring, rows: &S, dry_run: bool, out: &mut dyn Write) -> Result<(), String> {
        let codec = AeadCodec::new(keyring, PlaintextReads::Accept);
        let reports = Reencryptor { codec: &codec, rows, batch: 200, dry_run }
            .run()
            .await
            .map_err(|e| format!("reencrypt: {e:?}"))?;
        let mut failed = 0;
        for r in &reports {
            failed += r.failed;
            writeln!(
                out,
                "{}: scanned={} current={} {}={} plaintext={} conflicts={} failed={}",
                r.column,
                r.scanned,
                r.current,
                if dry_run { "would_rewrite" } else { "rewritten" },
                r.rewritten,
                r.plaintext,
                r.conflicts,
                r.failed
            )
            .map_err(|e| e.to_string())?;
        }
        if failed > 0 {
            return Err(format!("{failed} value(s) did not decrypt with any configured key"));
        }
        Ok(())
    }
}

/// The secret columns in MySQL.
pub struct MysqlSecretRows {
    pool: MySqlPool,
}

/// One secret column: how to scan it and write it back.
struct ColumnSql {
    column: &'static str,
    scan: &'static str,
    replace: &'static str,
}

impl MysqlSecretRows {
    const COLUMNS: &'static [ColumnSql] = &[
        ColumnSql {
            column: "hook_config_attributes.value",
            scan: "SELECT id, CONCAT(hook_id, '/', `key`) AS row_key, value AS raw FROM hook_config_attributes \
                   WHERE id > ? ORDER BY id LIMIT ?",
            replace: "UPDATE hook_config_attributes SET value = ? WHERE id = ? AND value = ?",
        },
        ColumnSql {
            column: "two_factor_credentials.otp_secret",
            scan: "SELECT user_id AS id, CAST(user_id AS CHAR) AS row_key, otp_secret AS raw FROM two_factor_credentials \
                   WHERE user_id > ? ORDER BY user_id LIMIT ?",
            replace: "UPDATE two_factor_credentials SET otp_secret = ? WHERE user_id = ? AND otp_secret = ?",
        },
    ];

    /// The columns over one pool.
    ///
    /// # Parameters:
    /// - `pool`: the database.
    ///
    /// # Returns
    /// The rows.
    pub fn new(pool: MySqlPool) -> Self {
        Self { pool }
    }

    fn sql(column: &str) -> Result<&'static ColumnSql, StorageError> {
        Self::COLUMNS.iter().find(|c| c.column == column).ok_or_else(|| StorageError::Other(format!("unknown column {column}")))
    }

    fn err(e: sqlx::Error) -> StorageError {
        StorageError::Other(format!("secret column: {}", match &e {
            sqlx::Error::Database(d) => d.code().map(|c| c.into_owned()).unwrap_or_default(),
            _ => "error".into(),
        }))
    }

    /// A missing table (its domain is not migrated) has no rows.
    fn missing_table(e: &sqlx::Error) -> bool {
        matches!(e, sqlx::Error::Database(d) if d.code().as_deref() == Some("42S02"))
    }

    async fn fetch(&self, column: &str, after: u64, limit: usize) -> Result<Vec<SecretRow>, StorageError> {
        let c = Self::sql(column)?;
        let rows = match sqlx::query(c.scan).bind(after).bind(limit as u64).fetch_all(&self.pool).await {
            Ok(r) => r,
            Err(e) if Self::missing_table(&e) => return Ok(Vec::new()),
            Err(e) => return Err(Self::err(e)),
        };
        rows.iter()
            .map(|r| {
                Ok(SecretRow {
                    id: r.try_get("id").map_err(Self::err)?,
                    row: r.try_get("row_key").map_err(Self::err)?,
                    raw: r.try_get("raw").map_err(Self::err)?,
                })
            })
            .collect()
    }

    async fn swap(&self, column: &str, id: u64, old: &[u8], new: Vec<u8>) -> Result<bool, StorageError> {
        let c = Self::sql(column)?;
        let res = sqlx::query(c.replace).bind(new).bind(id).bind(old).execute(&self.pool).await.map_err(Self::err)?;
        Ok(res.rows_affected() == 1)
    }
}

impl SecretRows for MysqlSecretRows {
    fn columns(&self) -> Vec<String> {
        Self::COLUMNS.iter().map(|c| c.column.to_string()).collect()
    }

    fn scan<'a>(&'a self, column: &'a str, after: u64, limit: usize) -> impl Future<Output = Result<Vec<SecretRow>, StorageError>> + Send + 'a {
        self.fetch(column, after, limit)
    }

    fn replace<'a>(&'a self, column: &'a str, id: u64, old: &'a [u8], new: Vec<u8>) -> impl Future<Output = Result<bool, StorageError>> + Send + 'a {
        self.swap(column, id, old, new)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gitvault_secrets::{MemSecretRows, SecretCodec, SecretField};

    #[test]
    fn parses() {
        let a = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(SecretsCommand::parse(&a(&["keygen", "/k"])), Ok(SecretsCommand::Keygen { dir: "/k".into() }));
        assert_eq!(SecretsCommand::parse(&a(&["reencrypt", "--dry-run"])), Ok(SecretsCommand::Reencrypt { dry_run: true }));
        assert!(SecretsCommand::parse(&a(&["reencrypt", "--now"])).is_err());
        assert!(SecretsCommand::parse(&a(&["keygen"])).is_err());
    }

    #[tokio::test]
    async fn keygen_then_reencrypt_moves_values_to_the_new_key() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("keys");
        let mut out = Vec::new();
        SecretsCommand::keygen(&dir, &mut out).unwrap();
        let old = AeadCodec::new(Keyring::load(&dir).unwrap(), PlaintextReads::Refuse);
        let rows = MemSecretRows::default();
        let field = SecretField::new("hook_config_attributes.value", "1/secret");
        rows.put("hook_config_attributes.value", 1, "1/secret", old.encode(field, "s3cret").unwrap());
        rows.put("hook_config_attributes.value", 2, "2/url", b"https://example.test/h".to_vec());
        SecretsCommand::keygen(&dir, &mut out).unwrap();
        let ring = Keyring::load(&dir).unwrap();
        let new = AeadCodec::new(ring.clone(), PlaintextReads::Refuse);
        assert!(new.is_stale(&rows.get("hook_config_attributes.value", 1).unwrap()));

        let mut report = Vec::new();
        SecretsCommand::reencrypt(ring.clone(), &rows, true, &mut report).await.unwrap();
        assert!(String::from_utf8_lossy(&report).contains("would_rewrite=2"));
        assert!(new.is_stale(&rows.get("hook_config_attributes.value", 1).unwrap()), "dry run writes nothing");

        let mut report = Vec::new();
        SecretsCommand::reencrypt(ring, &rows, false, &mut report).await.unwrap();
        let text = String::from_utf8_lossy(&report);
        assert!(text.contains("rewritten=2") && text.contains("plaintext=1"), "{text}");
        assert!(!text.contains("s3cret"));
        let raw = rows.get("hook_config_attributes.value", 1).unwrap();
        assert!(!new.is_stale(&raw));
        assert_eq!(new.decode(field, &raw).unwrap(), "s3cret");
    }
}
