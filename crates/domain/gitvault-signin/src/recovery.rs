//! Two-factor recovery codes: generated once and shown once, stored only as
//! one hash per code, each usable once (the store consumes a code with a
//! conditional update that must affect exactly one row).

use crate::secret::SecretToken;

/// A freshly generated set of recovery codes.
///
/// # Note
/// `Debug` redacts the plaintexts; they are returned to the user once and
/// never logged, stored or put in an audit event.
#[derive(Clone, PartialEq, Eq)]
pub struct RecoveryCodes {
    /// The plaintexts, `xxxxx-xxxxx` in lower-case hex.
    pub codes: Vec<String>,
    /// [`RecoveryCodes::hash_of`] each code, in the same order.
    pub hashes: Vec<String>,
}

impl std::fmt::Debug for RecoveryCodes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RecoveryCodes").field("count", &self.codes.len()).finish()
    }
}

impl RecoveryCodes {
    /// Codes per set.
    pub const COUNT: usize = 16;

    /// Generates a new set.
    ///
    /// # Returns
    /// [`RecoveryCodes::COUNT`] distinct codes and their hashes.
    pub fn generate() -> Self {
        let mut codes: Vec<String> = Vec::with_capacity(Self::COUNT);
        while codes.len() < Self::COUNT {
            let hex: String = SecretToken::random_bytes(5).iter().map(|b| format!("{b:02x}")).collect();
            let code = format!("{}-{}", &hex[..5], &hex[5..]);
            if !codes.contains(&code) {
                codes.push(code);
            }
        }
        let hashes = codes.iter().map(|c| Self::hash_of(c)).collect();
        Self { codes, hashes }
    }

    /// The stored form of a code as the user typed it: whitespace removed,
    /// lower-cased, a dash between the halves, then hashed.
    ///
    /// # Parameters:
    /// - `code`: the submitted code, with or without the dash.
    ///
    /// # Returns
    /// The hash a store compares.
    pub fn hash_of(code: &str) -> String {
        let clean: String = code.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_ascii_lowercase();
        let normal = if clean.len() == 10 { format!("{}-{}", &clean[..5], &clean[5..]) } else { clean };
        SecretToken::hash_of(&format!("recovery:{normal}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_distinct_hex_pairs() {
        let set = RecoveryCodes::generate();
        assert_eq!(set.codes.len(), RecoveryCodes::COUNT);
        for c in &set.codes {
            assert_eq!(c.len(), 11);
            assert_eq!(&c[5..6], "-");
        }
        assert!(!format!("{set:?}").contains(&set.codes[0]));
    }

    #[test]
    fn hash_ignores_case_spaces_and_dash() {
        let set = RecoveryCodes::generate();
        let c = set.codes[3].clone();
        assert_eq!(RecoveryCodes::hash_of(&c.to_uppercase().replace('-', " ")), set.hashes[3]);
        assert_ne!(RecoveryCodes::hash_of("00000-00000"), set.hashes[3]);
    }
}
