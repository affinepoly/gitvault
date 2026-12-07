//! Re-encryption after a key rotation (and of plaintext left from before
//! encryption was enabled).

use std::collections::BTreeMap;
use std::future::Future;
use std::sync::Mutex;

use gitvault_core::StorageError;

use crate::aead::AeadCodec;
use crate::codec::{SecretCodec, SecretField};

/// One stored secret value.
#[derive(Clone, PartialEq, Eq)]
pub struct SecretRow {
    /// The row's primary key, the scan cursor.
    pub id: u64,
    /// The row identity bound to the ciphertext ([`SecretField::row`]).
    pub row: String,
    /// The stored bytes.
    pub raw: Vec<u8>,
}

impl std::fmt::Debug for SecretRow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SecretRow").field("id", &self.id).field("row", &self.row).finish_non_exhaustive()
    }
}

/// Access to the stored values of secret columns, for re-encryption.
pub trait SecretRows: Send + Sync {
    /// The columns this store holds (`table.column`).
    ///
    /// # Returns
    /// The column names.
    fn columns(&self) -> Vec<String>;

    /// The next rows of a column, by ascending id.
    ///
    /// # Parameters:
    /// - `column`: one of [`SecretRows::columns`].
    /// - `after`: return rows with an id above this.
    /// - `limit`: at most this many rows.
    ///
    /// # Returns
    /// The rows.
    ///
    /// # Errors
    /// On storage failure.
    fn scan<'a>(&'a self, column: &'a str, after: u64, limit: usize) -> impl Future<Output = Result<Vec<SecretRow>, StorageError>> + Send + 'a;

    /// Replaces a value if it is still `old` (compare-and-swap, so a
    /// concurrent write wins).
    ///
    /// # Parameters:
    /// - `column`: the column.
    /// - `id`: the row's primary key.
    /// - `old`: the bytes read by [`SecretRows::scan`].
    /// - `new`: the bytes to store.
    ///
    /// # Returns
    /// `true` when the value was replaced.
    ///
    /// # Errors
    /// On storage failure.
    fn replace<'a>(&'a self, column: &'a str, id: u64, old: &'a [u8], new: Vec<u8>) -> impl Future<Output = Result<bool, StorageError>> + Send + 'a;
}

/// What re-encryption did to one column.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ColumnReport {
    /// `table.column`.
    pub column: String,
    /// Rows read.
    pub scanned: u64,
    /// Rows already under the primary key.
    pub current: u64,
    /// Rows rewritten (or, in a dry run, that would be).
    pub rewritten: u64,
    /// Of `rewritten`, rows that were plaintext.
    pub plaintext: u64,
    /// Rows that changed between the read and the write (left as they are;
    /// the concurrent write used the primary key).
    pub conflicts: u64,
    /// Rows that could not be decrypted (tampered, moved, or under a key
    /// that is not in the keyring). Left untouched.
    pub failed: u64,
}

/// Rewrites stale values under the primary key in batches. Idempotent and
/// resumable: a second run finds nothing to do.
pub struct Reencryptor<'a, S> {
    /// The codec (with [`crate::PlaintextReads::Accept`] to also convert
    /// plaintext rows).
    pub codec: &'a AeadCodec,
    /// The store.
    pub rows: &'a S,
    /// Rows per batch.
    pub batch: usize,
    /// Count without writing.
    pub dry_run: bool,
}

impl<S: SecretRows> Reencryptor<'_, S> {
    /// Runs over every column.
    ///
    /// # Returns
    /// One report per column.
    ///
    /// # Errors
    /// On storage failure; columns finished before it keep their changes.
    pub async fn run(&self) -> Result<Vec<ColumnReport>, StorageError> {
        let mut out = Vec::new();
        for column in self.rows.columns() {
            out.push(self.column(&column).await?);
        }
        Ok(out)
    }

    /// Runs over one column.
    ///
    /// # Parameters:
    /// - `column`: the column.
    ///
    /// # Returns
    /// Its report.
    ///
    /// # Errors
    /// On storage failure.
    pub async fn column(&self, column: &str) -> Result<ColumnReport, StorageError> {
        let mut report = ColumnReport { column: column.to_owned(), ..ColumnReport::default() };
        let mut after = 0;
        loop {
            let rows = self.rows.scan(column, after, self.batch.max(1)).await?;
            let Some(last) = rows.last() else { break };
            after = last.id;
            for r in &rows {
                report.scanned += 1;
                if !self.codec.is_stale(&r.raw) {
                    report.current += 1;
                    continue;
                }
                let field = SecretField::new(column, &r.row);
                let Ok(plain) = self.codec.decode(field, &r.raw) else {
                    report.failed += 1;
                    continue;
                };
                let was_plain = crate::aead::Envelope::parse(&r.raw).is_none();
                if self.dry_run {
                    report.rewritten += 1;
                    report.plaintext += u64::from(was_plain);
                    continue;
                }
                let new = self.codec.encode(field, &plain)?;
                if self.rows.replace(column, r.id, &r.raw, new).await? {
                    report.rewritten += 1;
                    report.plaintext += u64::from(was_plain);
                } else {
                    report.conflicts += 1;
                }
            }
        }
        Ok(report)
    }
}

type Columns = BTreeMap<String, BTreeMap<u64, (String, Vec<u8>)>>;

/// In-memory [`SecretRows`].
#[derive(Default)]
pub struct MemSecretRows {
    columns: Mutex<Columns>,
}

impl MemSecretRows {
    /// Stores a value.
    ///
    /// # Parameters:
    /// - `column`: the column.
    /// - `id`: the row's primary key.
    /// - `row`: the row identity.
    /// - `raw`: the stored bytes.
    pub fn put(&self, column: &str, id: u64, row: &str, raw: Vec<u8>) {
        self.columns.lock().unwrap().entry(column.to_owned()).or_default().insert(id, (row.to_owned(), raw));
    }

    /// Reads a value.
    ///
    /// # Parameters:
    /// - `column`: the column.
    /// - `id`: the row's primary key.
    ///
    /// # Returns
    /// The stored bytes.
    pub fn get(&self, column: &str, id: u64) -> Option<Vec<u8>> {
        self.columns.lock().unwrap().get(column)?.get(&id).map(|(_, raw)| raw.clone())
    }
}

impl SecretRows for MemSecretRows {
    fn columns(&self) -> Vec<String> {
        self.columns.lock().unwrap().keys().cloned().collect()
    }

    fn scan<'a>(&'a self, column: &'a str, after: u64, limit: usize) -> impl Future<Output = Result<Vec<SecretRow>, StorageError>> + Send + 'a {
        let rows = self
            .columns
            .lock()
            .unwrap()
            .get(column)
            .map(|m| {
                m.range(after + 1..).take(limit).map(|(id, (row, raw))| SecretRow { id: *id, row: row.clone(), raw: raw.clone() }).collect()
            })
            .unwrap_or_default();
        std::future::ready(Ok(rows))
    }

    fn replace<'a>(&'a self, column: &'a str, id: u64, old: &'a [u8], new: Vec<u8>) -> impl Future<Output = Result<bool, StorageError>> + Send + 'a {
        let mut cols = self.columns.lock().unwrap();
        let done = match cols.get_mut(column).and_then(|m| m.get_mut(&id)) {
            Some((_, raw)) if raw.as_slice() == old => {
                *raw = new;
                true
            }
            _ => false,
        };
        std::future::ready(Ok(done))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Keyring, PlaintextReads};

    const COL: &str = "hook_config_attributes.value";

    #[tokio::test]
    async fn rotates_plaintext_and_old_key_rows_once() {
        let old = AeadCodec::new(Keyring::from_keys([(1, [1; 32])]).unwrap(), PlaintextReads::Refuse);
        let rows = MemSecretRows::default();
        rows.put(COL, 1, "5/secret", old.encode(SecretField::new(COL, "5/secret"), "s1").unwrap());
        rows.put(COL, 2, "6/secret", b"legacy plaintext".to_vec());
        rows.put(COL, 3, "7/secret", old.encode(SecretField::new(COL, "other row"), "moved").unwrap());

        let new = AeadCodec::new(Keyring::from_keys([(1, [1; 32]), (2, [2; 32])]).unwrap(), PlaintextReads::Accept);
        let dry = Reencryptor { codec: &new, rows: &rows, batch: 2, dry_run: true }.run().await.unwrap();
        assert_eq!((dry[0].rewritten, dry[0].plaintext, dry[0].failed), (2, 1, 1));
        assert!(rows.get(COL, 2).unwrap().starts_with(b"legacy"), "dry run writes nothing");

        let r = Reencryptor { codec: &new, rows: &rows, batch: 2, dry_run: false }.run().await.unwrap();
        assert_eq!(r[0], ColumnReport { column: COL.into(), scanned: 3, current: 0, rewritten: 2, plaintext: 1, conflicts: 0, failed: 1 });
        for (id, row, want) in [(1, "5/secret", "s1"), (2, "6/secret", "legacy plaintext")] {
            let raw = rows.get(COL, id).unwrap();
            assert!(raw.starts_with(b"$gv1$2$"));
            assert_eq!(new.decode(SecretField::new(COL, row), &raw).unwrap(), want);
        }
        let again = Reencryptor { codec: &new, rows: &rows, batch: 10, dry_run: false }.run().await.unwrap();
        assert_eq!((again[0].current, again[0].rewritten, again[0].failed), (2, 0, 1));

        // Once nothing is under key 1, a keyring without it reads everything.
        let only2 = AeadCodec::new(Keyring::from_keys([(2, [2; 32])]).unwrap(), PlaintextReads::Refuse);
        assert_eq!(only2.decode(SecretField::new(COL, "5/secret"), &rows.get(COL, 1).unwrap()).unwrap(), "s1");
    }
}
