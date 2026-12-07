//! Delivery signatures.
//!
//! Legacy Ruby does not sign deliveries: Hookshot does. The header format is
//! the documented contract: `X-Hub-Signature: sha1=<hex>` and
//! `X-Hub-Signature-256: sha256=<hex>`, an HMAC of the exact request body keyed
//! by the hook's `secret` config (`app/api/description/webhooks/push.yaml`, and
//! the receivers in the vendored `advisory-db` `webhooks_controller.rb:48-58`,
//! which compute `"sha1=" + OpenSSL::HMAC.hexdigest("sha1", secret, raw_post)`).
//! Both headers are sent only when the hook has a non-empty secret.
//!
//! The HMACs come from `ring` (no hand-rolled construction), and
//! verification compares in constant time.

use ring::hmac;

pub const SIGNATURE_SHA1_HEADER: &str = "X-Hub-Signature";
pub const SIGNATURE_SHA256_HEADER: &str = "X-Hub-Signature-256";

/// HMAC signatures of request bodies.
pub struct Signer;

impl Signer {
    /// `sha1=<hex HMAC-SHA1(secret, body)>`.
    ///
    /// # Parameters:
    /// - `secret`: the hook secret.
    /// - `body`: the exact request body.
    ///
    /// # Returns
    /// The header value.
    pub fn sha1(secret: &[u8], body: &[u8]) -> String {
        let key = hmac::Key::new(hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY, secret);
        format!("sha1={}", hex::encode(hmac::sign(&key, body)))
    }

    /// `sha256=<hex HMAC-SHA256(secret, body)>`.
    ///
    /// # Parameters:
    /// - `secret`: the hook secret.
    /// - `body`: the exact request body.
    ///
    /// # Returns
    /// The header value.
    pub fn sha256(secret: &[u8], body: &[u8]) -> String {
        let key = hmac::Key::new(hmac::HMAC_SHA256, secret);
        format!("sha256={}", hex::encode(hmac::sign(&key, body)))
    }

    /// Signature headers for a body, empty when there is no secret.
    ///
    /// # Parameters:
    /// - `secret`: the hook secret, if any.
    /// - `body`: the exact request body.
    ///
    /// # Returns
    /// `X-Hub-Signature` and `X-Hub-Signature-256`, or nothing.
    pub fn headers(secret: Option<&str>, body: &[u8]) -> Vec<(String, String)> {
        match secret.filter(|s| !s.is_empty()) {
            None => Vec::new(),
            Some(s) => vec![
                (SIGNATURE_SHA1_HEADER.to_string(), Self::sha1(s.as_bytes(), body)),
                (SIGNATURE_SHA256_HEADER.to_string(), Self::sha256(s.as_bytes(), body)),
            ],
        }
    }

    /// Checks a received `X-Hub-Signature-256` value the way a receiver
    /// does: recompute the HMAC and compare in constant time.
    ///
    /// # Parameters:
    /// - `secret`: the shared secret.
    /// - `body`: the exact body received.
    /// - `header`: the header value (`sha256=<hex>`).
    ///
    /// # Returns
    /// Whether the signature is valid.
    pub fn verify_sha256(secret: &[u8], body: &[u8], header: &str) -> bool {
        let Some(tag) = header.strip_prefix("sha256=").and_then(|h| hex::decode(h).ok()) else { return false };
        hmac::verify(&hmac::Key::new(hmac::HMAC_SHA256, secret), body, &tag).is_ok()
    }
}

/// [`Signer::sha1`].
pub fn sha1_signature(secret: &[u8], body: &[u8]) -> String {
    Signer::sha1(secret, body)
}

/// [`Signer::sha256`].
pub fn sha256_signature(secret: &[u8], body: &[u8]) -> String {
    Signer::sha256(secret, body)
}

/// [`Signer::headers`].
pub fn signature_headers(secret: Option<&str>, body: &[u8]) -> Vec<(String, String)> {
    Signer::headers(secret, body)
}

/// [`Signer::verify_sha256`].
pub fn verify_sha256(secret: &[u8], body: &[u8], header: &str) -> bool {
    Signer::verify_sha256(secret, body, header)
}

#[cfg(test)]
mod tests {
    use super::*;

    // RFC 2202 / RFC 4231 test case 2 ("Jefe").
    #[test]
    fn rfc_vectors() {
        let body = b"what do ya want for nothing?";
        assert_eq!(sha1_signature(b"Jefe", body), "sha1=effcdf6ae5eb2fa2d27416d5f184df9c259a7c79");
        assert_eq!(
            sha256_signature(b"Jefe", body),
            "sha256=5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
    }

    // The example from the public webhook docs.
    #[test]
    fn docs_vector() {
        assert_eq!(
            sha256_signature(b"It's a Secret to Everybody", b"Hello, World!"),
            "sha256=757107ea0eb2509fc211221cce984b8a37570b6d7586c22c46f4379c8b043e17"
        );
    }

    #[test]
    fn long_keys_are_hashed() {
        // RFC 4231 test case 6: 131-byte key.
        let key = [0xaau8; 131];
        assert_eq!(
            sha256_signature(&key, b"Test Using Larger Than Block-Size Key - Hash Key First"),
            "sha256=60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54"
        );
        // RFC 2202 test case 6: 80-byte key.
        assert_eq!(
            sha1_signature(&[0xaa; 80], b"Test Using Larger Than Block-Size Key - Hash Key First"),
            "sha1=aa4ae5e15272d00e95705637ce8a3b55ed402112"
        );
    }

    #[test]
    fn no_secret_no_headers() {
        assert!(signature_headers(None, b"x").is_empty());
        assert!(signature_headers(Some(""), b"x").is_empty());
        let h = signature_headers(Some("s"), b"x");
        assert_eq!(h.len(), 2);
        assert!(verify_sha256(b"s", b"x", &h[1].1));
        assert!(!verify_sha256(b"t", b"x", &h[1].1));
        assert!(!verify_sha256(b"s", b"x", "sha256=zz"));
        assert!(!verify_sha256(b"s", b"x", &h[0].1));
    }
}
