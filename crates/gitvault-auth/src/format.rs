//! Token formats, checksums, generation and hashing.
//!
//! Legacy sources:
//! - `packages/oauth_access_tokens/app/models/oauth_access.rb:19-47` (prefixes,
//!   lengths), `:191-211` (CRC32 + Base62 checksum), `:410-420` (hashing and
//!   generation).
//! - `packages/oauth_access_tokens/app/public/oauth_access_tokens/domain.rb:84`
//!   (40-hex legacy pattern), `:106-115` (token regex, case-insensitive).
//! - `packages/programmatic_access_tokens/app/public/programmatic_access_tokens/domain.rb:6-9`
//!   (fine-grained prefixes), `:36-58` (SHA-256 + Base32 checksum).
//! - `packages/access_tokens/app/public/access_tokens.rb:44-56` (hashing:
//!   Base64 SHA-256 for every type), `:58-77` (type), `:79-101` (description).
//! - `lib/base62.rb`, `lib/github/base32.rb`.

use base64::Engine;
use sha2::{Digest, Sha256};

/// `OauthAccess::OAUTH_PREFIX`.
pub const OAUTH_PREFIX: &str = "gho_";
/// `OauthAccess::PAT_PREFIX`.
pub const PAT_PREFIX: &str = "ghp_";
/// `OauthAccess::USER_TO_SERVER_PREFIX`.
pub const USER_TO_SERVER_PREFIX: &str = "ghu_";
/// `ProgrammaticAccessTokens::Domain::TOKEN_PREFIXES` (current prefix).
pub const FINE_GRAINED_PREFIX: &str = "gitvault_pat_";
/// `ProgrammaticAccessTokens::Domain::TOKEN_PREFIXES` (short prefix).
pub const FINE_GRAINED_SHORT_PREFIX: &str = "gh1_";

/// `OauthAccess::TOKEN_BYTES`: length of the random part.
pub const TOKEN_BYTES: usize = 30;
/// `OauthAccess::TOKEN_LENGTH`: random part plus checksum.
pub const TOKEN_LENGTH: usize = 36;
/// `OauthAccess::TOKEN_PREFIX_LENGTH`.
pub const TOKEN_PREFIX_LENGTH: usize = 4;
/// `OauthAccess::TOKEN_CHECKSUM_LENGTH`.
pub const TOKEN_CHECKSUM_LENGTH: usize = 6;
/// `ProgrammaticAccessTokens::Domain::TOKEN_SUFFIX_LENGTH`.
pub const FG_SUFFIX_LENGTH: usize = 8;
/// `ProgrammaticAccessTokens::Domain::TOKEN_CHECKSUM_LENGTH`.
pub const FG_CHECKSUM_LENGTH: usize = 8;

/// The token types this crate handles. Server-to-server (`ghs_`), refresh
/// (`ghr_`) and authnd tokens belong to other units and classify as `None`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TokenKind {
    /// `gho_`: OAuth app access token.
    OAuth,
    /// `ghp_`: personal access token (classic).
    ClassicPat,
    /// `ghu_` (fixed length): GitVault App user-to-server token.
    UserToServer,
    /// 40 lowercase hex characters: OAuth token created before 2021-04-05.
    LegacyHex,
    /// `gitvault_pat_` / `gh1_`: fine-grained personal access token.
    FineGrained,
}

impl TokenKind {
    /// `AccessTokens.token_description`.
    pub fn description(self) -> &'static str {
        match self {
            TokenKind::OAuth => "OAuth access token",
            TokenKind::ClassicPat => "Personal access token (classic)",
            TokenKind::UserToServer => "GitVault App user-to-server token",
            TokenKind::LegacyHex => "OAuth access token created before 2021-04-05",
            TokenKind::FineGrained => "Fine-grained personal access token",
        }
    }

    /// Whether this is an `OauthAccess` (scoped) token rather than a
    /// programmatic access (fine-grained) token.
    pub fn is_oauth_access(self) -> bool {
        !matches!(self, TokenKind::FineGrained)
    }
}

/// `AccessTokens.get_token_type` restricted to the kinds above. The order
/// follows legacy: the OAuth regex first, then the legacy hex pattern, then the
/// fine-grained prefix.
pub fn classify(token: &str) -> Option<TokenKind> {
    if let Some(kind) = oauth_regex_kind(token) {
        return Some(kind);
    }
    if is_legacy_hex(token) {
        return Some(TokenKind::LegacyHex);
    }
    if token.starts_with(FINE_GRAINED_PREFIX) || token.starts_with(FINE_GRAINED_SHORT_PREFIX) {
        return Some(TokenKind::FineGrained);
    }
    None
}

/// `OauthAccessTokens::Domain.token_regex`: `/\A(gho_|ghp_|ghu_)[a-zA-Z0-9]{36}\z/xi`.
/// The `i` flag makes the prefix case-insensitive.
fn oauth_regex_kind(token: &str) -> Option<TokenKind> {
    if token.len() != TOKEN_PREFIX_LENGTH + TOKEN_LENGTH || !token.is_ascii() {
        return None;
    }
    let (prefix, body) = token.split_at(TOKEN_PREFIX_LENGTH);
    if !body.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return None;
    }
    let prefix = prefix.to_ascii_lowercase();
    match prefix.as_str() {
        OAUTH_PREFIX => Some(TokenKind::OAuth),
        PAT_PREFIX => Some(TokenKind::ClassicPat),
        USER_TO_SERVER_PREFIX => Some(TokenKind::UserToServer),
        _ => None,
    }
}

/// `TOKEN_LEGACY_PATTERN = /\A[a-f0-9]{40}\z/`.
fn is_legacy_hex(token: &str) -> bool {
    token.len() == 40 && token.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// `AccessTokens.access_token?` for the kinds in this crate. Used by Basic
/// auth to decide whether the login or password field holds a token.
pub fn looks_like_token(token: &str) -> bool {
    classify(token).is_some()
}

/// `AccessTokens.hash_token`: Base64 (strict, padded) SHA-256 of the token.
/// This is the only form ever stored.
pub fn hash_token(token: &str) -> String {
    base64::engine::general_purpose::STANDARD.encode(Sha256::digest(token.as_bytes()))
}

/// `OauthAccess#hashed_token(hex: true)`: hex form used by audit logs.
pub fn hashed_token_hex(hashed: &str) -> Option<String> {
    let raw = base64::engine::general_purpose::STANDARD.decode(hashed).ok()?;
    Some(raw.iter().map(|b| format!("{b:02x}")).collect())
}

/// `token.last(8)`: the only part of a raw token kept (as `token_last_eight`).
pub fn last_eight(token: &str) -> String {
    let start = token.len().saturating_sub(8);
    token.get(start..).unwrap_or_default().to_owned()
}

/// Constant-time byte comparison. Length is not secret (both sides are
/// fixed-length hashes in practice).
pub fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b) {
        diff |= x ^ y;
    }
    // Keep the compiler from short-circuiting the loop.
    std::hint::black_box(diff) == 0
}

/// `Zlib.crc32`: CRC-32/ISO-HDLC (polynomial 0xEDB88320, reflected).
pub fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

const BASE62: &[u8; 62] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";

/// `Base62.encode(int, min_length:)` from `lib/base62.rb`.
pub fn base62_encode(mut n: u64, min_length: usize) -> String {
    let mut out = Vec::new();
    while n > 0 {
        out.push(BASE62[(n % 62) as usize]);
        n /= 62;
    }
    while out.len() < min_length {
        out.push(b'0');
    }
    out.reverse();
    String::from_utf8(out).expect("ascii")
}

/// `OauthAccess.checksum`: Base62 of CRC32, at least six characters.
pub fn oauth_checksum(random: &str) -> String {
    base62_encode(u64::from(crc32(random.as_bytes())), TOKEN_CHECKSUM_LENGTH)
}

/// `OauthAccess.validate_token_checksum`. Legacy 40-hex tokens have no
/// checksum (`OauthAccessTokens::Domain.valid_checksum?` returns false).
pub fn valid_oauth_checksum(token: &str) -> bool {
    if token.is_empty() || is_legacy_hex(token) || !token.is_ascii() {
        return false;
    }
    if token.len() < TOKEN_PREFIX_LENGTH + TOKEN_CHECKSUM_LENGTH {
        return false;
    }
    let body = &token[TOKEN_PREFIX_LENGTH..token.len() - TOKEN_CHECKSUM_LENGTH];
    let sum = &token[token.len() - TOKEN_CHECKSUM_LENGTH..];
    oauth_checksum(body) == sum
}

const BASE32: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

/// `GitVault::Base32.encode`: unpadded RFC 4648 Base32. The input is
/// zero-padded to a multiple of five bytes and every output character is kept
/// (legacy does not trim the characters produced by padding).
pub fn base32_encode(raw: &[u8]) -> String {
    let mut out = String::new();
    for chunk in raw.chunks(5) {
        let mut buf = [0u8; 5];
        buf[..chunk.len()].copy_from_slice(chunk);
        let n = buf.iter().fold(0u64, |acc, &b| (acc << 8) | u64::from(b));
        for i in (0..8).rev() {
            out.push(BASE32[((n >> (i * 5)) & 0x1f) as usize] as char);
        }
    }
    out
}

/// `ProgrammaticAccessTokens::Domain.valid_checksum?`: drop the 8-character
/// random suffix; the 8 characters before it must equal the first 8 Base32
/// characters of SHA-256 of everything before them (prefix included).
pub fn valid_fine_grained_checksum(token: &str) -> bool {
    if token.is_empty() || !token.is_ascii() || token.len() < FG_SUFFIX_LENGTH + FG_CHECKSUM_LENGTH
    {
        return false;
    }
    let without_suffix = &token[..token.len() - FG_SUFFIX_LENGTH];
    let split = without_suffix.len() - FG_CHECKSUM_LENGTH;
    let (body, sum) = without_suffix.split_at(split);
    fine_grained_checksum(body) == sum
}

fn fine_grained_checksum(body: &str) -> String {
    base32_encode(&Sha256::digest(body.as_bytes()))[..FG_CHECKSUM_LENGTH].to_owned()
}

/// Validates the checksum for any kind (`AccessTokens.valid_checksum_result`).
/// Legacy hex tokens have none and pass here (`:legacy_unsupported`).
pub fn valid_checksum(kind: TokenKind, token: &str) -> bool {
    match kind {
        TokenKind::LegacyHex => true,
        TokenKind::FineGrained => valid_fine_grained_checksum(token),
        _ => valid_oauth_checksum(token),
    }
}

/// `SecureRandom.alphanumeric(len)`: uniform over `[A-Za-z0-9]`.
pub fn random_alphanumeric(len: usize) -> String {
    const ALNUM: &[u8; 62] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
    let mut out = String::with_capacity(len);
    let mut buf = [0u8; 64];
    while out.len() < len {
        getrandom::fill(&mut buf).expect("OS random source");
        for &b in &buf {
            // Rejection sampling: 248 = 4 * 62 keeps the distribution uniform.
            if b < 248 && out.len() < len {
                out.push(ALNUM[(b % 62) as usize] as char);
            }
        }
    }
    out
}

/// A freshly generated token. The raw value is shown to the user once and is
/// redacted from `Debug`.
pub struct NewToken {
    pub raw: String,
    pub hashed: String,
    pub last_eight: String,
    pub kind: TokenKind,
}

impl std::fmt::Debug for NewToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NewToken")
            .field("raw", &"[REDACTED]")
            .field("last_eight", &self.last_eight)
            .field("kind", &self.kind)
            .finish()
    }
}

impl NewToken {
    fn from_raw(raw: String, kind: TokenKind) -> Self {
        Self { hashed: hash_token(&raw), last_eight: last_eight(&raw), raw, kind }
    }
}

/// `OauthAccess#generate_random_token_pair`: prefix + 30 random alphanumerics
/// + Base62(CRC32(random)). Only for the `OauthAccess` kinds with a prefix.
pub fn generate_oauth(kind: TokenKind) -> NewToken {
    let prefix = match kind {
        TokenKind::OAuth => OAUTH_PREFIX,
        TokenKind::ClassicPat => PAT_PREFIX,
        TokenKind::UserToServer => USER_TO_SERVER_PREFIX,
        TokenKind::LegacyHex | TokenKind::FineGrained => {
            panic!("generate_oauth: {kind:?} is not generated")
        }
    };
    let random = random_alphanumeric(TOKEN_BYTES);
    let raw = format!("{prefix}{random}{}", oauth_checksum(&random));
    NewToken::from_raw(raw, kind)
}

/// Fine-grained token generation. Legacy delegates generation to authnd
/// (`ProgrammaticAccessToken::Creator`), which is not in the snapshot. The
/// layout follows the revocation API's recogniser
/// (`packages/authentication/app/models/token_identification.rb:6`,
/// `gitvault_pat_[0-9][A-Za-z0-9]{21}_[A-Za-z0-9]{59}`): the 59-character part
/// is 43 random characters, the legacy checksum and an 8-character random
/// suffix, so `valid_fine_grained_checksum` accepts it. The leading digit is
/// `1` (its meaning is not visible in the snapshot).
pub fn generate_fine_grained() -> NewToken {
    let body = format!(
        "{FINE_GRAINED_PREFIX}1{}_{}",
        random_alphanumeric(21),
        random_alphanumeric(59 - FG_CHECKSUM_LENGTH - FG_SUFFIX_LENGTH)
    );
    let raw = format!(
        "{body}{}{}",
        fine_grained_checksum(&body),
        random_alphanumeric(FG_SUFFIX_LENGTH)
    );
    NewToken::from_raw(raw, TokenKind::FineGrained)
}

/// The strict, case-sensitive recognisers of the credential revocation API
/// (`TokenIdentification`, `token_identification.rb:5-8`). Returns the kind
/// for revocable tokens this crate handles.
pub fn identify_revocable(token: &str) -> Option<TokenKind> {
    let alnum = |s: &str, n: usize| s.len() == n && s.bytes().all(|b| b.is_ascii_alphanumeric());
    for (prefix, kind) in [
        (PAT_PREFIX, TokenKind::ClassicPat),
        (OAUTH_PREFIX, TokenKind::OAuth),
        (USER_TO_SERVER_PREFIX, TokenKind::UserToServer),
    ] {
        if let Some(rest) = token.strip_prefix(prefix) {
            return alnum(rest, TOKEN_LENGTH).then_some(kind);
        }
    }
    let fg = |rest: &str, first_digit: bool| {
        let Some((a, b)) = rest.split_once('_') else { return false };
        let a_ok = if first_digit {
            a.len() == 22 && a.as_bytes()[0].is_ascii_digit() && alnum(a, 22)
        } else {
            alnum(a, 21)
        };
        a_ok && alnum(b, 59)
    };
    if let Some(rest) = token.strip_prefix(FINE_GRAINED_SHORT_PREFIX) {
        return fg(rest, false).then_some(TokenKind::FineGrained);
    }
    if let Some(rest) = token.strip_prefix(FINE_GRAINED_PREFIX) {
        return fg(rest, true).then_some(TokenKind::FineGrained);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc32_matches_zlib() {
        assert_eq!(crc32(b""), 0);
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(crc32(b"The quick brown fox jumps over the lazy dog"), 0x414F_A339);
    }

    #[test]
    fn base62_matches_legacy() {
        assert_eq!(base62_encode(0, 6), "000000");
        assert_eq!(base62_encode(61, 0), "z");
        assert_eq!(base62_encode(62, 0), "10");
        assert_eq!(base62_encode(u64::from(u32::MAX), 6), "4gfFC3");
    }

    #[test]
    fn base32_matches_legacy_doc_example() {
        assert_eq!(base32_encode(b"rails"), "OJQWS3DT");
        // Padding characters are kept, as in legacy.
        assert_eq!(base32_encode(b"f"), "MYAAAAAA");
    }

    #[test]
    fn generated_tokens_validate_and_classify() {
        for kind in [TokenKind::OAuth, TokenKind::ClassicPat, TokenKind::UserToServer] {
            let t = generate_oauth(kind);
            assert_eq!(t.raw.len(), 40);
            assert_eq!(classify(&t.raw), Some(kind));
            assert!(valid_oauth_checksum(&t.raw));
            assert_eq!(t.hashed, hash_token(&t.raw));
            assert_eq!(t.hashed.len(), 44);
            assert!(!format!("{t:?}").contains(&t.raw));
        }
        let fg = generate_fine_grained();
        assert_eq!(classify(&fg.raw), Some(TokenKind::FineGrained));
        assert!(valid_fine_grained_checksum(&fg.raw));
        assert_eq!(identify_revocable(&fg.raw), Some(TokenKind::FineGrained));
        assert_eq!(identify_revocable(&generate_oauth(TokenKind::OAuth).raw), Some(TokenKind::OAuth));
        assert_eq!(identify_revocable(&format!("GHP_{}", "a".repeat(36))), None);
        assert_eq!(identify_revocable(&"a".repeat(40)), None);
    }

    #[test]
    fn tampered_checksum_fails() {
        let t = generate_oauth(TokenKind::ClassicPat).raw;
        let mut bad = t.clone().into_bytes();
        bad[10] = if bad[10] == b'a' { b'b' } else { b'a' };
        assert!(!valid_oauth_checksum(std::str::from_utf8(&bad).unwrap()));
    }

    #[test]
    fn classify_follows_legacy_patterns() {
        assert_eq!(classify(&"a".repeat(40)), Some(TokenKind::LegacyHex));
        assert_eq!(classify(&"A".repeat(40)), None);
        assert_eq!(classify(&format!("GHP_{}", "a".repeat(36))), Some(TokenKind::ClassicPat));
        assert_eq!(classify(&format!("ghp_{}", "a".repeat(35))), None);
        assert_eq!(classify("gh1_x"), Some(TokenKind::FineGrained));
        assert_eq!(classify("ghs_abc"), None);
        assert!(!valid_oauth_checksum(&"a".repeat(40)));
    }

    #[test]
    fn hash_is_base64_sha256() {
        assert_eq!(hash_token("abc"), "ungWv48Bz+pBQUDeXa4iI7ADYaOWF3qctBD/YfIAFa0=");
        assert_eq!(
            hashed_token_hex(&hash_token("abc")).unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn ct_eq_works() {
        assert!(ct_eq(b"abc", b"abc"));
        assert!(!ct_eq(b"abc", b"abd"));
        assert!(!ct_eq(b"abc", b"ab"));
    }
}
