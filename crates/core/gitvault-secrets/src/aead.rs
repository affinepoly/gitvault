//! AES-256-GCM column encryption.
//!
//! # Stored form
//!
//! `$gv1$<key id>$<payload>`, where the payload is URL-safe Base64 (no
//! padding) of a 12-byte random nonce, the ciphertext and the 16-byte tag.
//! The form is printable ASCII, so `blob`, `varbinary` and text columns all
//! hold it.
//!
//! # Keys and additional data
//!
//! Each column gets its own key, derived from the master key with
//! HKDF-SHA256 (salt `gitvault-secrets column key v1`, info the column
//! name). The additional data binds the format version, the key id, the
//! column and the row (each length-prefixed), so a value copied to another
//! row or column, or relabelled with another key id, fails to decrypt.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use gitvault_core::StorageError;
use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM, NONCE_LEN};
use ring::hkdf::{Salt, HKDF_SHA256};
use ring::rand::{SecureRandom, SystemRandom};

use crate::codec::{SecretCodec, SecretField};
use crate::keyring::{KeyId, Keyring};

/// Whether values that are not in the encrypted form are accepted on read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PlaintextReads {
    /// Refuse them (the default): a plaintext value is an error.
    #[default]
    Refuse,
    /// Accept them as plaintext, counting each read, for the window between
    /// enabling encryption on existing data and running the re-encrypt
    /// command. Writes are always encrypted.
    Accept,
}

/// The parts of a stored value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Envelope<'a> {
    /// The key the value was written with.
    pub key_id: KeyId,
    /// Nonce, ciphertext and tag, decoded.
    payload_b64: &'a str,
}

impl<'a> Envelope<'a> {
    /// The prefix of every encrypted value.
    pub const PREFIX: &'static str = "$gv1$";
    const TAG_LEN: usize = 16;

    /// Splits a stored value into its parts.
    ///
    /// # Parameters:
    /// - `raw`: the stored bytes.
    ///
    /// # Returns
    /// The parts, or `None` when `raw` is not in the encrypted form.
    pub fn parse(raw: &'a [u8]) -> Option<Self> {
        let s = std::str::from_utf8(raw).ok()?;
        let rest = s.strip_prefix(Self::PREFIX)?;
        let (id, payload_b64) = rest.split_once('$')?;
        if id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        Some(Self { key_id: id.parse().ok()?, payload_b64 })
    }

    /// Whether `raw` looks encrypted at all (it starts with the prefix),
    /// even if malformed: such a value is never read as plaintext.
    fn claims(raw: &[u8]) -> bool {
        raw.starts_with(Self::PREFIX.as_bytes())
    }
}

/// Encrypts secret columns with AES-256-GCM under a [`Keyring`].
///
/// # Note
/// Cheap to share: clone an `Arc<AeadCodec>`. Derived column keys are
/// cached per `(key id, column)`.
pub struct AeadCodec {
    keyring: Keyring,
    plaintext: PlaintextReads,
    derived: Mutex<HashMap<(KeyId, String), Arc<LessSafeKey>>>,
    plaintext_reads: AtomicU64,
    rng: SystemRandom,
}

impl std::fmt::Debug for AeadCodec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AeadCodec").field("keyring", &self.keyring).field("plaintext", &self.plaintext).finish_non_exhaustive()
    }
}

impl AeadCodec {
    const SALT: &'static [u8] = b"gitvault-secrets column key v1";
    const AAD_LABEL: &'static [u8] = b"gitvault-secrets/v1";

    /// A codec over a keyring.
    ///
    /// # Parameters:
    /// - `keyring`: the keys; the primary encrypts.
    /// - `plaintext`: whether unencrypted values are accepted on read.
    ///
    /// # Returns
    /// The codec.
    pub fn new(keyring: Keyring, plaintext: PlaintextReads) -> Self {
        Self { keyring, plaintext, derived: Mutex::default(), plaintext_reads: AtomicU64::new(0), rng: SystemRandom::new() }
    }

    /// A codec with a fresh [`Keyring::ephemeral`] key that refuses
    /// plaintext, for in-memory deployments and tests.
    ///
    /// # Returns
    /// The codec.
    pub fn ephemeral() -> Self {
        Self::new(Keyring::ephemeral(), PlaintextReads::Refuse)
    }

    /// The keyring.
    ///
    /// # Returns
    /// The keyring.
    pub fn keyring(&self) -> &Keyring {
        &self.keyring
    }

    /// How many plaintext values were read (only with
    /// [`PlaintextReads::Accept`]).
    ///
    /// # Returns
    /// The count since start.
    pub fn plaintext_reads(&self) -> u64 {
        self.plaintext_reads.load(Ordering::Relaxed)
    }

    /// Whether a stored value should be rewritten: it is plaintext, or was
    /// written with a key other than the primary.
    ///
    /// # Parameters:
    /// - `raw`: the stored bytes.
    ///
    /// # Returns
    /// `true` when the re-encrypt command should rewrite it.
    pub fn is_stale(&self, raw: &[u8]) -> bool {
        Envelope::parse(raw).is_none_or(|e| e.key_id != self.keyring.primary())
    }

    fn column_key(&self, id: KeyId, column: &str) -> Option<Arc<LessSafeKey>> {
        let mut cache = self.derived.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(k) = cache.get(&(id, column.to_owned())) {
            return Some(k.clone());
        }
        let master = self.keyring.key(id)?;
        let info = [column.as_bytes()];
        let prk = Salt::new(HKDF_SHA256, Self::SALT).extract(&master.0);
        let okm = prk.expand(&info, &AES_256_GCM).ok()?;
        let key = Arc::new(LessSafeKey::new(UnboundKey::from(okm)));
        cache.insert((id, column.to_owned()), key.clone());
        Some(key)
    }

    fn aad(id: KeyId, field: SecretField<'_>) -> Vec<u8> {
        let mut out = Vec::with_capacity(64 + field.column.len() + field.row.len());
        for part in [Self::AAD_LABEL, &id.to_be_bytes(), field.column.as_bytes(), field.row.as_bytes()] {
            out.extend_from_slice(&(part.len() as u32).to_be_bytes());
            out.extend_from_slice(part);
        }
        out
    }

    fn fail(field: SecretField<'_>, what: &str) -> StorageError {
        StorageError::Other(format!("{}: {what}", field.column))
    }
}

impl SecretCodec for AeadCodec {
    fn encode(&self, field: SecretField<'_>, value: &str) -> Result<Vec<u8>, StorageError> {
        let id = self.keyring.primary();
        let key = self.column_key(id, field.column).ok_or_else(|| Self::fail(field, "cannot derive the column key"))?;
        let mut nonce = [0u8; NONCE_LEN];
        self.rng.fill(&mut nonce).map_err(|_| Self::fail(field, "no random source"))?;
        let mut buf = value.as_bytes().to_vec();
        key.seal_in_place_append_tag(Nonce::assume_unique_for_key(nonce), Aad::from(Self::aad(id, field)), &mut buf)
            .map_err(|_| Self::fail(field, "encryption failed"))?;
        let mut payload = Vec::with_capacity(NONCE_LEN + buf.len());
        payload.extend_from_slice(&nonce);
        payload.extend_from_slice(&buf);
        Ok(format!("{}{id}${}", Envelope::PREFIX, URL_SAFE_NO_PAD.encode(payload)).into_bytes())
    }

    fn decode(&self, field: SecretField<'_>, raw: &[u8]) -> Result<String, StorageError> {
        let Some(env) = Envelope::parse(raw) else {
            if Envelope::claims(raw) {
                return Err(Self::fail(field, "malformed encrypted value"));
            }
            if raw.starts_with(b"{\"p\":") {
                return Err(Self::fail(field, "value is in a legacy encryption format this codec does not read"));
            }
            return match self.plaintext {
                PlaintextReads::Refuse => Err(Self::fail(field, "value is not encrypted")),
                PlaintextReads::Accept => {
                    self.plaintext_reads.fetch_add(1, Ordering::Relaxed);
                    String::from_utf8(raw.to_vec()).map_err(|_| Self::fail(field, "value is not UTF-8"))
                }
            };
        };
        // Errors never say which ids the keyring holds.
        let key = self.column_key(env.key_id, field.column).ok_or_else(|| Self::fail(field, "written with a key that is not in the keyring"))?;
        let payload = URL_SAFE_NO_PAD.decode(env.payload_b64).map_err(|_| Self::fail(field, "malformed encrypted value"))?;
        if payload.len() < NONCE_LEN + Envelope::TAG_LEN {
            return Err(Self::fail(field, "malformed encrypted value"));
        }
        let (nonce, sealed) = payload.split_at(NONCE_LEN);
        let nonce = Nonce::try_assume_unique_for_key(nonce).map_err(|_| Self::fail(field, "malformed encrypted value"))?;
        let mut buf = sealed.to_vec();
        let plain = key
            .open_in_place(nonce, Aad::from(Self::aad(env.key_id, field)), &mut buf)
            .map_err(|_| Self::fail(field, "value failed authentication (tampered, or moved from another row or column)"))?;
        String::from_utf8(plain.to_vec()).map_err(|_| Self::fail(field, "value is not UTF-8"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const COL: &str = "two_factor_credentials.otp_secret";

    fn ring(ids: &[(KeyId, u8)]) -> Keyring {
        Keyring::from_keys(ids.iter().map(|(id, b)| (*id, [*b; 32]))).unwrap()
    }

    #[test]
    fn round_trip_is_not_plaintext_and_randomized() {
        let c = AeadCodec::new(ring(&[(1, 1)]), PlaintextReads::Refuse);
        let f = SecretField::new(COL, "42");
        let a = c.encode(f, "JBSWY3DPEHPK3PXP").unwrap();
        let b = c.encode(f, "JBSWY3DPEHPK3PXP").unwrap();
        assert_ne!(a, b, "fresh nonce per value");
        let s = String::from_utf8(a.clone()).unwrap();
        assert!(s.starts_with("$gv1$1$") && !s.contains("JBSWY3DP"));
        assert_eq!(c.decode(f, &a).unwrap(), "JBSWY3DPEHPK3PXP");
        assert_eq!(c.decode(f, &c.encode(f, "").unwrap()).unwrap(), "");
    }

    #[test]
    fn tampering_and_moving_are_detected() {
        let c = AeadCodec::new(ring(&[(1, 1)]), PlaintextReads::Refuse);
        let f = SecretField::new(COL, "42");
        let raw = c.encode(f, "seed").unwrap();
        // Another row, another column.
        assert!(c.decode(SecretField::new(COL, "43"), &raw).is_err());
        assert!(c.decode(SecretField::new("hook_config_attributes.value", "42"), &raw).is_err());
        // A flipped payload character.
        let mut bad = raw.clone();
        let last = bad.len() - 2;
        bad[last] = if bad[last] == b'A' { b'B' } else { b'A' };
        assert!(c.decode(f, &bad).is_err());
        // A truncated tag.
        let s = String::from_utf8(raw.clone()).unwrap();
        let (head, payload) = s.rsplit_once('$').unwrap();
        let mut bytes = URL_SAFE_NO_PAD.decode(payload).unwrap();
        bytes.truncate(bytes.len() - 4);
        let short = format!("{head}${}", URL_SAFE_NO_PAD.encode(&bytes));
        assert!(c.decode(f, short.as_bytes()).is_err());
        // Too short to hold a nonce and a tag.
        assert!(c.decode(f, b"$gv1$1$AAAA").is_err());
    }

    #[test]
    fn unknown_key_id_and_relabelled_key_id_fail() {
        let c1 = AeadCodec::new(ring(&[(1, 1)]), PlaintextReads::Refuse);
        let f = SecretField::new(COL, "42");
        let raw = c1.encode(f, "seed").unwrap();
        let c2 = AeadCodec::new(ring(&[(2, 2)]), PlaintextReads::Refuse);
        let err = c2.decode(f, &raw).unwrap_err();
        let msg = format!("{err:?}");
        assert!(msg.contains("not in the keyring") && !msg.contains("[2]"), "{msg}");
        // Same master key under another id: the id is bound, so it fails.
        let both = AeadCodec::new(ring(&[(1, 1), (5, 1)]), PlaintextReads::Refuse);
        let relabelled = String::from_utf8(raw).unwrap().replacen("$gv1$1$", "$gv1$5$", 1);
        assert!(both.decode(f, relabelled.as_bytes()).is_err());
    }

    #[test]
    fn rotation_reads_old_writes_new() {
        let old = AeadCodec::new(ring(&[(1, 1)]), PlaintextReads::Refuse);
        let f = SecretField::new(COL, "7");
        let v1 = old.encode(f, "seed").unwrap();
        let new = AeadCodec::new(ring(&[(1, 1), (2, 2)]), PlaintextReads::Refuse);
        assert_eq!(new.decode(f, &v1).unwrap(), "seed");
        assert!(new.is_stale(&v1));
        let v2 = new.encode(f, "seed").unwrap();
        assert!(v2.starts_with(b"$gv1$2$"));
        assert!(!new.is_stale(&v2));
        assert!(old.decode(f, &v2).is_err());
    }

    #[test]
    fn plaintext_policy() {
        let f = SecretField::new(COL, "7");
        let strict = AeadCodec::new(ring(&[(1, 1)]), PlaintextReads::Refuse);
        assert!(strict.decode(f, b"plain").is_err());
        assert!(strict.decode(f, br#"{"p":"x","h":{}}"#).is_err());
        let lax = AeadCodec::new(ring(&[(1, 1)]), PlaintextReads::Accept);
        assert_eq!(lax.decode(f, b"plain").unwrap(), "plain");
        assert_eq!(lax.plaintext_reads(), 1);
        assert!(lax.is_stale(b"plain"));
        // Something claiming to be encrypted is never read as plaintext.
        assert!(lax.decode(f, b"$gv1$x$abc").is_err());
        assert!(lax.decode(f, br#"{"p":"x","h":{}}"#).is_err());
    }

    #[test]
    fn debug_hides_keys() {
        let c = AeadCodec::new(ring(&[(1, 0xab)]), PlaintextReads::Refuse);
        let d = format!("{c:?}");
        assert!(!d.contains("171") && !d.contains("ab, ab"));
    }
}
