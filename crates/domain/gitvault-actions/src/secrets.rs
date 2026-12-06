//! Actions secrets: name and value validation, limits, scoping, and the
//! encrypted-value contract.
//!
//! Storage and decryption live in Kredz (`lib/github/kredz_client/credz.rb`).
//! Rails receives a value the client sealed with the scope's public key,
//! base64-decodes it, checks the key id is current, wraps it in the legacy
//! Earthsmoke embedding (`Secrets.embed`, secrets.rb:19-22), base64-encodes the
//! result, and hands it to Kredz. That packing is ported exactly here; the
//! sealed box itself is never opened on dotcom. (On enterprise Rails decrypts
//! with a libsodium sealed box, credz_secrets_helper.rb:31-34; that is behind
//! the `SecretSealer` port, not reimplemented.)

use crate::error::ActionsError;

/// `SECRET_VALUE_MAX_SIZE` bytes of the *encrypted* value (credz.rb:27).
pub const SECRET_VALUE_MAX_SIZE: usize = 64_000;
pub const SECRET_VALUE_MAX_SIZE_MESSAGE: &str = "Value is too large.";
/// `SECRET_KEY_MAX_SIZE` (credz.rb:29). Note legacy rejects `length >= 300`.
pub const SECRET_KEY_MAX_SIZE: usize = 300;
pub const SECRET_KEY_MAX_SIZE_MESSAGE: &str = "Secret key maximum size is 300 characters.";
/// `SECRET_KEY_RESERVED_PREFIX` (credz.rb:31).
pub const SECRET_KEY_RESERVED_PREFIX: &str = "GITVAULT_";
pub const SECRET_KEY_RESERVED_PREFIX_MESSAGE: &str = "Secret names must not start with GITVAULT_.";
pub const SECRET_KEY_VALID_CHAR_MESSAGE: &str = "Secret names can only contain alphanumeric characters ([a-z], [A-Z], [0-9]) or underscores (_). Spaces are not allowed. Must start with a letter ([a-z], [A-Z]) or underscores (_).";
pub const UNKNOWN_VISIBILITY_MESSAGE: &str = "Unknown visibility.";
/// Count limits, enforced by Kredz and mirrored in Rails (credz.rb:37-42).
pub const SECRET_ORG_MAX: usize = 1_000;
pub const SECRET_REPO_MAX: usize = 100;
pub const SECRET_REPO_MAX_INCREASED: usize = 125;
pub const SECRET_ENV_MAX: usize = 100;

/// Messages from the packing step (credz_secrets_helper.rb:36-61).
pub const INVALID_BASE64_MESSAGE: &str = "Provided value is not a valid base64 value.";
pub const SELECTED_REPOS_CONFLICT_MESSAGE: &str =
    "You cannot update selected repositories for a secret when the visibility is not set to 'selected'";

/// `SECRET_KEY_VALID_CHAR_REGEX` / `VARIABLE_KEY_VALID_CHAR_REGEX`:
/// `\A[A-Za-z_][A-Za-z0-9_]*\z` (credz.rb:33, varz.rb:44).
pub(crate) fn valid_identifier(name: &str) -> bool {
    let mut b = name.bytes();
    matches!(b.next(), Some(c) if c.is_ascii_alphabetic() || c == b'_')
        && b.all(|c| c.is_ascii_alphanumeric() || c == b'_')
}

/// Whose secret it is (`CREDENTIAL_OWNER_*_TYPE`, credz.rb:44-47).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SecretOwner {
    Repository(u64),
    Organization(u64),
    User(u64),
    Environment { repository_id: u64, environment_id: u64 },
}

impl SecretOwner {
    /// The count limit for the owner type (credz.rb:39-42). Repositories get the
    /// increased limit when Kredz has it enabled for them.
    pub fn max_secrets(self, repo_limit_increased: bool) -> Option<usize> {
        match self {
            Self::Organization(_) => Some(SECRET_ORG_MAX),
            Self::Repository(_) if repo_limit_increased => Some(SECRET_REPO_MAX_INCREASED),
            Self::Repository(_) => Some(SECRET_REPO_MAX),
            Self::Environment { .. } => Some(SECRET_ENV_MAX),
            Self::User(_) => None,
        }
    }
}

/// `CREDENTIAL_VISIBILITY_*` (credz.rb:56-77). Only org (and user) credentials
/// carry a non-owner visibility.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Visibility {
    Owner,
    All,
    Private,
    /// `selected_repositories`, filtered to the org's own repositories by the caller.
    Selected(Vec<u64>),
}

impl Visibility {
    /// `FROM_VISIBILITY_MAP` (credz.rb:73-77). Unknown strings are `None` and
    /// fail `validate_org_secret` with "Unknown visibility.".
    pub fn from_api(s: &str, selected: Vec<u64>) -> Option<Self> {
        match s {
            "all" => Some(Self::All),
            "private" => Some(Self::Private),
            "selected" => Some(Self::Selected(selected)),
            _ => None,
        }
    }

    /// `TO_VISIBILITY_MAP` (credz.rb:67-71).
    pub fn as_api(&self) -> Option<&'static str> {
        match self {
            Self::All => Some("all"),
            Self::Private => Some("private"),
            Self::Selected(_) => Some("selected"),
            Self::Owner => None,
        }
    }

    /// Whether an org secret with this visibility reaches a repository.
    pub fn includes(&self, repository_id: u64, repository_private: bool) -> bool {
        match self {
            Self::Owner => false,
            Self::All => true,
            Self::Private => repository_private,
            Self::Selected(ids) => ids.contains(&repository_id),
        }
    }
}

/// `Credz.validate_secret` (credz.rb:353-367), checks in legacy order.
pub fn validate_secret(name: &str, encrypted_value: &str) -> Result<(), ActionsError> {
    if !valid_identifier(name) {
        return Err(ActionsError::invalid(SECRET_KEY_VALID_CHAR_MESSAGE));
    }
    if name.chars().count() >= SECRET_KEY_MAX_SIZE {
        return Err(ActionsError::invalid(SECRET_KEY_MAX_SIZE_MESSAGE));
    }
    if name.to_ascii_uppercase().starts_with(SECRET_KEY_RESERVED_PREFIX) {
        return Err(ActionsError::invalid(SECRET_KEY_RESERVED_PREFIX_MESSAGE));
    }
    if encrypted_value.len() > SECRET_VALUE_MAX_SIZE {
        return Err(ActionsError::invalid(SECRET_VALUE_MAX_SIZE_MESSAGE));
    }
    Ok(())
}

/// `Credz.validate_org_secret` (credz.rb:369-375): visibility first.
pub fn validate_org_secret(name: &str, encrypted_value: &str, visibility: Option<&Visibility>) -> Result<(), ActionsError> {
    match visibility {
        Some(Visibility::All | Visibility::Private | Visibility::Selected(_)) => validate_secret(name, encrypted_value),
        _ => Err(ActionsError::invalid(UNKNOWN_VISIBILITY_MESSAGE)),
    }
}

/// Adding/removing one selected repository requires `selected` visibility
/// (app/api/organization_actions_secrets.rb:259-260).
pub fn check_selected_repo_change(visibility: &Visibility) -> Result<(), ActionsError> {
    match visibility {
        Visibility::Selected(_) => Ok(()),
        _ => Err(ActionsError::conflict(SELECTED_REPOS_CONFLICT_MESSAGE)),
    }
}

/// The public key a client seals secrets with (`GET .../secrets/public-key`,
/// app/api/actions_secrets.rb:17-37).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PublicKey {
    pub key_id: String,
    /// Base64 (strict) of the raw public key.
    pub key: String,
}

/// `Secrets.embed` (secrets.rb:19-22): `[2, id, data].pack("CQ>a*")`.
pub fn embed(id: u64, data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(9 + data.len());
    out.push(2);
    out.extend_from_slice(&id.to_be_bytes());
    out.extend_from_slice(data);
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnembedError {
    /// `raise "Invalid version"` (secrets.rb:28).
    InvalidVersion,
    /// `raise "ID mismatch"` (secrets.rb:29).
    IdMismatch,
}

/// `Secrets.unembed` (secrets.rb:25-31).
pub fn unembed(id: u64, embedded: &[u8]) -> Result<&[u8], UnembedError> {
    // Ruby's unpack yields nil for missing fields, which fails the comparisons.
    if embedded.first() != Some(&2) {
        return Err(UnembedError::InvalidVersion);
    }
    if embedded.len() < 9 {
        return Err(UnembedError::IdMismatch);
    }
    let got = u64::from_be_bytes(embedded[1..9].try_into().expect("8 bytes"));
    if got != id {
        return Err(UnembedError::IdMismatch);
    }
    Ok(&embedded[9..])
}

/// `pack_earthsmoke_value` then `Base64.strict_encode64`
/// (credz_secrets_helper.rb:36-61; actions_secrets.rb:170-173): the value Rails
/// sends to Kredz. `current_key_id` is the latest key version id.
pub fn pack_for_storage(encrypted_value_b64: &str, key_id: &str, current_key_id: u64) -> Result<String, ActionsError> {
    let raw = base64_strict_decode(encrypted_value_b64).ok_or_else(|| ActionsError::invalid(INVALID_BASE64_MESSAGE))?;
    if key_id != current_key_id.to_string() {
        return Err(ActionsError::invalid(format!(
            "Provided key `{key_id}` is not the latest version available. Call `GET /secrets/public-key` and resign the data using the latest key."
        )));
    }
    Ok(base64_strict_encode(&embed(current_key_id, &raw)))
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// `Base64.strict_encode64`.
pub fn base64_strict_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(B64[((n >> (18 - 6 * i)) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// `Base64.strict_decode64`: RFC 4648 alphabet, padding required, no
/// whitespace, and non-zero trailing bits rejected. `None` where Ruby raises
/// `ArgumentError`.
pub fn base64_strict_decode(s: &str) -> Option<Vec<u8>> {
    let bytes = s.as_bytes();
    if !bytes.len().is_multiple_of(4) {
        return None;
    }
    let val = |c: u8| B64.iter().position(|&x| x == c).map(|p| p as u32);
    let mut out = Vec::with_capacity(bytes.len() / 4 * 3);
    let quads = bytes.len() / 4;
    for (qi, q) in bytes.chunks(4).enumerate() {
        let last = qi + 1 == quads;
        let pad = q.iter().rev().take_while(|&&c| c == b'=').count();
        if pad > 2 || (pad > 0 && !last) {
            return None;
        }
        let mut n = 0u32;
        for (i, &c) in q.iter().enumerate() {
            let v = if i >= 4 - pad { 0 } else { val(c)? };
            n |= v << (18 - 6 * i);
        }
        let b = [(n >> 16) as u8, (n >> 8) as u8, n as u8];
        match pad {
            0 => out.extend_from_slice(&b),
            1 => {
                if b[2] != 0 {
                    return None;
                }
                out.extend_from_slice(&b[..2]);
            }
            _ => {
                if b[1] != 0 || b[2] != 0 {
                    return None;
                }
                out.push(b[0]);
            }
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn name_rules_in_order() {
        assert!(validate_secret("MY_SECRET", "x").is_ok());
        assert!(validate_secret("_x1", "x").is_ok());
        assert_eq!(validate_secret("1ABC", "x").unwrap_err().message(), SECRET_KEY_VALID_CHAR_MESSAGE);
        assert_eq!(validate_secret("A B", "x").unwrap_err().message(), SECRET_KEY_VALID_CHAR_MESSAGE);
        assert_eq!(validate_secret("", "x").unwrap_err().message(), SECRET_KEY_VALID_CHAR_MESSAGE);
        assert_eq!(validate_secret(&"A".repeat(300), "x").unwrap_err().message(), SECRET_KEY_MAX_SIZE_MESSAGE);
        assert!(validate_secret(&"A".repeat(299), "x").is_ok());
        assert_eq!(validate_secret("gitvault_token", "x").unwrap_err().message(), SECRET_KEY_RESERVED_PREFIX_MESSAGE);
        assert_eq!(validate_secret("A", &"x".repeat(64_001)).unwrap_err().message(), SECRET_VALUE_MAX_SIZE_MESSAGE);
        assert!(validate_secret("A", &"x".repeat(64_000)).is_ok());
    }

    #[test]
    fn org_visibility() {
        assert_eq!(validate_org_secret("A", "x", None).unwrap_err().message(), UNKNOWN_VISIBILITY_MESSAGE);
        assert_eq!(validate_org_secret("A", "x", Some(&Visibility::Owner)).unwrap_err().message(), UNKNOWN_VISIBILITY_MESSAGE);
        let sel = Visibility::from_api("selected", vec![3]).unwrap();
        assert!(validate_org_secret("A", "x", Some(&sel)).is_ok());
        assert!(sel.includes(3, false) && !sel.includes(4, true));
        assert!(Visibility::Private.includes(1, true) && !Visibility::Private.includes(1, false));
        assert!(check_selected_repo_change(&Visibility::All).is_err());
        assert_eq!(SecretOwner::Repository(1).max_secrets(false), Some(100));
        assert_eq!(SecretOwner::Repository(1).max_secrets(true), Some(125));
    }

    #[test]
    fn embed_matches_ruby_pack() {
        // [2, 258, "ab"].pack("CQ>a*") == "\x02\x00\x00\x00\x00\x00\x00\x01\x02ab"
        assert_eq!(embed(258, b"ab"), b"\x02\x00\x00\x00\x00\x00\x00\x01\x02ab".to_vec());
        assert_eq!(unembed(258, &embed(258, b"ab")), Ok(&b"ab"[..]));
        assert_eq!(unembed(1, &embed(258, b"ab")), Err(UnembedError::IdMismatch));
        assert_eq!(unembed(1, b"\x03"), Err(UnembedError::InvalidVersion));
    }

    #[test]
    fn base64_strict() {
        for s in ["", "f", "fo", "foo", "foob", "fooba", "foobar"] {
            assert_eq!(base64_strict_decode(&base64_strict_encode(s.as_bytes())).unwrap(), s.as_bytes());
        }
        assert_eq!(base64_strict_encode(b"foobar"), "Zm9vYmFy");
        assert!(base64_strict_decode("Zm9v\n").is_none());
        assert!(base64_strict_decode("Zm9").is_none());
        assert!(base64_strict_decode("Zh==").is_none()); // non-zero trailing bits
        assert!(base64_strict_decode("Zg=a").is_none());
    }

    #[test]
    fn pack() {
        let v = pack_for_storage("Zm9v", "7", 7).unwrap();
        assert_eq!(base64_strict_decode(&v).unwrap(), embed(7, b"foo"));
        assert_eq!(pack_for_storage("!!", "7", 7).unwrap_err().message(), INVALID_BASE64_MESSAGE);
        assert!(pack_for_storage("Zm9v", "6", 7).unwrap_err().message().starts_with("Provided key `6` is not the latest"));
    }
}
