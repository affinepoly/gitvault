//! Secrets at rest (TOTP seeds) pass through a [`SecretCodec`], one call per
//! column, so encryption with per-column keys (roadmap item 4) plugs in
//! without touching the stores.

use gitvault_core::StorageError;

/// Encrypts and decrypts one secret column value.
pub trait SecretCodec: Send + Sync {
    /// Encodes a value for storage.
    ///
    /// # Parameters:
    /// - `column`: the column the value is stored in, such as
    ///   `two_factor_credentials.otp_secret`; selects the key.
    /// - `value`: the plaintext.
    ///
    /// # Returns
    /// The bytes to store.
    ///
    /// # Errors
    /// When the value cannot be encoded (for example a missing key).
    fn encode(&self, column: &str, value: &str) -> Result<Vec<u8>, StorageError>;

    /// Decodes a stored value.
    ///
    /// # Parameters:
    /// - `column`: the column the value was read from.
    /// - `raw`: the stored bytes.
    ///
    /// # Returns
    /// The plaintext.
    ///
    /// # Errors
    /// When the bytes cannot be decoded; callers fail closed.
    fn decode(&self, column: &str, raw: &[u8]) -> Result<String, StorageError>;
}

/// Stores values as UTF-8 bytes, until the encrypting codec of roadmap
/// item 4 exists. Refuses to decode anything that looks like an Active
/// Record encryption envelope, so legacy ciphertext is an error, never a
/// secret.
#[derive(Clone, Copy, Debug, Default)]
pub struct PlaintextCodec;

impl SecretCodec for PlaintextCodec {
    fn encode(&self, _column: &str, value: &str) -> Result<Vec<u8>, StorageError> {
        Ok(value.as_bytes().to_vec())
    }

    fn decode(&self, column: &str, raw: &[u8]) -> Result<String, StorageError> {
        let s = std::str::from_utf8(raw).map_err(|_| StorageError::Other(format!("{column} is not UTF-8")))?;
        if s.starts_with("{\"p\":") {
            return Err(StorageError::Other(format!("{column} is encrypted; no decrypting codec is configured")));
        }
        Ok(s.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plaintext_round_trip_and_refuses_envelopes() {
        let c = PlaintextCodec;
        let raw = c.encode("col", "SECRET").unwrap();
        assert_eq!(c.decode("col", &raw).unwrap(), "SECRET");
        assert!(c.decode("col", br#"{"p":"x","h":{}}"#).is_err());
    }
}
