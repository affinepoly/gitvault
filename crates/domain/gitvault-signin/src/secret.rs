//! Random bearer secrets (session keys, reset tokens, pending sign-in
//! handles, CSRF tokens) and how they are stored: only a SHA-256 hash of a
//! secret is ever kept, and comparisons are constant time.

use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use base64::Engine;
use sha2::{Digest, Sha256};

/// A freshly generated bearer secret and the hash that is stored for it.
///
/// # Note
/// `Debug` redacts the plaintext. The plaintext leaves the process only in
/// a cookie or a mail; it is never logged or stored.
#[derive(Clone, PartialEq, Eq)]
pub struct SecretToken {
    /// The plaintext, URL-safe Base64 without padding.
    pub raw: String,
    /// [`SecretToken::hash_of`] the plaintext.
    pub hashed: String,
}

impl std::fmt::Debug for SecretToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SecretToken").field("raw", &"[REDACTED]").field("hashed", &self.hashed).finish()
    }
}

impl SecretToken {
    /// Number of random bytes in a generated secret (256 bits).
    pub const BYTES: usize = 32;

    /// Generates a new secret from the OS random source.
    ///
    /// # Returns
    /// The plaintext and its hash.
    pub fn generate() -> Self {
        let raw = URL_SAFE_NO_PAD.encode(Self::random_bytes(Self::BYTES));
        let hashed = Self::hash_of(&raw);
        Self { raw, hashed }
    }

    /// The stored form of a plaintext secret: Base64 SHA-256.
    ///
    /// # Parameters:
    /// - `raw`: the plaintext secret as the client sent it.
    ///
    /// # Returns
    /// The Base64 digest, the only form a store ever sees.
    pub fn hash_of(raw: &str) -> String {
        STANDARD.encode(Sha256::digest(raw.as_bytes()))
    }

    /// A SHA-256 digest of `parts`, each prefixed with its length, so no two
    /// different part lists hash alike.
    ///
    /// # Parameters:
    /// - `parts`: the values to bind together, such as a context label and a
    ///   session key.
    ///
    /// # Returns
    /// URL-safe Base64 of the digest.
    pub fn derive(parts: &[&[u8]]) -> String {
        let mut h = Sha256::new();
        for p in parts {
            h.update((p.len() as u64).to_be_bytes());
            h.update(p);
        }
        URL_SAFE_NO_PAD.encode(h.finalize())
    }

    /// `n` bytes from the OS random source.
    ///
    /// # Parameters:
    /// - `n`: how many bytes.
    ///
    /// # Returns
    /// The random bytes.
    ///
    /// # Note
    /// Panics only if the operating system has no random source, which no
    /// supported platform lacks.
    pub fn random_bytes(n: usize) -> Vec<u8> {
        let mut buf = vec![0u8; n];
        getrandom::fill(&mut buf).expect("OS random source");
        buf
    }

    /// The PKCE S256 challenge of a verifier (RFC 7636): URL-safe Base64
    /// of its SHA-256, unpadded.
    ///
    /// # Parameters:
    /// - `verifier`: the code verifier.
    ///
    /// # Returns
    /// The challenge (43 characters).
    pub fn s256(verifier: &str) -> String {
        URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
    }

    /// Constant-time equality of two byte strings.
    ///
    /// # Parameters:
    /// - `a`, `b`: the values to compare.
    ///
    /// # Returns
    /// Whether they are equal. Only the length leaks through timing.
    pub fn ct_eq(a: &[u8], b: &[u8]) -> bool {
        gitvault_auth::ct_eq(a, b)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_secrets_are_long_unique_and_hashed() {
        let a = SecretToken::generate();
        let b = SecretToken::generate();
        assert_ne!(a.raw, b.raw);
        assert_eq!(a.raw.len(), 43);
        assert_eq!(a.hashed, SecretToken::hash_of(&a.raw));
        assert!(!format!("{a:?}").contains(&a.raw));
    }

    #[test]
    fn derive_is_length_prefixed() {
        assert_ne!(SecretToken::derive(&[b"ab", b"c"]), SecretToken::derive(&[b"a", b"bc"]));
    }
}
