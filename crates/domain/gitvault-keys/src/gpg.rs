//! GPG keys (`GpgKey`, `GpgKeyEmail`,
//! `packages/authentication/app/models/gpg_key.rb`, `gpg_key_email.rb`).

use crate::gpgverify::{DecodedKey, DecodedPublicKey, GpgTime};
use crate::validate::{valid_unicode3, Attr, Errors, UNICODE3_MESSAGE};
use crate::UnixTime;

/// `EXPIRED_GITVAULT_SIGNING_KEY_FINGERPRINT` (lib/git_signing/gpg.rb:10).
pub const EXPIRED_GITVAULT_SIGNING_KEY_ID: &str = "4AEE18F83AFDEB23";

/// A `gpg_key_emails` row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GpgKeyEmail {
    pub email: String,
    /// The user's `UserEmail` matched when the key was added.
    pub user_email_id: Option<u64>,
}

/// A `gpg_keys` row (primary key or subkey).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GpgKey {
    pub id: u64,
    pub user_id: u64,
    /// `None` for a primary key.
    pub primary_key_id: Option<u64>,
    pub name: Option<String>,
    /// The binary key id (last 8 bytes of the fingerprint).
    pub key_id: Vec<u8>,
    /// The binary public key packet.
    pub public_key: Vec<u8>,
    /// The armored key as uploaded (primary keys only).
    pub raw_key: Option<String>,
    pub expires_at: Option<UnixTime>,
    pub can_sign: bool,
    pub can_encrypt_comms: bool,
    pub can_encrypt_storage: bool,
    pub can_certify: bool,
    pub revoked: bool,
    /// Primary keys only; subkeys have none.
    pub emails: Vec<GpgKeyEmail>,
    pub created_at: UnixTime,
    pub updated_at: UnixTime,
}

/// `hex_key_id`.
pub fn hex_key_id(key_id: &[u8]) -> String {
    key_id.iter().map(|b| format!("{b:02X}")).collect()
}

/// `expires_at_value`: the epoch of a gpgverify `[epoch, offset]` pair (the
/// offset only changes the zone, not the instant).
pub fn expires_at_value(t: Option<GpgTime>) -> Option<UnixTime> {
    t.map(|(epoch, _)| epoch)
}

/// Last 8 bytes (`byteslice(-8..-1)`).
pub fn key_id_of(fingerprint: &[u8]) -> Vec<u8> {
    fingerprint[fingerprint.len().saturating_sub(8)..].to_vec()
}

impl GpgKey {
    pub fn hex_key_id(&self) -> String {
        hex_key_id(&self.key_id)
    }

    pub fn is_primary(&self) -> bool {
        self.primary_key_id.is_none()
    }

    pub fn is_subkey(&self) -> bool {
        !self.is_primary()
    }

    /// `expired?`.
    pub fn expired(&self, now: UnixTime) -> bool {
        self.expires_at.is_some_and(|e| e < now)
    }

    pub fn can_encrypt(&self) -> bool {
        self.can_encrypt_comms || self.can_encrypt_storage
    }
}

/// What `allowed_emails` needs about the key's user (`GpgKey#allowed_emails`,
/// gpg_key.rb:245-275).
pub trait EmailFacts {
    /// The state of a `UserEmail` row: `Some((email, verified))`, `None` if
    /// deleted.
    fn user_email(&self, user_email_id: u64) -> Option<(String, bool)>;
    /// `GitVault.email_verification_enabled?`.
    fn email_verification_enabled(&self) -> bool;
    /// `StealthEmail#legacy_email` for the user.
    fn legacy_stealth_email(&self, user_id: u64) -> String;
    /// The EMU form of an address (`add_emu_shortcode_to_emails`); identity
    /// for users outside an EMU enterprise.
    fn emu_email(&self, user_id: u64, email: &str) -> String;
}

/// `allowed_emails` of a primary key: the key's emails linked to a (verified)
/// `UserEmail`, plus the legacy stealth email when the key lists it. Subkeys
/// use their primary key's list.
pub fn allowed_emails(primary: &GpgKey, facts: &impl EmailFacts) -> Vec<String> {
    let verification = facts.email_verification_enabled();
    let mut out: Vec<String> = primary
        .emails
        .iter()
        .filter_map(|e| e.user_email_id)
        .filter_map(|id| facts.user_email(id))
        .filter(|(_, verified)| !verification || *verified)
        .map(|(email, _)| email.to_lowercase())
        .collect();
    let stealth = facts.legacy_stealth_email(primary.user_id);
    if primary.emails.iter().any(|e| e.email == stealth) {
        out.push(stealth.to_lowercase());
    }
    out
}

/// `allowed_email?(email)`.
pub fn allowed_email(primary: &GpgKey, email: Option<&str>, facts: &impl EmailFacts) -> bool {
    let Some(email) = email else { return false };
    let email = facts.emu_email(primary.user_id, &email.to_lowercase()).to_lowercase();
    allowed_emails(primary, facts).contains(&email)
}

/// Input of `create_from_armored_public_key`.
pub struct NewGpgKey<'a> {
    pub user_id: u64,
    pub armored: &'a str,
    pub name: &'a str,
    pub accept_revoked_keys: bool,
}

/// A validated key ready to insert: the primary key, its subkeys and emails.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GpgKeyPlan {
    pub primary: GpgKey,
    pub subkeys: Vec<GpgKey>,
}

/// `decode_armored_public_key` input cleanup: leading spaces of each line
/// removed, then stripped.
pub fn clean_armored(armored: &str) -> String {
    armored.lines().map(|l| l.trim_start_matches(' ')).collect::<Vec<_>>().join("\n").trim().to_owned()
}

fn row(user_id: u64, k: &DecodedKey, now: UnixTime) -> GpgKey {
    GpgKey {
        id: 0,
        user_id,
        primary_key_id: None,
        name: None,
        key_id: key_id_of(&k.fingerprint),
        public_key: k.raw_data.clone(),
        raw_key: None,
        expires_at: expires_at_value(k.expiration_at),
        can_sign: k.usage.signing,
        can_encrypt_comms: k.usage.encrypt_communications,
        can_encrypt_storage: k.usage.encrypt_storage,
        can_certify: k.usage.certification,
        revoked: k.revoked,
        emails: Vec::new(),
        created_at: now,
        updated_at: now,
    }
}

/// Facts the creation rules need from storage.
pub struct GpgLookups {
    /// Hex ids of this user's existing keys among the new subkey ids.
    pub existing_subkeys: Vec<String>,
    /// The user already has a key with the primary key id.
    pub duplicate_key_id: bool,
    /// The user already has a key with the same public key packet.
    pub duplicate_public_key: bool,
}

/// `create_from_armored_public_key` after decoding (gpg_key.rb:56-125):
/// the revocation rule, subkey dedup, the subkey uniqueness check and the
/// model validations. `emails` are the `[email, user_email_id]` rows from
/// `email_rows_for_identities`. Returns the plan or the model's errors.
pub fn plan(
    new: &NewGpgKey<'_>,
    decoded: &DecodedPublicKey,
    emails: Vec<GpgKeyEmail>,
    lookups: &GpgLookups,
    now: UnixTime,
) -> Result<GpgKeyPlan, Errors> {
    let mut errors = Errors::default();
    let Some(primary) = &decoded.primary_key else {
        // Legacy returns the decoded hash here and fails later; refuse it.
        errors.add(Attr::Base, crate::gpgverify::GENERIC_USER_MESSAGE);
        return Err(errors);
    };
    if primary.revoked && (!new.accept_revoked_keys || primary.compromised) {
        let why = if new.accept_revoked_keys { "compromised" } else { "revoked" };
        errors.add(Attr::Base, format!("The key was not added because the primary key is {why}"));
        return Err(errors);
    }

    let mut key = row(new.user_id, primary, now);
    key.name = Some(new.name.to_owned()).filter(|n| !n.is_empty());
    key.raw_key = Some(new.armored.to_owned());
    key.emails = emails;

    // Deduplicate subkeys by fingerprint, keeping the latest created.
    let mut subkeys: Vec<&DecodedKey> = Vec::new();
    for sk in &decoded.subkeys {
        match subkeys.iter_mut().find(|s| s.fingerprint == sk.fingerprint) {
            Some(existing) => {
                let created = |k: &DecodedKey| k.created_at.map_or(i64::MIN, |t| t.0);
                if created(sk) >= created(existing) {
                    *existing = sk;
                }
            }
            None => subkeys.push(sk),
        }
    }

    if !lookups.existing_subkeys.is_empty() {
        errors.add(
            Attr::Base,
            format!(
                "The key was not added because one or more subkeys already exist: {}",
                lookups.existing_subkeys.join(", ")
            ),
        );
        return Err(errors);
    }

    // Model validations (gpg_key.rb:24-49).
    if key.raw_key.as_deref().is_some_and(|r| !valid_unicode3(r)) {
        errors.add(Attr::RawKey, "contains unsupported characters");
    }
    if key.key_id.is_empty() {
        errors.add(Attr::KeyId, "can't be blank");
    } else if lookups.duplicate_key_id {
        errors.add(Attr::KeyId, "already exists");
    }
    if !key.key_id.is_empty() && key.key_id.len() != 8 {
        errors.add(Attr::KeyId, "is the wrong length (should be 8 characters)");
    }
    if key.public_key.is_empty() {
        errors.add(Attr::PublicKey, "can't be blank");
    } else if lookups.duplicate_public_key {
        errors.add(Attr::PublicKey, "already exists");
    }
    if key.public_key.len() > 100 * 1024 {
        errors.add(Attr::PublicKey, "is too long (maximum is 102400 characters)");
    }
    if let Some(name) = &key.name {
        if name.chars().count() > 100 {
            errors.add(Attr::Name, "is too long (maximum is 100 characters)");
        }
        if !valid_unicode3(name) {
            errors.add(Attr::Name, UNICODE3_MESSAGE);
        }
    }
    if !errors.is_empty() {
        return Err(errors);
    }

    // create_subkeys: drop revoked (and, unless accepted, compromised) ones.
    let subkeys = subkeys
        .into_iter()
        .filter(|s| !(s.revoked && (!new.accept_revoked_keys || s.compromised)))
        .map(|s| row(new.user_id, s, now))
        .collect();
    Ok(GpgKeyPlan { primary: key, subkeys })
}

/// `email_rows_for_identities`: each identity email, matched
/// case-insensitively to one of the user's emails (EMU addresses get the
/// enterprise shortcode first).
pub fn email_rows(identities: &[String], user_emails: &[(u64, String)], emu: impl Fn(&str) -> String) -> Vec<GpgKeyEmail> {
    identities
        .iter()
        .filter(|e| !crate::validate::is_blank(e))
        .map(|addr| {
            let stored = emu(addr);
            let id = user_emails.iter().find(|(_, e)| e.to_lowercase() == stored.to_lowercase()).map(|(id, _)| *id);
            GpgKeyEmail { email: addr.clone(), user_email_id: id }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gpgverify::KeyUsage;

    pub(crate) fn decoded(fp: u8, revoked: bool, compromised: bool) -> DecodedKey {
        DecodedKey {
            raw_data: vec![fp; 20],
            fingerprint: vec![fp; 20],
            created_at: Some((10, 0)),
            expiration_at: None,
            usage: KeyUsage { signing: true, ..KeyUsage::default() },
            revoked,
            compromised,
        }
    }

    fn lookups() -> GpgLookups {
        GpgLookups { existing_subkeys: vec![], duplicate_key_id: false, duplicate_public_key: false }
    }

    #[test]
    fn revocation_rules() {
        let new = NewGpgKey { user_id: 1, armored: "a", name: "", accept_revoked_keys: true };
        let d = DecodedPublicKey { primary_key: Some(decoded(1, true, false)), ..Default::default() };
        assert!(plan(&new, &d, vec![], &lookups(), 0).unwrap().primary.revoked);
        let d = DecodedPublicKey { primary_key: Some(decoded(1, true, true)), ..Default::default() };
        assert_eq!(
            plan(&new, &d, vec![], &lookups(), 0).unwrap_err().0[0].message,
            "The key was not added because the primary key is compromised"
        );
        let strict = NewGpgKey { accept_revoked_keys: false, ..new };
        let d = DecodedPublicKey { primary_key: Some(decoded(1, true, false)), ..Default::default() };
        assert_eq!(
            plan(&strict, &d, vec![], &lookups(), 0).unwrap_err().0[0].message,
            "The key was not added because the primary key is revoked"
        );
    }

    #[test]
    fn subkeys_and_validation() {
        let new = NewGpgKey { user_id: 1, armored: "a", name: "n", accept_revoked_keys: true };
        let mut newer = decoded(2, false, false);
        newer.created_at = Some((20, 0));
        newer.usage.signing = false;
        let d = DecodedPublicKey {
            primary_key: Some(decoded(1, false, false)),
            subkeys: vec![decoded(2, false, false), newer, decoded(3, true, true)],
            ..Default::default()
        };
        let p = plan(&new, &d, vec![], &lookups(), 5).unwrap();
        assert_eq!(p.subkeys.len(), 1);
        assert!(!p.subkeys[0].can_sign);
        assert_eq!(p.primary.hex_key_id(), "0101010101010101");
        assert_eq!(p.primary.name.as_deref(), Some("n"));

        let l = GpgLookups { existing_subkeys: vec!["0202020202020202".into()], ..lookups() };
        assert_eq!(
            plan(&new, &d, vec![], &l, 5).unwrap_err().0[0].message,
            "The key was not added because one or more subkeys already exist: 0202020202020202"
        );
        let l = GpgLookups { duplicate_key_id: true, duplicate_public_key: true, ..lookups() };
        let errs = plan(&NewGpgKey { name: &"x".repeat(101), ..new }, &d, vec![], &l, 5).unwrap_err();
        let msgs: Vec<String> = errs.0.iter().map(|e| format!("{} {}", e.attr.name(), e.message)).collect();
        assert_eq!(msgs, ["key_id already exists", "public_key already exists", "name is too long (maximum is 100 characters)"]);
    }

    struct Facts;
    impl EmailFacts for Facts {
        fn user_email(&self, id: u64) -> Option<(String, bool)> {
            match id {
                1 => Some(("A@x.com".into(), true)),
                2 => Some(("b@x.com".into(), false)),
                _ => None,
            }
        }
        fn email_verification_enabled(&self) -> bool {
            true
        }
        fn legacy_stealth_email(&self, _: u64) -> String {
            "me@users.noreply".into()
        }
        fn emu_email(&self, _: u64, e: &str) -> String {
            e.into()
        }
    }

    #[test]
    fn allowed() {
        let rows = email_rows(
            &["a@x.com".into(), "b@x.com".into(), "c@x.com".into(), "me@users.noreply".into(), " ".into()],
            &[(1, "A@X.com".into()), (2, "b@x.com".into())],
            |e| e.to_owned(),
        );
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[2].user_email_id, None);
        let mut key = plan(
            &NewGpgKey { user_id: 1, armored: "a", name: "", accept_revoked_keys: true },
            &DecodedPublicKey { primary_key: Some(decoded(1, false, false)), ..Default::default() },
            rows,
            &lookups(),
            0,
        )
        .unwrap()
        .primary;
        key.id = 1;
        assert_eq!(allowed_emails(&key, &Facts), ["a@x.com", "me@users.noreply"]);
        assert!(allowed_email(&key, Some("A@x.COM"), &Facts));
        assert!(!allowed_email(&key, Some("b@x.com"), &Facts));
        assert!(!allowed_email(&key, None, &Facts));
        assert_eq!(clean_armored("  -----BEGIN\n   abc\n"), "-----BEGIN\nabc");
    }
}
