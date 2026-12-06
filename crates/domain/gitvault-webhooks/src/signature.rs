//! Delivery signatures.
//!
//! Legacy Ruby does not sign deliveries: Hookshot does. The header format is
//! the documented contract: `X-Hub-Signature: sha1=<hex>` and
//! `X-Hub-Signature-256: sha256=<hex>`, an HMAC of the exact request body keyed
//! by the hook's `secret` config (`app/api/description/webhooks/push.yaml`, and
//! the receivers in the vendored `advisory-db` `webhooks_controller.rb:48-58`,
//! which compute `"sha1=" + OpenSSL::HMAC.hexdigest("sha1", secret, raw_post)`).
//! Both headers are sent only when the hook has a non-empty secret.

use sha1::Sha1;
use sha2::{Digest, Sha256};

pub const SIGNATURE_SHA1_HEADER: &str = "X-Hub-Signature";
pub const SIGNATURE_SHA256_HEADER: &str = "X-Hub-Signature-256";

const BLOCK: usize = 64; // block size of both SHA-1 and SHA-256

fn hmac<D: Digest>(key: &[u8], msg: &[u8]) -> Vec<u8> {
    let mut k = [0u8; BLOCK];
    if key.len() > BLOCK {
        let h = D::digest(key);
        k[..h.len()].copy_from_slice(&h);
    } else {
        k[..key.len()].copy_from_slice(key);
    }
    let mut inner = D::new();
    inner.update(k.map(|b| b ^ 0x36));
    inner.update(msg);
    let inner = inner.finalize();
    let mut outer = D::new();
    outer.update(k.map(|b| b ^ 0x5c));
    outer.update(&inner);
    outer.finalize().to_vec()
}

/// `sha1=<hex HMAC-SHA1(secret, body)>`.
pub fn sha1_signature(secret: &[u8], body: &[u8]) -> String {
    format!("sha1={}", hex::encode(hmac::<Sha1>(secret, body)))
}

/// `sha256=<hex HMAC-SHA256(secret, body)>`.
pub fn sha256_signature(secret: &[u8], body: &[u8]) -> String {
    format!("sha256={}", hex::encode(hmac::<Sha256>(secret, body)))
}

/// Signature headers for a body, empty when there is no secret.
pub fn signature_headers(secret: Option<&str>, body: &[u8]) -> Vec<(String, String)> {
    match secret.filter(|s| !s.is_empty()) {
        None => Vec::new(),
        Some(s) => vec![
            (SIGNATURE_SHA1_HEADER.to_string(), sha1_signature(s.as_bytes(), body)),
            (SIGNATURE_SHA256_HEADER.to_string(), sha256_signature(s.as_bytes(), body)),
        ],
    }
}

/// Constant-time check of a received `sha256=` header, for receivers and tests.
pub fn verify_sha256(secret: &[u8], body: &[u8], header: &str) -> bool {
    let expected = sha256_signature(secret, body);
    expected.len() == header.len()
        && expected.bytes().zip(header.bytes()).fold(0u8, |acc, (a, b)| acc | (a ^ b)) == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    // RFC 2104 / RFC 4231 test case 2 ("Jefe").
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
    }

    #[test]
    fn no_secret_no_headers() {
        assert!(signature_headers(None, b"x").is_empty());
        assert!(signature_headers(Some(""), b"x").is_empty());
        let h = signature_headers(Some("s"), b"x");
        assert_eq!(h.len(), 2);
        assert!(verify_sha256(b"s", b"x", &h[1].1));
        assert!(!verify_sha256(b"t", b"x", &h[1].1));
    }
}
