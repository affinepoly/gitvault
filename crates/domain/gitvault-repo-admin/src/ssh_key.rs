//! OpenSSH public keys: the normalisation `PublicKey` applies before
//! validation and the parts of the `ssh_data` gem it relies on.
//!
//! Legacy: `packages/authentication/app/models/public_key/shared_validations.rb`
//! (normalisation, fingerprint, bit length) and `ssh_data-2.0.0`
//! (`SSHData.key_parts`, `PublicKey.parse_openssh`, `Encoding.decode_public_key`,
//! `PublicKey::Base#fingerprint`).

use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD};
use base64::Engine;
use sha2::{Digest, Sha256};

pub const ALGO_RSA: &str = "ssh-rsa";
pub const ALGO_DSA: &str = "ssh-dss";
pub const ALGO_ECDSA256: &str = "ecdsa-sha2-nistp256";
pub const ALGO_ECDSA384: &str = "ecdsa-sha2-nistp384";
pub const ALGO_ECDSA521: &str = "ecdsa-sha2-nistp521";
pub const ALGO_ED25519: &str = "ssh-ed25519";
pub const ALGO_SKED25519: &str = "sk-ssh-ed25519@openssh.com";
pub const ALGO_SKECDSA256: &str = "sk-ecdsa-sha2-nistp256@openssh.com";

/// `PublicKey.allowed_algos` (shared_validations.rb:238-250), in order.
pub fn allowed_algos(fips_mode: bool) -> Vec<&'static str> {
    let mut v = vec![ALGO_RSA, ALGO_ECDSA256, ALGO_ECDSA384, ALGO_ECDSA521];
    if !fips_mode {
        v.push(ALGO_ED25519);
    }
    v.push(ALGO_SKECDSA256);
    if !fips_mode {
        v.push(ALGO_SKED25519);
    }
    v
}

/// Ruby `String#strip`: leading and trailing whitespace and NUL.
fn ruby_strip(s: &str) -> &str {
    s.trim_matches(|c: char| c.is_ascii_whitespace() || c == '\0' || c == '\x0b')
}

/// Ruby `split(" ")`: runs of ASCII whitespace, leading ones ignored.
fn awk_split(s: &str) -> Vec<&str> {
    s.split(|c: char| c.is_ascii_whitespace() || c == '\x0b').filter(|p| !p.is_empty()).collect()
}

/// `strip_whitespace` (shared_validations.rb:218): strip, then drop CR/LF.
pub fn strip_whitespace(key: &str) -> String {
    ruby_strip(key).replace(['\r', '\n'], "")
}

/// `strip_prefix` (:228): a leading `SSH:` or `SSHKey:`.
pub fn strip_prefix(key: &str) -> String {
    key.strip_prefix("SSHKey:").or_else(|| key.strip_prefix("SSH:")).unwrap_or(key).to_owned()
}

/// `strip_comments` (:223): the first two words.
pub fn strip_comments(key: &str) -> String {
    awk_split(key).into_iter().take(2).collect::<Vec<_>>().join(" ")
}

/// The `before_validation` chain (public_key.rb:112): whitespace, title from
/// the comment when blank (`set_title`, shared_validations.rb:65), prefix,
/// comments. Returns the stored key and title.
pub fn normalize(key: Option<&str>, title: Option<&str>) -> (String, Option<String>) {
    let k = strip_whitespace(key.unwrap_or(""));
    let mut title = title.map(str::to_owned);
    if title.as_deref().is_none_or(|t| ruby_strip(t).is_empty()) {
        if let Some(comment) = awk_split(&k).get(2) {
            title = Some((*comment).to_owned());
        }
    }
    let k = strip_comments(&strip_prefix(&k));
    (k, title)
}

/// `SSHData::Error`: any parse failure.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecodeError(pub &'static str);

/// A parsed key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedKey {
    pub algo: &'static str,
    /// RFC 4253 encoding (the base64-decoded blob).
    pub blob: Vec<u8>,
    /// RSA modulus or DSA `p`, big-endian magnitude without leading zeros.
    pub modulus: Option<Vec<u8>>,
}

impl ParsedKey {
    /// `PublicKey::Base#fingerprint`: base64 SHA-256, padding stripped.
    pub fn fingerprint(&self) -> String {
        STANDARD_NO_PAD.encode(Sha256::digest(&self.blob))
    }

    /// `key_bit_length` (shared_validations.rb:99-117).
    pub fn bit_length(&self) -> u32 {
        match self.algo {
            ALGO_RSA | ALGO_DSA => self.modulus.as_deref().map_or(0, num_bits),
            ALGO_ECDSA256 | ALGO_SKECDSA256 => 256,
            ALGO_ECDSA384 => 384,
            ALGO_ECDSA521 => 521,
            ALGO_ED25519 | ALGO_SKED25519 => 256,
            _ => 0,
        }
    }
}

fn num_bits(mag: &[u8]) -> u32 {
    match mag.first() {
        None => 0,
        Some(b) => (mag.len() as u32 - 1) * 8 + (8 - b.leading_zeros()),
    }
}

/// OpenSSH's `SSHBUF_MAX_BIGNUM` (`sshbuf.h`): 16384 bits.
const MAX_MPINT_BYTES: usize = 16384 / 8;

struct Reader<'a> {
    raw: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    /// `Encoding.decode_string`.
    fn string(&mut self) -> Result<&'a [u8], DecodeError> {
        let rest = &self.raw[self.pos..];
        if rest.len() < 4 {
            return Err(DecodeError("data too short"));
        }
        let n = u32::from_be_bytes([rest[0], rest[1], rest[2], rest[3]]) as usize;
        if rest.len() < 4 + n {
            return Err(DecodeError("data too short"));
        }
        self.pos += 4 + n;
        Ok(&rest[4..4 + n])
    }

    /// `Encoding.decode_mpint` (OpenSSL `BN_mpi2bn`): the magnitude.
    /// Values over 16384 bits are refused, as OpenSSH's
    /// `sshbuf_get_bignum2` refuses them (`SSHBUF_MAX_BIGNUM`): the weak-key
    /// check divides the modulus 10,000 times, so an unbounded one makes
    /// validation take seconds.
    fn mpint(&mut self) -> Result<Vec<u8>, DecodeError> {
        let s = self.string()?;
        if s.len() > MAX_MPINT_BYTES + 1 || (s.len() == MAX_MPINT_BYTES + 1 && s[0] != 0) {
            return Err(DecodeError("bignum too large"));
        }
        let mut mag: Vec<u8> = s.to_vec();
        if let Some(first) = mag.first_mut() {
            // The sign bit is not part of the magnitude.
            *first &= 0x7f;
        }
        let start = mag.iter().position(|b| *b != 0).unwrap_or(mag.len());
        Ok(mag.split_off(start))
    }
}

fn known_algo(s: &[u8]) -> Option<&'static str> {
    [ALGO_RSA, ALGO_DSA, ALGO_ECDSA256, ALGO_ECDSA384, ALGO_ECDSA521, ALGO_ED25519, ALGO_SKED25519, ALGO_SKECDSA256]
        .into_iter()
        .find(|a| a.as_bytes() == s)
}

/// EC point checks standing in for `OpenSSL::PKey::EC.new` (ecdsa.rb:85):
/// an uncompressed (`04`) or compressed (`02`/`03`) point of the curve's size.
fn ec_point_ok(curve: &str, point: &[u8]) -> bool {
    let n = match curve {
        "nistp256" => 32,
        "nistp384" => 48,
        "nistp521" => 66,
        _ => return false,
    };
    match point.first() {
        Some(4) => point.len() == 1 + 2 * n,
        Some(2 | 3) => point.len() == 1 + n,
        _ => false,
    }
}

/// `SSHData::PublicKey.parse_openssh` on a normalised key.
pub fn parse_openssh(key: &str) -> Result<ParsedKey, DecodeError> {
    // `SSHData.key_parts`: `key.strip.split(" ", 3)`.
    let parts = awk_split(ruby_strip(key));
    let (Some(prefix), Some(b64)) = (parts.first(), parts.get(1)) else {
        return Err(DecodeError("bad data format"));
    };
    let raw = STANDARD.decode(b64).map_err(|_| DecodeError("bad data format"))?;
    let mut r = Reader { raw: &raw, pos: 0 };
    let algo = known_algo(r.string()?).ok_or(DecodeError("unknown algorithm"))?;
    let mut modulus = None;
    match algo {
        ALGO_RSA => {
            let _e = r.mpint()?;
            modulus = Some(r.mpint()?);
        }
        ALGO_DSA => {
            modulus = Some(r.mpint()?);
            for _ in 0..3 {
                r.mpint()?;
            }
        }
        ALGO_ECDSA256 | ALGO_ECDSA384 | ALGO_ECDSA521 | ALGO_SKECDSA256 => {
            let curve = r.string()?;
            let point = r.string()?;
            if algo == ALGO_SKECDSA256 {
                r.string()?;
            }
            let curve = std::str::from_utf8(curve).map_err(|_| DecodeError("bad curve"))?;
            let expected = if algo == ALGO_SKECDSA256 { "ecdsa-sha2-nistp256" } else { algo };
            if format!("ecdsa-sha2-{curve}") != expected {
                return Err(DecodeError("bad curve"));
            }
            if !ec_point_ok(curve, point) {
                return Err(DecodeError("bad key data"));
            }
        }
        _ => {
            // ED25519 / SK-ED25519: `pk` (and `application`).
            let pk = r.string()?;
            if algo == ALGO_SKED25519 {
                r.string()?;
            }
            if pk.len() != 32 {
                return Err(DecodeError("bad key data"));
            }
        }
    }
    if r.pos != raw.len() {
        return Err(DecodeError("unexpected trailing data"));
    }
    if *prefix != algo {
        return Err(DecodeError("algo mismatch"));
    }
    Ok(ParsedKey { algo, blob: raw, modulus })
}

/// The first 10000 primes (`GitVault::SSH.small_primes`, lib/github/ssh.rb:72).
fn small_primes() -> Vec<u32> {
    let limit = 104_730usize; // the 10000th prime is 104729
    let mut sieve = vec![true; limit + 1];
    sieve[0] = false;
    sieve[1] = false;
    let mut i = 2;
    while i * i <= limit {
        if sieve[i] {
            let mut j = i * i;
            while j <= limit {
                sieve[j] = false;
                j += i;
            }
        }
        i += 1;
    }
    sieve.iter().enumerate().filter(|(_, p)| **p).map(|(n, _)| n as u32).take(10_000).collect()
}

/// `GitVault::SSH.small_prime_factor?` (lib/github/ssh.rb:76): the modulus is
/// divisible by one of the first 10000 primes.
pub fn small_prime_factor(modulus: &[u8]) -> bool {
    if modulus.is_empty() {
        return false;
    }
    small_primes().into_iter().any(|p| {
        let p = u64::from(p);
        modulus.iter().fold(0u64, |acc, b| (acc * 256 + u64::from(*b)) % p) == 0
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const ED: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl";

    #[test]
    fn normalizes_like_legacy() {
        let (k, t) = normalize(Some(&format!("  SSH:{ED} me@host extra\r\n")), None);
        assert_eq!(k, ED);
        assert_eq!(t.as_deref(), Some("me@host"));
        let (_, t) = normalize(Some(ED), Some("given"));
        assert_eq!(t.as_deref(), Some("given"));
    }

    #[test]
    fn parses_ed25519_and_fingerprints() {
        let p = parse_openssh(ED).unwrap();
        assert_eq!(p.algo, ALGO_ED25519);
        assert_eq!(p.bit_length(), 256);
        assert_eq!(p.fingerprint().len(), 43);
        assert!(!p.fingerprint().ends_with('='));
    }

    #[test]
    fn rejects_bad_input() {
        assert!(parse_openssh("").is_err());
        assert!(parse_openssh("ssh-ed25519").is_err());
        assert!(parse_openssh("ssh-ed25519 !!!").is_err());
        assert!(parse_openssh(&ED.replace("ssh-ed25519 ", "ssh-rsa ")).is_err());
    }

    #[test]
    fn small_primes_and_bits() {
        assert!(small_prime_factor(&[0x0f])); // 15
        // 1000000007 * 998244353: both factors are beyond the table.
        assert!(!small_prime_factor(&(1_000_000_007u64 * 998_244_353).to_be_bytes()));
        assert_eq!(num_bits(&[0x01, 0x00]), 9);
        assert_eq!(small_primes().last(), Some(&104_729));
    }

    fn rsa(n: &[u8]) -> String {
        let mut blob = Vec::new();
        for s in [ALGO_RSA.as_bytes(), &[1, 0, 1], n] {
            blob.extend_from_slice(&(s.len() as u32).to_be_bytes());
            blob.extend_from_slice(s);
        }
        format!("{ALGO_RSA} {}", STANDARD.encode(blob))
    }

    /// Found by the gitvault-fuzz `ssh_key` target: a deploy key with a
    /// megabyte modulus parsed, and `small_prime_factor` on it ran for
    /// many seconds. mpints are capped at OpenSSH's 16384 bits.
    #[test]
    fn moduli_over_16384_bits_are_refused() {
        let max = [[0u8].as_slice(), &[0xc5; MAX_MPINT_BYTES]].concat();
        assert_eq!(parse_openssh(&rsa(&max)).unwrap().bit_length(), 16384);
        assert!(parse_openssh(&rsa(&[0x45; MAX_MPINT_BYTES + 1])).is_err());
        assert_eq!(parse_openssh(&rsa(&vec![0x45; 1 << 20])), Err(DecodeError("bignum too large")));
    }
}
