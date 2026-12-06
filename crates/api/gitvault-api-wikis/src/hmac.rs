//! `GitVault::RequestHmacValidator` (`lib/github/request_hmac_validator.rb`):
//! `"<unix seconds>.<hex HMAC-SHA256(key, seconds)>"`, accepted within ten
//! minutes either side of now, against any configured key.

use sha2::{Digest, Sha256};

use crate::RequestHmacVerifier;

/// `REQUEST_HMAC_INTERVAL`
pub const REQUEST_HMAC_INTERVAL: i64 = 10 * 60;

fn hmac_sha256(key: &[u8], msg: &[u8]) -> [u8; 32] {
    let mut k = [0u8; 64];
    if key.len() > 64 {
        k[..32].copy_from_slice(&Sha256::digest(key));
    } else {
        k[..key.len()].copy_from_slice(key);
    }
    let ipad: Vec<u8> = k.iter().map(|b| b ^ 0x36).collect();
    let opad: Vec<u8> = k.iter().map(|b| b ^ 0x5c).collect();
    let inner = Sha256::new().chain_update(&ipad).chain_update(msg).finalize();
    Sha256::new().chain_update(&opad).chain_update(inner).finalize().into()
}

/// `RequestHmacValidator.request_hmac(time, key)`.
pub fn request_hmac(time: i64, key: &str) -> String {
    let ts = time.to_string();
    format!("{ts}.{}", hex::encode(hmac_sha256(key.as_bytes(), ts.as_bytes())))
}

fn secure_compare(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// The validator over a key list (`internal_api_hmac_keys`). No keys means
/// every request fails (`:no_key`).
pub struct KeyedRequestHmac {
    pub keys: Vec<String>,
}

impl RequestHmacVerifier for KeyedRequestHmac {
    fn verify(&self, header: &str, now: i64) -> bool {
        if self.keys.is_empty() || header.trim().is_empty() {
            return false;
        }
        let Some((ts, mac)) = header.split_once('.') else { return false };
        if ts.trim().is_empty() || mac.trim().is_empty() {
            return false;
        }
        // Ruby `String#to_i`: leading digits, else 0.
        let digits: String = ts.trim_start().chars().take_while(|c| c.is_ascii_digit()).collect();
        let ts: i64 = digits.parse().unwrap_or(0);
        if !(ts > now - REQUEST_HMAC_INTERVAL && ts < now + REQUEST_HMAC_INTERVAL) {
            return false;
        }
        self.keys.iter().any(|k| secure_compare(header, &request_hmac(ts, k)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc4231_case_2() {
        assert_eq!(
            hex::encode(hmac_sha256(b"Jefe", b"what do ya want for nothing?")),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
    }

    #[test]
    fn window_and_keys() {
        let v = KeyedRequestHmac { keys: vec!["old".into(), "k".into()] };
        let now = 1_700_000_000;
        assert!(v.verify(&request_hmac(now - 30, "k"), now));
        assert!(!v.verify(&request_hmac(now - 600, "k"), now));
        assert!(!v.verify(&request_hmac(now, "other"), now));
        assert!(!v.verify("garbage", now));
        assert!(!KeyedRequestHmac { keys: vec![] }.verify(&request_hmac(now, "k"), now));
    }
}
