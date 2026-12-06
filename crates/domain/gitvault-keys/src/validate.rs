//! Key normalization and the validations shared by authentication and
//! signing keys, with the exact legacy messages.
//!
//! Source: `packages/authentication/app/models/public_key/shared_validations.rb`
//! (`SharedValidations`), `public_key.rb` and `git_signing_ssh_public_key.rb`.

use crate::ssh::{Algo, DecodeError, Material, SshPublicKey};
use crate::weak::weak_rsa_modulus;

/// `PUBLIC_KEY_RECOMMENDATION` (shared_validations.rb:9).
pub const PUBLIC_KEY_RECOMMENDATION: &str =
    "GitVault recommends using ssh-keygen to generate a RSA key of at least 3072 bits.";

/// A model attribute an error is attached to (`errors.add :attr`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Attr {
    Base,
    Key,
    Title,
    User,
    UserId,
    KeyId,
    PublicKey,
    RawKey,
    Name,
}

impl Attr {
    /// The attribute name as the API prints it.
    pub fn name(self) -> &'static str {
        match self {
            Attr::Base => "base",
            Attr::Key => "key",
            Attr::Title => "title",
            Attr::User => "user",
            Attr::UserId => "user_id",
            Attr::KeyId => "key_id",
            Attr::PublicKey => "public_key",
            Attr::RawKey => "raw_key",
            Attr::Name => "name",
        }
    }
}

/// One ActiveModel error.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldError {
    pub attr: Attr,
    pub message: String,
}

/// `ActiveModel::Errors`, in insertion order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Errors(pub Vec<FieldError>);

impl Errors {
    pub fn add(&mut self, attr: Attr, message: impl Into<String>) {
        self.0.push(FieldError { attr, message: message.into() });
    }

    pub fn on(&self, attr: Attr) -> bool {
        self.0.iter().any(|e| e.attr == attr)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// `strip_whitespace`: strip, then drop every CR and LF.
pub fn strip_whitespace(key: &str) -> String {
    key.trim().replace(['\r', '\n'], "")
}

/// `strip_prefix`: `\ASSH(Key)?:`.
pub fn strip_prefix(key: &str) -> String {
    key.strip_prefix("SSHKey:").or_else(|| key.strip_prefix("SSH:")).unwrap_or(key).to_owned()
}

/// `strip_comments`: the first two whitespace-separated fields.
pub fn strip_comments(key: &str) -> String {
    key.split_ascii_whitespace().take(2).collect::<Vec<_>>().join(" ")
}

/// `normalize_key`.
pub fn normalize_key(key: &str) -> String {
    strip_comments(&strip_prefix(&strip_whitespace(key)))
}

/// The `before_validation` chain (`strip_whitespace, set_title, strip_prefix,
/// strip_comments`): returns the stored key and title. A blank title takes the
/// key's third field (the comment's first word).
pub fn prepare(key: Option<&str>, title: Option<&str>) -> (String, Option<String>) {
    let key = strip_whitespace(key.unwrap_or(""));
    let mut title = title.map(str::to_owned);
    if title.as_deref().is_none_or(is_blank) {
        if let Some(third) = key.split_ascii_whitespace().nth(2) {
            title = Some(third.to_owned());
        }
    }
    let key = strip_comments(&strip_prefix(&key));
    (key, title)
}

/// Rails `blank?` for strings.
pub fn is_blank(s: &str) -> bool {
    s.chars().all(char::is_whitespace)
}

/// The `title` reader: a blank title shows the first 26 characters of the key.
pub fn display_title(title: Option<&str>, key: &str) -> String {
    match title {
        Some(t) if !is_blank(t) => t.to_owned(),
        _ => key.chars().take(26).collect(),
    }
}

/// Deployment and feature-flag inputs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KeyRules {
    /// `GitVault.fips_mode?`: Ed25519 keys are refused.
    pub fips_mode: bool,
    /// `GitVault.enterprise?`: no email requirement.
    pub enterprise: bool,
    /// `ssh_longer_rsa_keys` feature flag for the key's user.
    pub longer_rsa_keys: bool,
}

/// `allowed_algos` (shared_validations.rb:232-244).
pub fn allowed_algos(fips_mode: bool) -> Vec<Algo> {
    let mut a = vec![Algo::Rsa, Algo::EcdsaP256, Algo::EcdsaP384, Algo::EcdsaP521];
    if !fips_mode {
        a.push(Algo::Ed25519);
    }
    a.push(Algo::SkEcdsaP256);
    if !fips_mode {
        a.push(Algo::SkEd25519);
    }
    a
}

/// Which table a key goes to; decides the minimum RSA size and messages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyTable {
    /// `PublicKey`: authentication and deploy keys.
    Auth,
    /// `GitSigningSshPublicKey`.
    Signing,
}

impl KeyTable {
    /// `min_key_bit_length` (public_key.rb:77-79, git_signing_ssh_public_key.rb:18-20).
    pub fn min_key_bit_length(self, longer_rsa_keys: bool) -> u64 {
        match (self, longer_rsa_keys) {
            (_, true) => 3071,
            (KeyTable::Auth, false) => 1023,
            (KeyTable::Signing, false) => 2047,
        }
    }

    /// `user_has_email` message.
    pub fn email_message(self) -> &'static str {
        match self {
            KeyTable::Auth => "To be extra safe, please add an email address to your account before creating a public key.",
            KeyTable::Signing => {
                "To be extra safe, please add an email address to your account before creating a signing key."
            }
        }
    }
}

/// Facts looked up before validating (all depend on the fingerprint).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Lookups {
    /// `GitVault::SSH.blocklisted_key?`.
    pub blocked: bool,
    /// `uniqueness_of_key`: another row of the same table has the fingerprint.
    pub duplicate_in_table: bool,
    /// The other table has the fingerprint on a row whose `user_id` differs
    /// (a deploy key has none, so it always differs).
    pub other_table_conflict: bool,
    /// `ApplicationMailer::Helpers.user_email(user)` is present.
    pub user_has_email: bool,
}

/// The key being validated.
pub struct Candidate<'a> {
    pub table: KeyTable,
    /// The stored (prepared) key text.
    pub key: &'a str,
    pub title: Option<&'a str>,
    pub parsed: &'a Result<SshPublicKey, DecodeError>,
    /// A deploy key (no email requirement).
    pub repository_key: bool,
    /// `on: :create` validations run.
    pub creating: bool,
}

/// `weak_key?`: only RSA can be weak; an unparsable key counts as weak.
pub fn weak_key(parsed: &Result<SshPublicKey, DecodeError>) -> bool {
    match parsed {
        Ok(k) => match &k.material {
            Material::Rsa { n, .. } => weak_rsa_modulus(n),
            _ => false,
        },
        Err(_) => true,
    }
}

/// The `SharedValidations` callbacks in declaration order, then the
/// table's cross-table duplicate rule. Model-specific validations (user or
/// repository assignment, unicode titles) are added by the callers.
pub fn shared(c: &Candidate<'_>, rules: &KeyRules, l: &Lookups) -> Errors {
    let mut e = Errors::default();

    // key_type_validity
    match c.parsed {
        Err(_) => e.add(Attr::Key, "is invalid. You must supply a key in OpenSSH public key format"),
        Ok(k) => {
            let allowed = allowed_algos(rules.fips_mode);
            if !allowed.contains(&k.algo) {
                let list = allowed.iter().map(|a| format!("'{}'", a.id())).collect::<Vec<_>>().join(", ");
                e.add(
                    Attr::Key,
                    format!("is invalid. It must begin with {list}. Check that you're copying the public half of the key"),
                );
            }
        }
    }
    // key_validity: the fingerprint is "bogus" only for unparsable keys,
    // which already failed above (multi-tenant shortcodes are not modelled).
    // uncompromised_key
    if !e.on(Attr::Key) && !c.key.is_empty() && l.blocked {
        e.add(Attr::Key, "is blocked because its private key has been compromised.");
    }
    if c.creating {
        // key_length: only for ssh-rsa and ssh-dss text prefixes.
        if !e.on(Attr::Key) {
            let key_type = c.key.split_ascii_whitespace().next().unwrap_or("");
            if key_type == "ssh-rsa" || key_type == "ssh-dss" {
                let bits = c.parsed.as_ref().map(SshPublicKey::bit_length).unwrap_or(0);
                if bits < c.table.min_key_bit_length(rules.longer_rsa_keys) {
                    e.add(Attr::Key, format!("is too short. {PUBLIC_KEY_RECOMMENDATION}"));
                }
            }
        }
        // not_weak_key
        if !e.on(Attr::Key) && weak_key(c.parsed) {
            e.add(Attr::Key, format!("is weak. {PUBLIC_KEY_RECOMMENDATION}"));
        }
    }
    // uniqueness_of_key
    if !e.on(Attr::Key) && l.duplicate_in_table {
        e.add(Attr::Key, "is already in use");
    }
    // user_has_email (on create)
    if c.creating && !rules.enterprise && !c.repository_key && !l.user_has_email {
        e.add(Attr::Base, c.table.email_message());
    }
    // validates :title, length: { maximum: 255 }, allow_blank: true
    let title = display_title(c.title, c.key);
    if !is_blank(&title) && title.chars().count() > 255 {
        e.add(Attr::Title, "is too long (maximum is 255 characters)");
    }
    e
}

/// `auth_key_is_not_someone_elses_signing_key` /
/// `signing_key_is_not_someone_elses_auth_key`.
pub fn cross_table(e: &mut Errors, l: &Lookups) {
    if !e.on(Attr::Key) && l.other_table_conflict {
        e.add(Attr::Key, "is already in use");
    }
}

/// `GitVault::UTF8.valid_unicode3?`: no code point above U+FFFF.
pub fn valid_unicode3(s: &str) -> bool {
    s.chars().all(|c| (c as u32) <= 0xFFFF)
}

/// `Unicode3Validator::ERROR_MESSAGE`.
pub const UNICODE3_MESSAGE: &str = "doesn't accept 4-byte Unicode";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ssh::tests::{rsa_key, ED25519};
    use num_bigint::BigUint;

    #[test]
    fn prepare_takes_title_from_comment() {
        let (key, title) = prepare(Some("  SSH:ssh-ed25519 AAAA my laptop\n"), None);
        assert_eq!(key, "ssh-ed25519 AAAA");
        assert_eq!(title.as_deref(), Some("my"));
        let (_, title) = prepare(Some("ssh-ed25519 AAAA c"), Some("given"));
        assert_eq!(title.as_deref(), Some("given"));
        assert_eq!(display_title(None, "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5"), "ssh-ed25519 AAAAC3NzaC1lZD");
        assert_eq!(normalize_key("SSHKey:a b c"), "a b");
    }

    fn check(table: KeyTable, key: &str, rules: KeyRules, l: Lookups) -> Vec<String> {
        let (key, title) = prepare(Some(key), None);
        let parsed = SshPublicKey::parse_openssh(&key);
        let c = Candidate { table, key: &key, title: title.as_deref(), parsed: &parsed, repository_key: false, creating: true };
        let mut e = shared(&c, &rules, &l);
        cross_table(&mut e, &l);
        e.0.into_iter().map(|e| format!("{} {}", e.attr.name(), e.message)).collect()
    }

    fn ok() -> Lookups {
        Lookups { user_has_email: true, ..Lookups::default() }
    }

    #[test]
    fn messages() {
        assert_eq!(check(KeyTable::Auth, ED25519, KeyRules::default(), ok()), Vec::<String>::new());
        assert_eq!(
            check(KeyTable::Auth, "nope", KeyRules::default(), ok()),
            ["key is invalid. You must supply a key in OpenSSH public key format"]
        );
        assert_eq!(
            check(KeyTable::Auth, ED25519, KeyRules { fips_mode: true, ..KeyRules::default() }, ok()),
            ["key is invalid. It must begin with 'ssh-rsa', 'ecdsa-sha2-nistp256', 'ecdsa-sha2-nistp384', 'ecdsa-sha2-nistp521', 'sk-ecdsa-sha2-nistp256@openssh.com'. Check that you're copying the public half of the key"]
        );
        assert_eq!(
            check(KeyTable::Auth, ED25519, KeyRules::default(), Lookups { blocked: true, duplicate_in_table: true, ..ok() }),
            ["key is blocked because its private key has been compromised."]
        );
        assert_eq!(
            check(KeyTable::Signing, ED25519, KeyRules::default(), Lookups { other_table_conflict: true, ..Lookups::default() }),
            [
                "base To be extra safe, please add an email address to your account before creating a signing key.",
                "key is already in use"
            ]
        );
    }

    #[test]
    fn rsa_sizes_and_weakness() {
        // 2048-bit odd modulus with no small factors is hard to build here;
        // a power of two plus one is divisible by 3 for odd exponents? Use
        // 2^2047 + 1 (divisible by 3) to exercise "weak".
        let weak = (BigUint::from(1u32) << 2047u32) + BigUint::from(1u32);
        assert_eq!(
            check(KeyTable::Auth, &rsa_key(&weak, 65537), KeyRules::default(), ok()),
            [format!("key is weak. {PUBLIC_KEY_RECOMMENDATION}")]
        );
        let short = (BigUint::from(1u32) << 1500u32) + BigUint::from(1u32);
        assert_eq!(
            check(KeyTable::Signing, &rsa_key(&short, 65537), KeyRules::default(), ok()),
            [format!("key is too short. {PUBLIC_KEY_RECOMMENDATION}")]
        );
        assert_eq!(check(KeyTable::Auth, &rsa_key(&short, 65537), KeyRules::default(), ok()).len(), 1);
        assert_eq!(
            check(KeyTable::Auth, &rsa_key(&short, 65537), KeyRules { longer_rsa_keys: true, ..KeyRules::default() }, ok())[0],
            format!("key is too short. {PUBLIC_KEY_RECOMMENDATION}")
        );
    }
}
