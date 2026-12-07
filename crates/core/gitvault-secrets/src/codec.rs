//! The port secret columns go through.

use gitvault_core::StorageError;

/// Where a secret value lives: its column and its row.
///
/// # Note
/// Both are bound to the ciphertext as additional data, so a value moved
/// to another column or row fails to decrypt. `row` is the row's stable
/// identity, such as the user id for a TOTP seed or `"<hook id>/<key>"`
/// for a hook config value; it must be known before the value is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SecretField<'a> {
    /// `table.column`, such as `two_factor_credentials.otp_secret`.
    pub column: &'a str,
    /// The row's identity within the column.
    pub row: &'a str,
}

impl<'a> SecretField<'a> {
    /// A field.
    ///
    /// # Parameters:
    /// - `column`: `table.column`.
    /// - `row`: the row's identity.
    ///
    /// # Returns
    /// The field.
    pub fn new(column: &'a str, row: &'a str) -> Self {
        Self { column, row }
    }
}

/// Encrypts and decrypts one secret column value.
pub trait SecretCodec: Send + Sync {
    /// Encodes a value for storage.
    ///
    /// # Parameters:
    /// - `field`: the column and row the value is stored in; selects the
    ///   key and is bound to the ciphertext.
    /// - `value`: the plaintext.
    ///
    /// # Returns
    /// The bytes to store (printable ASCII, so text and binary columns both
    /// hold them).
    ///
    /// # Errors
    /// When the value cannot be encoded.
    fn encode(&self, field: SecretField<'_>, value: &str) -> Result<Vec<u8>, StorageError>;

    /// Decodes a stored value.
    ///
    /// # Parameters:
    /// - `field`: the column and row the value was read from.
    /// - `raw`: the stored bytes.
    ///
    /// # Returns
    /// The plaintext.
    ///
    /// # Errors
    /// When the bytes cannot be decoded (tampered, moved, written with a key
    /// that is not in the keyring, or plaintext where plaintext is refused);
    /// callers fail closed.
    fn decode(&self, field: SecretField<'_>, raw: &[u8]) -> Result<String, StorageError>;
}

impl<T: SecretCodec + ?Sized> SecretCodec for std::sync::Arc<T> {
    fn encode(&self, field: SecretField<'_>, value: &str) -> Result<Vec<u8>, StorageError> {
        (**self).encode(field, value)
    }

    fn decode(&self, field: SecretField<'_>, raw: &[u8]) -> Result<String, StorageError> {
        (**self).decode(field, raw)
    }
}
