//! Time-based one-time passwords (RFC 6238 over HMAC-SHA1, as authenticator
//! apps implement them) and the Base32 secret encoding they use.
//!
//! Replay of a code is prevented by the caller: a verification returns the
//! time step it matched, and the store accepts each step at most once per
//! user, atomically (see `SignInStore::claim_totp_step`).

use ring::hmac;

use crate::secret::SecretToken;

/// RFC 4648 Base32 without padding, the encoding of TOTP secrets.
#[derive(Clone, Copy, Debug, Default)]
pub struct Base32;

impl Base32 {
    const ALPHABET: &'static [u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

    /// Encodes bytes.
    ///
    /// # Parameters:
    /// - `data`: the bytes.
    ///
    /// # Returns
    /// Upper-case Base32 without padding.
    pub fn encode(data: &[u8]) -> String {
        let mut out = String::with_capacity(data.len().div_ceil(5) * 8);
        let (mut buf, mut bits) = (0u32, 0u32);
        for &b in data {
            buf = (buf << 8) | u32::from(b);
            bits += 8;
            while bits >= 5 {
                bits -= 5;
                out.push(Self::ALPHABET[((buf >> bits) & 31) as usize] as char);
            }
        }
        if bits > 0 {
            out.push(Self::ALPHABET[((buf << (5 - bits)) & 31) as usize] as char);
        }
        out
    }

    /// Decodes Base32, ignoring case, spaces, dashes and padding.
    ///
    /// # Parameters:
    /// - `text`: the encoded secret.
    ///
    /// # Returns
    /// The bytes, or `None` on a character outside the alphabet.
    pub fn decode(text: &str) -> Option<Vec<u8>> {
        let mut out = Vec::new();
        let (mut buf, mut bits) = (0u32, 0u32);
        for c in text.chars().filter(|c| !matches!(c, ' ' | '-' | '=')) {
            let v = Self::ALPHABET.iter().position(|&a| a as char == c.to_ascii_uppercase())? as u32;
            buf = (buf << 5) | v;
            bits += 5;
            if bits >= 8 {
                bits -= 8;
                out.push(((buf >> bits) & 0xff) as u8);
            }
        }
        Some(out)
    }
}

/// A TOTP generator and verifier for one secret.
#[derive(Clone)]
pub struct Totp {
    secret: Vec<u8>,
}

impl std::fmt::Debug for Totp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Totp([REDACTED])")
    }
}

impl Totp {
    /// Seconds per time step.
    pub const PERIOD: u64 = 30;
    /// Digits per code.
    pub const DIGITS: usize = 6;
    /// Steps accepted on each side of the current one (clock drift).
    pub const DRIFT_STEPS: u64 = 1;
    /// Secret length in bytes (160 bits, the RFC 4226 recommendation).
    pub const SECRET_BYTES: usize = 20;

    /// A verifier over raw secret bytes.
    ///
    /// # Parameters:
    /// - `secret`: the shared secret.
    ///
    /// # Returns
    /// The verifier.
    pub fn new(secret: Vec<u8>) -> Self {
        Self { secret }
    }

    /// A verifier over a Base32 secret.
    ///
    /// # Parameters:
    /// - `secret`: the Base32 secret as stored (after the codec).
    ///
    /// # Returns
    /// The verifier, or `None` when the secret does not decode.
    pub fn from_base32(secret: &str) -> Option<Self> {
        let bytes = Base32::decode(secret)?;
        (!bytes.is_empty()).then(|| Self::new(bytes))
    }

    /// Generates a new random secret.
    ///
    /// # Returns
    /// The secret in Base32.
    pub fn generate_secret() -> String {
        Base32::encode(&SecretToken::random_bytes(Self::SECRET_BYTES))
    }

    /// The code for a time step (RFC 4226 dynamic truncation).
    ///
    /// # Parameters:
    /// - `step`: `unix_time / PERIOD`.
    ///
    /// # Returns
    /// The zero-padded code.
    pub fn code_at_step(&self, step: u64) -> String {
        let key = hmac::Key::new(hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY, &self.secret);
        let tag = hmac::sign(&key, &step.to_be_bytes());
        let d = tag.as_ref();
        let off = (d[d.len() - 1] & 0x0f) as usize;
        let bin = (u32::from(d[off] & 0x7f) << 24) | (u32::from(d[off + 1]) << 16) | (u32::from(d[off + 2]) << 8) | u32::from(d[off + 3]);
        format!("{:0width$}", bin % 10u32.pow(Self::DIGITS as u32), width = Self::DIGITS)
    }

    /// Checks a submitted code at `now`, within the drift window.
    ///
    /// # Parameters:
    /// - `code`: what the user typed; spaces are ignored.
    /// - `now`: Unix seconds.
    ///
    /// # Returns
    /// The matching time step, or `None`. Every candidate step is compared
    /// in constant time.
    pub fn verify(&self, code: &str, now: u64) -> Option<u64> {
        let code: String = code.chars().filter(|c| !c.is_whitespace()).collect();
        if code.len() != Self::DIGITS || !code.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let current = now / Self::PERIOD;
        let mut found = None;
        for step in current.saturating_sub(Self::DRIFT_STEPS)..=current + Self::DRIFT_STEPS {
            if SecretToken::ct_eq(self.code_at_step(step).as_bytes(), code.as_bytes()) && found.is_none() {
                found = Some(step);
            }
        }
        found
    }

    /// The `otpauth://` URI authenticator apps scan.
    ///
    /// # Parameters:
    /// - `issuer`: the service name shown in the app.
    /// - `account`: the user's login.
    /// - `secret`: the Base32 secret.
    ///
    /// # Returns
    /// `otpauth://totp/<issuer>:<account>?secret=...&issuer=...`.
    pub fn provisioning_uri(issuer: &str, account: &str, secret: &str) -> String {
        let enc = |s: &str| -> String {
            s.bytes()
                .map(|b| match b {
                    b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => (b as char).to_string(),
                    _ => format!("%{b:02X}"),
                })
                .collect()
        };
        format!("otpauth://totp/{}:{}?secret={secret}&issuer={}", enc(issuer), enc(account), enc(issuer))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// RFC 6238 appendix B, SHA-1 vectors (8 digits there; the last six
    /// digits are the 6-digit code).
    #[test]
    fn rfc6238_vectors() {
        let t = Totp::new(b"12345678901234567890".to_vec());
        for (time, code8) in [(59u64, "94287082"), (1_111_111_109, "07081804"), (1_234_567_890, "89005924"), (2_000_000_000, "69279037")] {
            assert_eq!(t.code_at_step(time / 30), code8[2..], "{time}");
        }
    }

    #[test]
    fn verify_accepts_one_step_of_drift_only() {
        let t = Totp::new(b"12345678901234567890".to_vec());
        let now = 1_234_567_890;
        let step = now / 30;
        assert_eq!(t.verify(&t.code_at_step(step), now), Some(step));
        assert_eq!(t.verify(&t.code_at_step(step - 1), now), Some(step - 1));
        assert_eq!(t.verify(&t.code_at_step(step + 1), now), Some(step + 1));
        assert_eq!(t.verify(&t.code_at_step(step + 2), now), None);
        assert_eq!(t.verify("12345", now), None);
        assert_eq!(t.verify("abcdef", now), None);
    }

    #[test]
    fn base32_round_trip() {
        let secret = Totp::generate_secret();
        assert_eq!(secret.len(), 32);
        let bytes = Base32::decode(&secret).unwrap();
        assert_eq!(bytes.len(), Totp::SECRET_BYTES);
        assert_eq!(Base32::encode(&bytes), secret);
        assert_eq!(Base32::encode(b"foobar"), "MZXW6YTBOI");
        assert_eq!(Base32::decode("mzxw 6ytb-oi==").unwrap(), b"foobar");
        assert!(Base32::decode("1").is_none());
    }

    #[test]
    fn provisioning_uri_escapes() {
        assert_eq!(
            Totp::provisioning_uri("Git Vault", "octo", "ABC"),
            "otpauth://totp/Git%20Vault:octo?secret=ABC&issuer=Git%20Vault"
        );
    }
}
