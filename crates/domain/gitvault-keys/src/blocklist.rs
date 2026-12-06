//! Compromised-key blocklists (`GitVault::SSH.blocklisted_key?`,
//! `lib/github/ssh.rb:13-58`).
//!
//! Legacy greps the key's SHA-256 fingerprint (no prefix) in every active
//! `config/ssh_key_blocklists/blocklist.*` file; a file can be gated behind a
//! feature flag (`FEATURE_FLAGS`). A grep failure raises, which makes the
//! request a 500: here that is [`BlocklistUnavailable`].

use std::collections::HashSet;
use std::path::Path;

/// The blocklist could not be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlocklistUnavailable;

pub trait KeyBlocklist: Send + Sync {
    /// Whether the fingerprint (base64 SHA-256, unpadded, no `SHA256:`) is
    /// listed.
    fn is_blocked(&self, fingerprint_sha256: &str) -> Result<bool, BlocklistUnavailable>;
}

/// In-memory blocklist; also the loaded form of the files.
#[derive(Clone, Debug, Default)]
pub struct MemBlocklist {
    exact: HashSet<String>,
    /// Lines longer than a fingerprint, searched by substring like `grep`.
    long: Vec<String>,
}

impl MemBlocklist {
    pub fn new<I: IntoIterator<Item = S>, S: Into<String>>(lines: I) -> Self {
        let mut b = Self::default();
        for l in lines {
            b.add(l.into());
        }
        b
    }

    pub fn add(&mut self, line: String) {
        let line = line.trim_end_matches(['\r', '\n']).to_owned();
        if line.len() > 43 {
            self.long.push(line);
        } else {
            self.exact.insert(line);
        }
    }

    /// Loads the given files (the caller selects the active ones, as
    /// `active_blocklists` does with feature flags).
    pub fn load(paths: &[&Path]) -> std::io::Result<Self> {
        let mut b = Self::default();
        for p in paths {
            for line in std::fs::read_to_string(p)?.lines() {
                b.add(line.to_owned());
            }
        }
        Ok(b)
    }
}

impl KeyBlocklist for MemBlocklist {
    fn is_blocked(&self, fp: &str) -> Result<bool, BlocklistUnavailable> {
        if fp.is_empty() {
            return Ok(false);
        }
        Ok(self.exact.contains(fp) || self.long.iter().any(|l| l.contains(fp)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lookup() {
        let b = MemBlocklist::new(["abc".to_owned(), "x".repeat(50) + "needle"]);
        assert_eq!(b.is_blocked("abc"), Ok(true));
        assert_eq!(b.is_blocked("needle"), Ok(true));
        assert_eq!(b.is_blocked("ab"), Ok(false));
    }
}
