//! Matching results across analyses.
//!
//! An alert is one (tool, rule, fingerprint). The fingerprint comes from
//! the result, in this order:
//!
//! 1. `partialFingerprints.primaryLocationLineHash`: the hash the upload
//!    tooling computes from the source line and its context, which follows
//!    the code when unrelated lines move;
//! 2. the other `partialFingerprints`, then `fingerprints`, as a digest of
//!    their sorted entries;
//! 3. otherwise the primary location (path, line and column).
//!
//! The server never reads source files to compute a fingerprint: paths in
//! SARIF are only compared as text.

use std::collections::BTreeMap;

use sha2::{Digest, Sha256};

use crate::model::ResultLocation;
use crate::sarif::SarifResult;

/// Fingerprints of results.
pub struct Fingerprint;

impl Fingerprint {
    /// The partial fingerprint key the upload tooling fills in.
    pub const PRIMARY_LOCATION_LINE_HASH: &'static str = "primaryLocationLineHash";

    /// The fingerprint of one result.
    ///
    /// # Parameters:
    /// - `result`: the SARIF result.
    /// - `location`: its normalized primary location.
    ///
    /// # Returns
    /// A string prefixed by its kind: `plh:`, `pfp:`, `fp:` or `loc:`.
    pub fn of(result: &SarifResult, location: &ResultLocation) -> String {
        if let Some(partial) = result.partial_fingerprints.as_ref().filter(|m| !m.is_empty()) {
            if let Some(hash) = partial.get(Self::PRIMARY_LOCATION_LINE_HASH).filter(|h| !h.trim().is_empty()) {
                return format!("plh:{}", hash.trim());
            }
            return format!("pfp:{}", Self::digest_map(partial));
        }
        if let Some(full) = result.fingerprints.as_ref().filter(|m| !m.is_empty()) {
            return format!("fp:{}", Self::digest_map(full));
        }
        let mut h = Sha256::new();
        h.update(location.path.as_bytes());
        h.update([0]);
        h.update(format!("{}:{}", location.start_line, location.start_column).as_bytes());
        format!("loc:{}", hex::encode(h.finalize()))
    }

    fn digest_map(map: &BTreeMap<String, String>) -> String {
        let mut h = Sha256::new();
        for (k, v) in map {
            h.update((k.len() as u64).to_be_bytes());
            h.update(k.as_bytes());
            h.update((v.len() as u64).to_be_bytes());
            h.update(v.as_bytes());
        }
        hex::encode(h.finalize())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn result(json: &str) -> SarifResult {
        serde_json::from_str(json).unwrap()
    }

    fn at(path: &str, line: u64) -> ResultLocation {
        ResultLocation { path: path.into(), start_line: line, end_line: line, start_column: 1, end_column: 5 }
    }

    #[test]
    fn primary_location_line_hash_wins_and_follows_moved_code() {
        let r = result(r#"{"ruleId":"r","message":{"text":"m"},"partialFingerprints":{"primaryLocationLineHash":"abc:1","other":"x"}}"#);
        assert_eq!(Fingerprint::of(&r, &at("a.js", 3)), "plh:abc:1");
        assert_eq!(Fingerprint::of(&r, &at("a.js", 30)), "plh:abc:1");
    }

    #[test]
    fn other_fingerprints_are_digested_in_key_order() {
        let a = result(r#"{"message":{},"partialFingerprints":{"b":"2","a":"1"}}"#);
        let b = result(r#"{"message":{},"partialFingerprints":{"a":"1","b":"2"}}"#);
        assert_eq!(Fingerprint::of(&a, &at("x", 1)), Fingerprint::of(&b, &at("y", 2)));
        assert!(Fingerprint::of(&a, &at("x", 1)).starts_with("pfp:"));
        let c = result(r#"{"message":{},"fingerprints":{"v1":"zz"}}"#);
        assert!(Fingerprint::of(&c, &at("x", 1)).starts_with("fp:"));
        // Entry boundaries matter: {"a":"bc"} is not {"ab":"c"}.
        let d = result(r#"{"message":{},"fingerprints":{"a":"bc"}}"#);
        let e = result(r#"{"message":{},"fingerprints":{"ab":"c"}}"#);
        assert_ne!(Fingerprint::of(&d, &at("x", 1)), Fingerprint::of(&e, &at("x", 1)));
    }

    #[test]
    fn without_fingerprints_the_location_decides() {
        let r = result(r#"{"message":{}}"#);
        assert_eq!(Fingerprint::of(&r, &at("a.js", 3)), Fingerprint::of(&r, &at("a.js", 3)));
        assert_ne!(Fingerprint::of(&r, &at("a.js", 3)), Fingerprint::of(&r, &at("a.js", 4)));
        assert_ne!(Fingerprint::of(&r, &at("a.js", 3)), Fingerprint::of(&r, &at("b.js", 3)));
    }
}
