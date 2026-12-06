//! Key creation: the model callbacks and validations around the stores.
//!
//! - `create_public_key`: `user.public_keys.create_with_verification`
//!   (public_key.rb:41-68), verified by the creating user.
//! - `create_signing_key`: `user.git_signing_ssh_public_keys.create`.
//! - `create_gpg_key`: `GpgKey.create_from_armored_public_key`
//!   (gpg_key.rb:56-125).

use gitvault_core::StorageError;

use crate::blocklist::{BlocklistUnavailable, KeyBlocklist};
use crate::gpg::{clean_armored, email_rows, hex_key_id, key_id_of, plan, GpgKey, GpgLookups, NewGpgKey};
use crate::gpgverify::GpgVerify;
use crate::ports::{GpgKeyStore, PublicKeyStore, SigningKeyStore, UserDirectory};
use crate::public_key::{CreatedBy, KeyOwner, PublicKey};
use crate::signing_key::SigningKey;
use crate::ssh::SshPublicKey;
use crate::validate::{self, valid_unicode3, Attr, Candidate, Errors, KeyRules, KeyTable, Lookups, UNICODE3_MESSAGE};
use crate::UnixTime;

/// Why a create failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CreateError {
    /// Validation errors (422 with `errors`).
    Invalid(Errors),
    /// The unique index fired after validation passed (legacy
    /// `RecordNotUnique`: "Validation failed: Key is already in use").
    AlreadyInUse,
    /// The blocklist could not be read (legacy raises: 500).
    Blocklist,
    Storage(StorageError),
}

impl From<StorageError> for CreateError {
    fn from(e: StorageError) -> Self {
        match e {
            StorageError::Conflict { .. } => CreateError::AlreadyInUse,
            other => CreateError::Storage(other),
        }
    }
}

impl From<BlocklistUnavailable> for CreateError {
    fn from(_: BlocklistUnavailable) -> Self {
        CreateError::Blocklist
    }
}

/// The ports key creation needs.
pub trait KeyPorts: Send + Sync {
    type PublicKeys: PublicKeyStore;
    type SigningKeys: SigningKeyStore;
    type GpgKeys: GpgKeyStore;
    type Users: UserDirectory;
    type Blocklist: KeyBlocklist;
    type Gpg: GpgVerify;

    fn public_keys(&self) -> &Self::PublicKeys;
    fn signing_keys(&self) -> &Self::SigningKeys;
    fn gpg_keys(&self) -> &Self::GpgKeys;
    fn users(&self) -> &Self::Users;
    fn blocklist(&self) -> &Self::Blocklist;
    fn gpg(&self) -> &Self::Gpg;
}

/// Input of an SSH key create.
#[derive(Clone, Debug, Default)]
pub struct NewSshKey {
    pub user_id: u64,
    pub title: Option<String>,
    pub key: Option<String>,
    /// The OAuth authorization of the request's token (`created_by` becomes
    /// `oauth_access`).
    pub oauth_authorization_id: Option<u64>,
}

struct Prepared {
    key: String,
    title: Option<String>,
    parsed: Result<SshPublicKey, crate::ssh::DecodeError>,
    fingerprint: String,
}

fn prepare(new: &NewSshKey) -> Prepared {
    let (key, title) = validate::prepare(new.key.as_deref(), new.title.as_deref());
    let parsed = SshPublicKey::parse_openssh(&key);
    // set_fingerprint_sha256: "bogus" for an unparsable key.
    let fingerprint = parsed.as_ref().map_or_else(|_| "bogus".to_owned(), SshPublicKey::fingerprint_sha256);
    Prepared { key, title, parsed, fingerprint }
}

async fn lookups<P: KeyPorts>(p: &P, table: KeyTable, prep: &Prepared, user_id: u64) -> Result<Lookups, CreateError> {
    let user_has_email = p.users().account(user_id).await?.is_some_and(|a| a.has_email);
    if prep.parsed.is_err() {
        return Ok(Lookups { user_has_email, ..Lookups::default() });
    }
    let fp = &prep.fingerprint;
    let blocked = p.blocklist().is_blocked(fp)?;
    let (duplicate_in_table, other_table_conflict) = match table {
        KeyTable::Auth => (
            p.public_keys().find_by_fingerprint(fp).await?.is_some(),
            p.signing_keys().find_by_fingerprint(fp).await?.is_some_and(|k| k.user_id != user_id),
        ),
        KeyTable::Signing => (
            p.signing_keys().find_by_fingerprint(fp).await?.is_some(),
            p.public_keys().find_by_fingerprint(fp).await?.is_some_and(|k| k.user_id() != Some(user_id)),
        ),
    };
    Ok(Lookups { blocked, duplicate_in_table, other_table_conflict, user_has_email })
}

/// `create_with_verification` for a user key.
pub async fn create_public_key<P: KeyPorts>(
    p: &P,
    new: NewSshKey,
    rules: &KeyRules,
    now: UnixTime,
) -> Result<PublicKey, CreateError> {
    let prep = prepare(&new);
    let l = lookups(p, KeyTable::Auth, &prep, new.user_id).await?;
    let c = Candidate {
        table: KeyTable::Auth,
        key: &prep.key,
        title: prep.title.as_deref(),
        parsed: &prep.parsed,
        repository_key: false,
        creating: true,
    };
    let mut errors = validate::shared(&c, rules, &l);
    // user_or_repository_assigned
    match p.users().account(new.user_id).await? {
        None => errors.add(Attr::Base, "one of either user_id or repository_id must be assigned"),
        Some(a) if !a.is_user => errors.add(Attr::User, "invalid user"),
        Some(_) => {}
    }
    validate::cross_table(&mut errors, &l);
    if !errors.is_empty() {
        return Err(CreateError::Invalid(errors));
    }
    let mut key = PublicKey {
        id: 0,
        owner: KeyOwner::User(new.user_id),
        title: prep.title,
        key: prep.key,
        fingerprint_sha256: prep.fingerprint,
        verified_at: None,
        verifier_id: None,
        creator_id: None,
        created_by: if new.oauth_authorization_id.is_some() { CreatedBy::OauthAccess } else { CreatedBy::User },
        oauth_authorization_id: new.oauth_authorization_id,
        unverification_reason: None,
        read_only: false,
        accessed_at: None,
        created_at: now,
        updated_at: now,
    };
    key.verify(new.user_id, now);
    Ok(p.public_keys().insert(key).await?)
}

/// `git_signing_ssh_public_keys.create`.
pub async fn create_signing_key<P: KeyPorts>(
    p: &P,
    new: NewSshKey,
    rules: &KeyRules,
    now: UnixTime,
) -> Result<SigningKey, CreateError> {
    let prep = prepare(&new);
    let l = lookups(p, KeyTable::Signing, &prep, new.user_id).await?;
    let c = Candidate {
        table: KeyTable::Signing,
        key: &prep.key,
        title: prep.title.as_deref(),
        parsed: &prep.parsed,
        repository_key: false,
        creating: true,
    };
    let mut errors = validate::shared(&c, rules, &l);
    // validates :title, unicode3: true
    if prep.title.as_deref().is_some_and(|t| !valid_unicode3(t)) {
        errors.add(Attr::Title, UNICODE3_MESSAGE);
    }
    validate::cross_table(&mut errors, &l);
    if !errors.is_empty() {
        return Err(CreateError::Invalid(errors));
    }
    let key = SigningKey {
        id: 0,
        user_id: new.user_id,
        title: prep.title,
        key: prep.key,
        fingerprint_sha256: prep.fingerprint,
        created_at: now,
        updated_at: now,
    };
    Ok(p.signing_keys().insert(key).await?)
}

/// `create_from_armored_public_key(armored, name:, accept_revoked_keys:)`.
pub async fn create_gpg_key<P: KeyPorts>(
    p: &P,
    user_id: u64,
    armored: &str,
    name: &str,
    accept_revoked_keys: bool,
    now: UnixTime,
) -> Result<(GpgKey, Vec<GpgKey>), CreateError> {
    let cleaned = clean_armored(armored);
    let decoded = match p.gpg().decode_public_keys(std::slice::from_ref(&cleaned)).await {
        Ok(mut v) if !v.is_empty() => v.remove(0),
        Ok(_) => crate::gpgverify::DecodedPublicKey::default(),
        Err(e) => {
            let mut errors = Errors::default();
            errors.add(Attr::Base, e.user_message());
            return Err(CreateError::Invalid(errors));
        }
    };

    let user_emails: Vec<(u64, String)> =
        p.users().emails(user_id).await?.into_iter().map(|e| (e.id, e.email)).collect();
    let mut emu = std::collections::HashMap::new();
    for e in &decoded.user_id_emails {
        emu.insert(e.clone(), p.users().emu_email(user_id, e).await?);
    }
    let emails = email_rows(&decoded.user_id_emails, &user_emails, |e| emu.get(e).cloned().unwrap_or_else(|| e.to_owned()));

    let mut l = GpgLookups { existing_subkeys: vec![], duplicate_key_id: false, duplicate_public_key: false };
    if let Some(primary) = &decoded.primary_key {
        let sub_ids: Vec<Vec<u8>> = decoded.subkeys.iter().map(|s| key_id_of(&s.fingerprint)).collect();
        if !sub_ids.is_empty() {
            l.existing_subkeys =
                p.gpg_keys().find_by_key_ids(user_id, &sub_ids).await?.iter().map(|k| hex_key_id(&k.key_id)).collect();
        }
        let id = key_id_of(&primary.fingerprint);
        l.duplicate_key_id = !p.gpg_keys().find_by_key_ids(user_id, &[id]).await?.is_empty();
        l.duplicate_public_key = p.gpg_keys().has_public_key(user_id, &primary.raw_data).await?;
    }
    let new = NewGpgKey { user_id, armored, name, accept_revoked_keys };
    let planned = plan(&new, &decoded, emails, &l, now).map_err(CreateError::Invalid)?;
    Ok(p.gpg_keys().insert(planned.primary, planned.subkeys).await?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blocklist::MemBlocklist;
    use crate::gpgverify::{DecodedKey, DecodedPublicKey, KeyUsage, MemGpgVerify};
    use crate::memory::{MemGpgKeys, MemPublicKeys, MemSigningKeys, MemUsers};
    use crate::ssh::tests::ED25519;

    #[derive(Default)]
    struct World {
        pk: MemPublicKeys,
        sk: MemSigningKeys,
        gk: MemGpgKeys,
        users: MemUsers,
        bl: MemBlocklist,
        gpg: MemGpgVerify,
    }

    impl KeyPorts for World {
        type PublicKeys = MemPublicKeys;
        type SigningKeys = MemSigningKeys;
        type GpgKeys = MemGpgKeys;
        type Users = MemUsers;
        type Blocklist = MemBlocklist;
        type Gpg = MemGpgVerify;
        fn public_keys(&self) -> &MemPublicKeys {
            &self.pk
        }
        fn signing_keys(&self) -> &MemSigningKeys {
            &self.sk
        }
        fn gpg_keys(&self) -> &MemGpgKeys {
            &self.gk
        }
        fn users(&self) -> &MemUsers {
            &self.users
        }
        fn blocklist(&self) -> &MemBlocklist {
            &self.bl
        }
        fn gpg(&self) -> &MemGpgVerify {
            &self.gpg
        }
    }

    fn world() -> World {
        let w = World { users: MemUsers::new(), ..World::default() };
        w.users.add_user(1, "one");
        w.users.add_user(2, "two");
        w
    }

    fn ssh(user: u64) -> NewSshKey {
        NewSshKey { user_id: user, key: Some(ED25519.into()), ..NewSshKey::default() }
    }

    fn messages(e: CreateError) -> Vec<String> {
        match e {
            CreateError::Invalid(e) => e.0.into_iter().map(|e| format!("{} {}", e.attr.name(), e.message)).collect(),
            other => panic!("{other:?}"),
        }
    }

    #[tokio::test]
    async fn ssh_duplicates_across_tables() {
        let w = world();
        let rules = KeyRules::default();
        let k = create_public_key(&w, ssh(1), &rules, 10).await.unwrap();
        assert!(k.verified());
        assert_eq!(k.title.as_deref(), Some("user@host"));
        assert_eq!(messages(create_public_key(&w, ssh(2), &rules, 10).await.unwrap_err()), ["key is already in use"]);
        // The owner may reuse an auth key for signing; another user may not.
        assert_eq!(messages(create_signing_key(&w, ssh(2), &rules, 10).await.unwrap_err()), ["key is already in use"]);
        create_signing_key(&w, ssh(1), &rules, 10).await.unwrap();
        assert_eq!(messages(create_signing_key(&w, ssh(1), &rules, 10).await.unwrap_err()), ["key is already in use"]);
    }

    #[tokio::test]
    async fn gpg_create() {
        let w = world();
        w.users.add_email(5, 1, "one@x.com", true);
        let key = |fp: u8| DecodedKey {
            raw_data: vec![fp; 10],
            fingerprint: vec![fp; 20],
            created_at: None,
            expiration_at: Some((99, 3600)),
            usage: KeyUsage { signing: true, ..KeyUsage::default() },
            revoked: false,
            compromised: false,
        };
        w.gpg.keys.lock().unwrap().insert(
            "ARMOR".into(),
            DecodedPublicKey {
                primary_key: Some(key(1)),
                subkeys: vec![key(2)],
                bad_subkeys: vec![],
                user_id_emails: vec!["One@x.com".into()],
            },
        );
        let (primary, subs) = create_gpg_key(&w, 1, "  ARMOR\n", "mine", true, 3).await.unwrap();
        assert_eq!(primary.expires_at, Some(99));
        assert_eq!(primary.emails[0].user_email_id, Some(5));
        assert_eq!(subs[0].primary_key_id, Some(primary.id));
        assert_eq!(
            messages(create_gpg_key(&w, 1, "ARMOR", "", true, 3).await.unwrap_err()),
            ["base The key was not added because one or more subkeys already exist: 0202020202020202"]
        );
        assert_eq!(messages(create_gpg_key(&w, 1, "junk", "", true, 3).await.unwrap_err()), ["base no PGP packets found"]);
    }
}
