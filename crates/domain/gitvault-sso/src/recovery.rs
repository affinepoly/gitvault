//! SSO recovery codes (legacy `external_provider_recovery_codes_methods.rb`):
//! sixteen single-use codes per provider, shown to owners once, that let an
//! owner who already has a linked identity skip single sign-on for 24
//! hours when the IdP is unavailable.
//!
//! Unlike legacy (codes derived from a stored secret, a used-bits column
//! updated without a lock), each code is random and stored only as a hash,
//! and redeeming deletes the hash atomically, so a code works once even
//! under concurrent requests. Input is normalised as legacy does
//! (lowercase letters and digits only).

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::sync::Mutex;

use gitvault_core::StorageError;
use gitvault_signin::secret::SecretToken;

use crate::ids::ProviderTarget;

/// How long a recovery session lasts (legacy `RECOVERY_SESSION_EXPIRY`).
pub const RECOVERY_SESSION_SECS: i64 = 86_400;

/// Code generation and normalisation.
pub struct RecoveryCodes;

impl RecoveryCodes {
    /// Codes per provider.
    pub const COUNT: usize = 16;

    /// Sixteen new codes, `xxxxx-xxxxx` (lowercase hex, 40 bits each).
    ///
    /// # Returns
    /// The codes to show once, and their hashes to store.
    pub fn generate() -> (Vec<String>, Vec<String>) {
        let mut shown = Vec::with_capacity(Self::COUNT);
        let mut hashes = Vec::with_capacity(Self::COUNT);
        while shown.len() < Self::COUNT {
            let hex: String = SecretToken::random_bytes(5).iter().map(|b| format!("{b:02x}")).collect();
            let code = format!("{}-{}", &hex[..5], &hex[5..]);
            let hash = Self::hash(&code);
            if hashes.contains(&hash) {
                continue;
            }
            shown.push(code);
            hashes.push(hash);
        }
        (shown, hashes)
    }

    /// The stored hash of a code as typed (normalised first).
    ///
    /// # Parameters:
    /// - `code`: the code, any case, with or without separators.
    ///
    /// # Returns
    /// The hash.
    pub fn hash(code: &str) -> String {
        let normal: String = code.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_lowercase()).collect();
        SecretToken::hash_of(&format!("sso-recovery:{normal}"))
    }
}

/// Stored recovery code hashes.
pub trait RecoveryCodeStore: Send + Sync {
    /// Replaces the provider's codes (generation and regeneration).
    ///
    /// # Parameters:
    /// - `target`: the provider.
    /// - `hashes`: the new hashes.
    ///
    /// # Errors
    /// When the store is unavailable.
    fn replace_codes(&self, target: ProviderTarget, hashes: Vec<String>) -> impl Future<Output = Result<(), StorageError>> + Send + '_;

    /// Deletes one code if it is unused, atomically: of two concurrent
    /// callers with the same code, one gets `true`.
    ///
    /// # Parameters:
    /// - `target`: the provider.
    /// - `hash`: [`RecoveryCodes::hash`] of the submitted code.
    ///
    /// # Returns
    /// Whether the code was valid and is now used.
    ///
    /// # Errors
    /// When the store is unavailable.
    fn redeem_code<'a>(&'a self, target: ProviderTarget, hash: &'a str) -> impl Future<Output = Result<bool, StorageError>> + Send + 'a;

    /// How many unused codes are left.
    ///
    /// # Parameters:
    /// - `target`: the provider.
    ///
    /// # Returns
    /// The count.
    ///
    /// # Errors
    /// When the store is unavailable.
    fn remaining_codes(&self, target: ProviderTarget) -> impl Future<Output = Result<usize, StorageError>> + Send + '_;
}

/// [`RecoveryCodeStore`] in memory.
#[derive(Default)]
pub struct MemRecoveryCodes {
    inner: Mutex<HashMap<ProviderTarget, HashSet<String>>>,
}

impl RecoveryCodeStore for MemRecoveryCodes {
    async fn replace_codes(&self, target: ProviderTarget, hashes: Vec<String>) -> Result<(), StorageError> {
        self.inner.lock().map_err(|_| StorageError::Unavailable)?.insert(target, hashes.into_iter().collect());
        Ok(())
    }

    async fn redeem_code<'a>(&'a self, target: ProviderTarget, hash: &'a str) -> Result<bool, StorageError> {
        Ok(self.inner.lock().map_err(|_| StorageError::Unavailable)?.get_mut(&target).is_some_and(|s| s.remove(hash)))
    }

    async fn remaining_codes(&self, target: ProviderTarget) -> Result<usize, StorageError> {
        Ok(self.inner.lock().map_err(|_| StorageError::Unavailable)?.get(&target).map_or(0, HashSet::len))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::OrgId;

    #[tokio::test]
    async fn codes_work_once_and_ignore_formatting() {
        let store = MemRecoveryCodes::default();
        let t = ProviderTarget::Org(OrgId(1));
        let (codes, hashes) = RecoveryCodes::generate();
        assert_eq!(codes.len(), 16);
        assert!(codes.iter().all(|c| c.len() == 11 && c.as_bytes()[5] == b'-'));
        store.replace_codes(t, hashes).await.unwrap();
        let typed = codes[3].to_uppercase().replace('-', " ");
        assert!(store.redeem_code(t, &RecoveryCodes::hash(&typed)).await.unwrap());
        assert!(!store.redeem_code(t, &RecoveryCodes::hash(&codes[3])).await.unwrap(), "single use");
        assert!(!store.redeem_code(t, &RecoveryCodes::hash("00000-00000")).await.unwrap());
        assert_eq!(store.remaining_codes(t).await.unwrap(), 15);
        // Regeneration invalidates the old codes.
        store.replace_codes(t, RecoveryCodes::generate().1).await.unwrap();
        assert!(!store.redeem_code(t, &RecoveryCodes::hash(&codes[0])).await.unwrap());
    }
}
