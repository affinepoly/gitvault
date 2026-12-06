//! In-memory adapters for the ports.

use std::collections::HashMap;
use std::sync::Mutex;

use gitvault_core::StorageError;

use crate::blocklist::MemBlocklist;
use crate::gpg::GpgKey;
use crate::gpgverify::MemGpgVerify;
use crate::ports::{
    Account, AuthenticCommit, AuthenticCommits, GpgKeyStore, Page, PublicKeyStore, SigningKeyStore, UserDirectory,
    UserEmail,
};
use crate::public_key::{accessed_within_throttling_period, PublicKey, UnverifyReason};
use crate::service::KeyPorts;
use crate::signing::{NoSmime, SigningPorts};
use crate::signing_key::SigningKey;
use crate::UnixTime;

fn page<T: Clone>(rows: Vec<T>, offset: u64, limit: u64) -> Page<T> {
    let total = rows.len() as u64;
    Page { items: rows.into_iter().skip(offset as usize).take(limit as usize).collect(), total }
}

#[derive(Default)]
pub struct MemPublicKeys {
    rows: Mutex<Vec<PublicKey>>,
    next: Mutex<u64>,
}

impl MemPublicKeys {
    pub fn all(&self) -> Vec<PublicKey> {
        self.rows.lock().expect("lock").clone()
    }
}

impl PublicKeyStore for MemPublicKeys {
    async fn list_for_user(&self, user_id: u64, verified_only: bool, offset: u64, limit: u64) -> Result<Page<PublicKey>, StorageError> {
        let rows: Vec<PublicKey> = self
            .all()
            .into_iter()
            .filter(|k| k.user_id() == Some(user_id) && (!verified_only || k.verified()))
            .collect();
        Ok(page(rows, offset, limit))
    }

    async fn get_for_user(&self, user_id: u64, id: u64) -> Result<Option<PublicKey>, StorageError> {
        Ok(self.all().into_iter().find(|k| k.id == id && k.user_id() == Some(user_id)))
    }

    async fn find_by_fingerprint(&self, fp: &str) -> Result<Option<PublicKey>, StorageError> {
        Ok(self.all().into_iter().find(|k| k.fingerprint_sha256 == fp))
    }

    async fn insert(&self, mut key: PublicKey) -> Result<PublicKey, StorageError> {
        let mut rows = self.rows.lock().expect("lock");
        if rows.iter().any(|k| k.fingerprint_sha256 == key.fingerprint_sha256) {
            return Err(StorageError::Conflict { table: "public_keys" });
        }
        let mut next = self.next.lock().expect("lock");
        *next += 1;
        key.id = *next;
        rows.push(key.clone());
        Ok(key)
    }

    async fn delete(&self, id: u64) -> Result<bool, StorageError> {
        let mut rows = self.rows.lock().expect("lock");
        let before = rows.len();
        rows.retain(|k| k.id != id);
        Ok(rows.len() != before)
    }

    async fn record_access(&self, id: u64, at: UnixTime) -> Result<(), StorageError> {
        let mut rows = self.rows.lock().expect("lock");
        if let Some(k) = rows.iter_mut().find(|k| k.id == id) {
            if !accessed_within_throttling_period(k.accessed_at, at) {
                k.accessed_at = Some(at);
            }
        }
        Ok(())
    }

    async fn unverify(&self, id: u64, reason: UnverifyReason) -> Result<(), StorageError> {
        if let Some(k) = self.rows.lock().expect("lock").iter_mut().find(|k| k.id == id) {
            k.unverify(reason);
        }
        Ok(())
    }
}

#[derive(Default)]
pub struct MemSigningKeys {
    rows: Mutex<Vec<SigningKey>>,
    next: Mutex<u64>,
}

impl MemSigningKeys {
    pub fn all(&self) -> Vec<SigningKey> {
        self.rows.lock().expect("lock").clone()
    }
}

impl SigningKeyStore for MemSigningKeys {
    async fn list_for_user(&self, user_id: u64, offset: u64, limit: u64) -> Result<Page<SigningKey>, StorageError> {
        Ok(page(self.all().into_iter().filter(|k| k.user_id == user_id).collect(), offset, limit))
    }

    async fn get_for_user(&self, user_id: u64, id: u64) -> Result<Option<SigningKey>, StorageError> {
        Ok(self.all().into_iter().find(|k| k.id == id && k.user_id == user_id))
    }

    async fn find_by_fingerprint(&self, fp: &str) -> Result<Option<SigningKey>, StorageError> {
        Ok(self.all().into_iter().find(|k| k.fingerprint_sha256 == fp))
    }

    async fn insert(&self, mut key: SigningKey) -> Result<SigningKey, StorageError> {
        let mut rows = self.rows.lock().expect("lock");
        if rows.iter().any(|k| k.fingerprint_sha256 == key.fingerprint_sha256) {
            return Err(StorageError::Conflict { table: "git_signing_ssh_public_keys" });
        }
        let mut next = self.next.lock().expect("lock");
        *next += 1;
        key.id = *next;
        rows.push(key.clone());
        Ok(key)
    }

    async fn delete(&self, id: u64) -> Result<bool, StorageError> {
        let mut rows = self.rows.lock().expect("lock");
        let before = rows.len();
        rows.retain(|k| k.id != id);
        Ok(rows.len() != before)
    }
}

#[derive(Default)]
pub struct MemGpgKeys {
    rows: Mutex<Vec<GpgKey>>,
    next: Mutex<u64>,
}

impl MemGpgKeys {
    pub fn all(&self) -> Vec<GpgKey> {
        self.rows.lock().expect("lock").clone()
    }

    fn with_subkeys(&self, k: GpgKey) -> (GpgKey, Vec<GpgKey>) {
        let subs = self.all().into_iter().filter(|s| s.primary_key_id == Some(k.id)).collect();
        (k, subs)
    }
}

impl GpgKeyStore for MemGpgKeys {
    async fn list_primary_for_user(&self, user_id: u64, offset: u64, limit: u64) -> Result<Page<(GpgKey, Vec<GpgKey>)>, StorageError> {
        let rows: Vec<_> = self
            .all()
            .into_iter()
            .filter(|k| k.user_id == user_id && k.is_primary())
            .map(|k| self.with_subkeys(k))
            .collect();
        Ok(page(rows, offset, limit))
    }

    async fn get(&self, id: u64) -> Result<Option<(GpgKey, Vec<GpgKey>)>, StorageError> {
        Ok(self.all().into_iter().find(|k| k.id == id).map(|k| self.with_subkeys(k)))
    }

    async fn find_by_key_ids(&self, user_id: u64, key_ids: &[Vec<u8>]) -> Result<Vec<GpgKey>, StorageError> {
        Ok(self.all().into_iter().filter(|k| k.user_id == user_id && key_ids.contains(&k.key_id)).collect())
    }

    async fn has_public_key(&self, user_id: u64, public_key: &[u8]) -> Result<bool, StorageError> {
        Ok(self.all().iter().any(|k| k.user_id == user_id && k.public_key == public_key))
    }

    async fn insert(&self, mut primary: GpgKey, subkeys: Vec<GpgKey>) -> Result<(GpgKey, Vec<GpgKey>), StorageError> {
        let mut rows = self.rows.lock().expect("lock");
        let mut next = self.next.lock().expect("lock");
        let clash = |k: &GpgKey, rows: &[GpgKey]| rows.iter().any(|r| r.user_id == k.user_id && r.key_id == k.key_id);
        if clash(&primary, &rows) || subkeys.iter().any(|s| clash(s, &rows)) {
            return Err(StorageError::Conflict { table: "gpg_keys" });
        }
        *next += 1;
        primary.id = *next;
        rows.push(primary.clone());
        let mut out = Vec::new();
        for mut s in subkeys {
            *next += 1;
            s.id = *next;
            s.primary_key_id = Some(primary.id);
            rows.push(s.clone());
            out.push(s);
        }
        Ok((primary, out))
    }

    async fn delete(&self, id: u64) -> Result<bool, StorageError> {
        let mut rows = self.rows.lock().expect("lock");
        let before = rows.len();
        rows.retain(|k| k.id != id && k.primary_key_id != Some(id));
        Ok(rows.len() != before)
    }
}

/// Accounts and emails.
#[derive(Default)]
pub struct MemUsers {
    pub accounts: Mutex<HashMap<u64, Account>>,
    pub emails: Mutex<Vec<UserEmail>>,
    /// Login per user, for the legacy stealth email.
    pub logins: Mutex<HashMap<u64, String>>,
    pub stealth_host: String,
}

impl MemUsers {
    pub fn new() -> Self {
        Self { stealth_host: "users.noreply.gitvault.com".into(), ..Self::default() }
    }

    pub fn add_user(&self, id: u64, login: &str) {
        self.accounts.lock().expect("lock").insert(
            id,
            Account { id, is_user: true, is_bot: false, spammy: false, email_verified: true, has_email: true },
        );
        self.logins.lock().expect("lock").insert(id, login.into());
    }

    pub fn add_email(&self, id: u64, user_id: u64, email: &str, verified: bool) {
        self.emails.lock().expect("lock").push(UserEmail { id, user_id, email: email.into(), verified });
    }
}

impl UserDirectory for MemUsers {
    async fn account(&self, id: u64) -> Result<Option<Account>, StorageError> {
        Ok(self.accounts.lock().expect("lock").get(&id).cloned())
    }

    async fn emails(&self, user_id: u64) -> Result<Vec<UserEmail>, StorageError> {
        Ok(self.emails.lock().expect("lock").iter().filter(|e| e.user_id == user_id).cloned().collect())
    }

    async fn user_email(&self, id: u64) -> Result<Option<UserEmail>, StorageError> {
        Ok(self.emails.lock().expect("lock").iter().find(|e| e.id == id).cloned())
    }

    async fn find_by_emails(&self, _business: Option<u64>, emails: &[String]) -> Result<Vec<(String, Account)>, StorageError> {
        let rows = self.emails.lock().expect("lock").clone();
        let accounts = self.accounts.lock().expect("lock").clone();
        Ok(emails
            .iter()
            .filter_map(|e| {
                let row = rows.iter().find(|r| r.email.to_lowercase() == e.to_lowercase())?;
                Some((e.to_lowercase(), accounts.get(&row.user_id)?.clone()))
            })
            .collect())
    }

    async fn legacy_stealth_email(&self, user_id: u64) -> Result<String, StorageError> {
        let login = self.logins.lock().expect("lock").get(&user_id).cloned().unwrap_or_default();
        Ok(format!("{login}@{}", self.stealth_host))
    }

    async fn emu_email(&self, _user_id: u64, email: &str) -> Result<String, StorageError> {
        Ok(email.to_owned())
    }
}

#[derive(Default)]
pub struct MemAuthenticCommits {
    pub rows: Mutex<Vec<AuthenticCommit>>,
    pub families: Mutex<HashMap<u64, Vec<u64>>>,
}

impl AuthenticCommits for MemAuthenticCommits {
    async fn find(&self, network_ids: &[u64], oids: &[String]) -> Result<Vec<AuthenticCommit>, StorageError> {
        Ok(self
            .rows
            .lock()
            .expect("lock")
            .iter()
            .filter(|r| network_ids.contains(&r.network_id) && oids.contains(&r.oid))
            .cloned()
            .collect())
    }

    async fn family_ids(&self, network_id: u64) -> Option<Vec<u64>> {
        Some(self.families.lock().expect("lock").get(&network_id).cloned().unwrap_or_else(|| vec![network_id]))
    }

    async fn upsert(&self, new: Vec<AuthenticCommit>) -> Result<(), StorageError> {
        let mut rows = self.rows.lock().expect("lock");
        for n in new {
            rows.retain(|r| !(r.network_id == n.network_id && r.oid == n.oid));
            rows.push(n);
        }
        Ok(())
    }
}

/// Every port in memory.
#[derive(Default)]
pub struct MemKeys {
    pub public_keys: MemPublicKeys,
    pub signing_keys: MemSigningKeys,
    pub gpg_keys: MemGpgKeys,
    pub users: MemUsers,
    pub gpg: MemGpgVerify,
    pub commits: MemAuthenticCommits,
    pub blocklist: MemBlocklist,
}

impl MemKeys {
    pub fn new() -> Self {
        Self { users: MemUsers::new(), ..Self::default() }
    }
}

impl SigningPorts for MemKeys {
    type Users = MemUsers;
    type GpgKeys = MemGpgKeys;
    type SigningKeys = MemSigningKeys;
    type Gpg = MemGpgVerify;
    type Commits = MemAuthenticCommits;
    type Smime = NoSmime;

    fn users(&self) -> &MemUsers {
        &self.users
    }
    fn gpg_keys(&self) -> &MemGpgKeys {
        &self.gpg_keys
    }
    fn signing_keys(&self) -> &MemSigningKeys {
        &self.signing_keys
    }
    fn gpg(&self) -> &MemGpgVerify {
        &self.gpg
    }
    fn commits(&self) -> &MemAuthenticCommits {
        &self.commits
    }
    fn smime(&self) -> &NoSmime {
        &NoSmime
    }
}

impl KeyPorts for MemKeys {
    type PublicKeys = MemPublicKeys;
    type SigningKeys = MemSigningKeys;
    type GpgKeys = MemGpgKeys;
    type Users = MemUsers;
    type Blocklist = MemBlocklist;
    type Gpg = MemGpgVerify;

    fn public_keys(&self) -> &MemPublicKeys {
        &self.public_keys
    }
    fn signing_keys(&self) -> &MemSigningKeys {
        &self.signing_keys
    }
    fn gpg_keys(&self) -> &MemGpgKeys {
        &self.gpg_keys
    }
    fn users(&self) -> &MemUsers {
        &self.users
    }
    fn blocklist(&self) -> &MemBlocklist {
        &self.blocklist
    }
    fn gpg(&self) -> &MemGpgVerify {
        &self.gpg
    }
}
