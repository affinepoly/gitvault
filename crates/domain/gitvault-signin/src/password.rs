//! Password hashing: Argon2id (with an optional server-side pepper) for
//! every hash written, and verification of legacy bcrypt hashes, which are
//! replaced by an Argon2id hash on the next successful sign-in.
//!
//! Only one hash is stored per account. A weaker hash is never written next
//! to the Argon2id one.

use argon2::{Algorithm, Argon2, Params, PasswordHasher as _, PasswordVerifier as _, Version};

use crate::secret::SecretToken;

/// The result of checking a password against a stored hash.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verification {
    /// The password matches. `rehash` asks the caller to store a new hash
    /// (the stored one is bcrypt or uses older Argon2 parameters).
    Match { rehash: bool },
    /// The password does not match, or the stored hash is unreadable.
    Mismatch,
}

impl Verification {
    /// Whether the password matched.
    ///
    /// # Returns
    /// `true` for [`Verification::Match`].
    pub fn matched(self) -> bool {
        matches!(self, Verification::Match { .. })
    }
}

/// Argon2id cost settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HashCost {
    /// Memory in KiB.
    pub memory_kib: u32,
    /// Passes.
    pub iterations: u32,
    /// Lanes.
    pub parallelism: u32,
}

impl Default for HashCost {
    /// OWASP's Argon2id baseline: 19 MiB, 2 passes, 1 lane.
    fn default() -> Self {
        Self { memory_kib: 19 * 1024, iterations: 2, parallelism: 1 }
    }
}

impl HashCost {
    /// The cheapest parameters Argon2 accepts, for tests only.
    ///
    /// # Returns
    /// 8 KiB, 1 pass, 1 lane.
    pub fn insecure_for_tests() -> Self {
        Self { memory_kib: 8, iterations: 1, parallelism: 1 }
    }
}

/// Hashes and verifies passwords.
///
/// # Note
/// The pepper is a deployment secret kept outside the database: a stolen
/// table alone does not allow offline guessing. Changing the pepper makes
/// every existing Argon2id hash unverifiable, so it must be rotated with a
/// re-hash plan, not casually.
#[derive(Clone)]
pub struct PasswordHasher {
    pepper: Option<Vec<u8>>,
    cost: HashCost,
}

impl std::fmt::Debug for PasswordHasher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PasswordHasher").field("pepper", &self.pepper.as_ref().map(|_| "[REDACTED]")).field("cost", &self.cost).finish()
    }
}

impl PasswordHasher {
    /// Longest password accepted, in bytes. Longer input is refused before
    /// hashing so a request cannot buy unbounded CPU.
    pub const MAX_PASSWORD_BYTES: usize = 1024;

    /// A hasher with the given cost and optional pepper.
    ///
    /// # Parameters:
    /// - `cost`: Argon2id parameters for new hashes.
    /// - `pepper`: the server-side secret mixed into every Argon2id hash, if
    ///   configured (at most 64 bytes are used... longer values are refused
    ///   by Argon2 and make hashing fail closed).
    ///
    /// # Returns
    /// The hasher.
    pub fn new(cost: HashCost, pepper: Option<Vec<u8>>) -> Self {
        Self { pepper, cost }
    }

    fn argon(&self) -> Option<Argon2<'_>> {
        let params = Params::new(self.cost.memory_kib, self.cost.iterations, self.cost.parallelism, None).ok()?;
        match &self.pepper {
            Some(p) => Argon2::new_with_secret(p, Algorithm::Argon2id, Version::V0x13, params).ok(),
            None => Some(Argon2::new(Algorithm::Argon2id, Version::V0x13, params)),
        }
    }

    /// Hashes a new password.
    ///
    /// # Parameters:
    /// - `password`: the plaintext.
    ///
    /// # Returns
    /// The PHC string (`$argon2id$v=19$m=...`), or `None` when the password
    /// is too long or the parameters are invalid.
    pub fn hash(&self, password: &str) -> Option<String> {
        if password.len() > Self::MAX_PASSWORD_BYTES {
            return None;
        }
        let salt = SecretToken::random_bytes(16);
        let hash = self.argon()?.hash_password_with_salt(password.as_bytes(), &salt).ok()?;
        Some(hash.to_string())
    }

    /// Checks a password against a stored hash.
    ///
    /// # Parameters:
    /// - `password`: the plaintext submitted.
    /// - `stored`: the stored hash: an Argon2id PHC string, or a legacy
    ///   bcrypt hash (`$2a$`, `$2b$`, `$2y$`).
    ///
    /// # Returns
    /// [`Verification::Match`] (with whether to re-hash) or
    /// [`Verification::Mismatch`]. An unreadable hash never matches.
    pub fn verify(&self, password: &str, stored: &str) -> Verification {
        if password.len() > Self::MAX_PASSWORD_BYTES {
            return Verification::Mismatch;
        }
        if stored.starts_with("$argon2") {
            let Some(argon) = self.argon() else { return Verification::Mismatch };
            if argon.verify_password(password.as_bytes(), stored).is_err() {
                return Verification::Mismatch;
            }
            return Verification::Match { rehash: !stored.starts_with(&self.current_prefix()) };
        }
        if stored.starts_with("$2") {
            return match bcrypt::verify(password, stored) {
                Ok(true) => Verification::Match { rehash: true },
                _ => Verification::Mismatch,
            };
        }
        Verification::Mismatch
    }

    /// Spends the same work as a real verification, for accounts that do
    /// not exist or have no password, so response time does not tell them
    /// apart from a wrong password.
    ///
    /// # Parameters:
    /// - `password`: the plaintext submitted.
    pub fn verify_dummy(&self, password: &str) {
        if let Some(argon) = self.argon() {
            let mut out = [0u8; 32];
            let pw = &password.as_bytes()[..password.len().min(Self::MAX_PASSWORD_BYTES)];
            let _ = argon.hash_password_into(pw, b"gitvault-dummy-salt", &mut out);
        }
    }

    fn current_prefix(&self) -> String {
        format!("$argon2id$v=19$m={},t={},p={}$", self.cost.memory_kib, self.cost.iterations, self.cost.parallelism)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hasher() -> PasswordHasher {
        PasswordHasher::new(HashCost::insecure_for_tests(), Some(b"pepper".to_vec()))
    }

    #[test]
    fn argon2id_round_trip() {
        let h = hasher();
        let stored = h.hash("correct horse battery").unwrap();
        assert!(stored.starts_with("$argon2id$v=19$m=8,t=1,p=1$"));
        assert_eq!(h.verify("correct horse battery", &stored), Verification::Match { rehash: false });
        assert_eq!(h.verify("wrong", &stored), Verification::Mismatch);
    }

    #[test]
    fn pepper_is_required_to_verify() {
        let stored = hasher().hash("pw-123456789").unwrap();
        let other = PasswordHasher::new(HashCost::insecure_for_tests(), None);
        assert_eq!(other.verify("pw-123456789", &stored), Verification::Mismatch);
    }

    #[test]
    fn older_parameters_ask_for_a_rehash() {
        let old = PasswordHasher::new(HashCost { memory_kib: 16, iterations: 1, parallelism: 1 }, Some(b"pepper".to_vec()));
        let stored = old.hash("pw-123456789").unwrap();
        assert_eq!(hasher().verify("pw-123456789", &stored), Verification::Match { rehash: true });
    }

    #[test]
    fn legacy_bcrypt_verifies_and_asks_for_a_rehash() {
        let stored = bcrypt::hash("legacy-pass1", 4).unwrap();
        assert_eq!(hasher().verify("legacy-pass1", &stored), Verification::Match { rehash: true });
        assert_eq!(hasher().verify("legacy-pass2", &stored), Verification::Mismatch);
    }

    #[test]
    fn garbage_and_oversized_input_never_match() {
        let h = hasher();
        assert_eq!(h.verify("x", "plaintext"), Verification::Mismatch);
        assert_eq!(h.verify("x", "$argon2id$broken"), Verification::Mismatch);
        let long = "a".repeat(PasswordHasher::MAX_PASSWORD_BYTES + 1);
        assert!(h.hash(&long).is_none());
        h.verify_dummy(&long);
    }
}
