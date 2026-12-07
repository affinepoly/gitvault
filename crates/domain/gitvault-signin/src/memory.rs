//! In-memory adapters: [`MemSignInStore`] (one mutex, so every method is
//! atomic), [`MemMailer`] (keeps messages for tests) and [`DirMailer`]
//! (development: one file per message in a directory).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;

use gitvault_core::StorageError;

use crate::limits::{Counter, Limit};
use crate::model::{Passkey, PendingSignIn, ResetToken, TwoFactorRecord, WebSession};
use crate::ports::{Mail, Mailer, SignInStore};

#[derive(Default)]
struct Tables {
    next_id: u64,
    passwords: HashMap<u64, String>,
    sessions: HashMap<u64, WebSession>,
    pending: HashMap<u64, PendingSignIn>,
    resets: HashMap<u64, (ResetToken, Option<u64>)>,
    two_factor: HashMap<u64, TwoFactorRecord>,
    /// user -> (hash, used_at)
    recovery: HashMap<u64, Vec<(String, Option<u64>)>>,
    passkeys: HashMap<u64, Passkey>,
    counters: HashMap<String, Counter>,
}

impl Tables {
    fn id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }
}

/// The sign-in store in memory.
#[derive(Default)]
pub struct MemSignInStore {
    t: Mutex<Tables>,
}

impl MemSignInStore {
    /// An empty store.
    ///
    /// # Returns
    /// The store.
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> Result<std::sync::MutexGuard<'_, Tables>, StorageError> {
        self.t.lock().map_err(|_| StorageError::Unavailable)
    }
}

impl SignInStore for MemSignInStore {
    async fn password_hash(&self, user: u64) -> Result<Option<String>, StorageError> {
        Ok(self.lock()?.passwords.get(&user).cloned())
    }

    async fn set_password_hash(&self, user: u64, hash: &str, _now: u64) -> Result<(), StorageError> {
        self.lock()?.passwords.insert(user, hash.to_owned());
        Ok(())
    }

    async fn insert_session(&self, mut session: WebSession) -> Result<WebSession, StorageError> {
        let mut t = self.lock()?;
        if t.sessions.values().any(|s| s.hashed_key == session.hashed_key) {
            return Err(StorageError::Conflict { table: "user_sessions" });
        }
        session.id = t.id();
        t.sessions.insert(session.id, session.clone());
        Ok(session)
    }

    async fn session_by_key(&self, hashed_key: &str) -> Result<Option<WebSession>, StorageError> {
        Ok(self.lock()?.sessions.values().find(|s| crate::secret::SecretToken::ct_eq(s.hashed_key.as_bytes(), hashed_key.as_bytes())).cloned())
    }

    async fn session(&self, id: u64) -> Result<Option<WebSession>, StorageError> {
        Ok(self.lock()?.sessions.get(&id).cloned())
    }

    async fn sessions_for_user(&self, user: u64) -> Result<Vec<WebSession>, StorageError> {
        let mut v: Vec<WebSession> = self.lock()?.sessions.values().filter(|s| s.user_id == user).cloned().collect();
        v.sort_by(|a, b| b.created_at.cmp(&a.created_at).then(b.id.cmp(&a.id)));
        Ok(v)
    }

    async fn touch_session(&self, id: u64, now: u64, ip: &str) -> Result<(), StorageError> {
        if let Some(s) = self.lock()?.sessions.get_mut(&id) {
            s.accessed_at = now;
            s.last_ip = ip.to_owned();
        }
        Ok(())
    }

    async fn rotate_session(&self, id: u64, new_hashed_key: &str, sudo_until: Option<u64>) -> Result<bool, StorageError> {
        let mut t = self.lock()?;
        match t.sessions.get_mut(&id) {
            Some(s) if s.revoked_at.is_none() => {
                s.hashed_key = new_hashed_key.to_owned();
                if sudo_until.is_some() {
                    s.sudo_until = sudo_until;
                }
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    async fn extend_sudo(&self, id: u64, sudo_until: u64) -> Result<(), StorageError> {
        if let Some(s) = self.lock()?.sessions.get_mut(&id).filter(|s| s.revoked_at.is_none()) {
            s.sudo_until = Some(sudo_until);
        }
        Ok(())
    }

    async fn revoke_session(&self, id: u64, now: u64) -> Result<bool, StorageError> {
        match self.lock()?.sessions.get_mut(&id) {
            Some(s) if s.revoked_at.is_none() => {
                s.revoked_at = Some(now);
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    async fn revoke_user_sessions(&self, user: u64, except: Option<u64>, now: u64) -> Result<u64, StorageError> {
        let mut n = 0;
        for s in self.lock()?.sessions.values_mut() {
            if s.user_id == user && s.revoked_at.is_none() && Some(s.id) != except {
                s.revoked_at = Some(now);
                n += 1;
            }
        }
        Ok(n)
    }

    async fn insert_pending(&self, mut pending: PendingSignIn) -> Result<PendingSignIn, StorageError> {
        let mut t = self.lock()?;
        pending.id = t.id();
        t.pending.insert(pending.id, pending.clone());
        Ok(pending)
    }

    async fn pending_by_handle(&self, hashed_handle: &str) -> Result<Option<PendingSignIn>, StorageError> {
        Ok(self.lock()?.pending.values().find(|p| p.hashed_handle == hashed_handle).cloned())
    }

    async fn fail_pending(&self, id: u64) -> Result<u32, StorageError> {
        Ok(self.lock()?.pending.get_mut(&id).map_or(0, |p| {
            p.failures += 1;
            p.failures
        }))
    }

    async fn take_pending(&self, id: u64) -> Result<bool, StorageError> {
        Ok(self.lock()?.pending.remove(&id).is_some())
    }

    async fn delete_pending_for_user(&self, user: u64) -> Result<(), StorageError> {
        self.lock()?.pending.retain(|_, p| p.user_id != user);
        Ok(())
    }

    async fn replace_reset_token(&self, mut token: ResetToken) -> Result<ResetToken, StorageError> {
        let mut t = self.lock()?;
        t.resets.retain(|_, (r, _)| r.user_id != token.user_id);
        token.id = t.id();
        t.resets.insert(token.id, (token.clone(), None));
        Ok(token)
    }

    async fn reset_token(&self, hashed_token: &str) -> Result<Option<ResetToken>, StorageError> {
        Ok(self.lock()?.resets.values().find(|(r, _)| r.hashed_token == hashed_token).map(|(r, _)| r.clone()))
    }

    async fn mark_reset_two_factor(&self, id: u64, now: u64) -> Result<(), StorageError> {
        if let Some((_, at)) = self.lock()?.resets.get_mut(&id) {
            *at = Some(now);
        }
        Ok(())
    }

    async fn reset_two_factor_at(&self, id: u64) -> Result<Option<u64>, StorageError> {
        Ok(self.lock()?.resets.get(&id).and_then(|(_, at)| *at))
    }

    async fn take_reset_token(&self, id: u64) -> Result<bool, StorageError> {
        Ok(self.lock()?.resets.remove(&id).is_some())
    }

    async fn delete_reset_tokens(&self, user: u64) -> Result<(), StorageError> {
        self.lock()?.resets.retain(|_, (r, _)| r.user_id != user);
        Ok(())
    }

    async fn two_factor(&self, user: u64) -> Result<Option<TwoFactorRecord>, StorageError> {
        Ok(self.lock()?.two_factor.get(&user).cloned())
    }

    async fn put_two_factor(&self, record: TwoFactorRecord) -> Result<(), StorageError> {
        self.lock()?.two_factor.insert(record.user_id, record);
        Ok(())
    }

    async fn delete_two_factor(&self, user: u64) -> Result<(), StorageError> {
        let mut t = self.lock()?;
        t.two_factor.remove(&user);
        t.recovery.remove(&user);
        Ok(())
    }

    async fn claim_totp_step(&self, user: u64, step: u64) -> Result<bool, StorageError> {
        let mut t = self.lock()?;
        let Some(r) = t.two_factor.get_mut(&user) else { return Ok(false) };
        if r.last_step.is_some_and(|last| step <= last) {
            return Ok(false);
        }
        r.last_step = Some(step);
        Ok(true)
    }

    async fn set_recovery_codes(&self, user: u64, hashes: &[String]) -> Result<(), StorageError> {
        self.lock()?.recovery.insert(user, hashes.iter().map(|h| (h.clone(), None)).collect());
        Ok(())
    }

    async fn consume_recovery_code(&self, user: u64, hash: &str, now: u64) -> Result<bool, StorageError> {
        let mut t = self.lock()?;
        let Some(codes) = t.recovery.get_mut(&user) else { return Ok(false) };
        match codes.iter_mut().find(|(h, used)| used.is_none() && crate::secret::SecretToken::ct_eq(h.as_bytes(), hash.as_bytes())) {
            Some((_, used)) => {
                *used = Some(now);
                Ok(true)
            }
            None => Ok(false),
        }
    }

    async fn recovery_codes_left(&self, user: u64) -> Result<u32, StorageError> {
        Ok(self.lock()?.recovery.get(&user).map_or(0, |c| c.iter().filter(|(_, u)| u.is_none()).count() as u32))
    }

    async fn passkeys(&self, user: u64) -> Result<Vec<Passkey>, StorageError> {
        let mut v: Vec<Passkey> = self.lock()?.passkeys.values().filter(|k| k.user_id == user).cloned().collect();
        v.sort_by_key(|k| k.id);
        Ok(v)
    }

    async fn insert_passkey(&self, mut key: Passkey) -> Result<Passkey, StorageError> {
        let mut t = self.lock()?;
        key.id = t.id();
        t.passkeys.insert(key.id, key.clone());
        Ok(key)
    }

    async fn delete_passkeys(&self, user: u64) -> Result<u64, StorageError> {
        let mut t = self.lock()?;
        let before = t.passkeys.len();
        t.passkeys.retain(|_, k| k.user_id != user);
        Ok((before - t.passkeys.len()) as u64)
    }

    async fn counter(&self, key: &str) -> Result<Counter, StorageError> {
        Ok(self.lock()?.counters.get(key).copied().unwrap_or_default())
    }

    async fn hit(&self, key: &str, limit: &Limit, now: u64) -> Result<Counter, StorageError> {
        let mut t = self.lock()?;
        let c = t.counters.get(key).copied().unwrap_or_default().hit(limit, now);
        t.counters.insert(key.to_owned(), c);
        Ok(c)
    }

    async fn clear_counter(&self, key: &str) -> Result<(), StorageError> {
        self.lock()?.counters.remove(key);
        Ok(())
    }
}

/// Keeps sent messages in memory (tests).
#[derive(Default)]
pub struct MemMailer {
    sent: Mutex<Vec<Mail>>,
}

impl MemMailer {
    /// The messages sent so far.
    ///
    /// # Returns
    /// A copy of the outbox.
    pub fn sent(&self) -> Vec<Mail> {
        self.sent.lock().map(|v| v.clone()).unwrap_or_default()
    }
}

impl Mailer for MemMailer {
    async fn send(&self, mail: Mail) -> Result<(), StorageError> {
        self.sent.lock().map_err(|_| StorageError::Unavailable)?.push(mail);
        Ok(())
    }
}

/// Development mail: writes each message to `<dir>/<unix-nanos>-<n>.eml`
/// (owner-only permissions) instead of sending it. Messages may hold
/// one-time links, so the directory must not be shared.
#[derive(Debug)]
pub struct DirMailer {
    dir: PathBuf,
    seq: std::sync::atomic::AtomicU64,
}

impl DirMailer {
    /// A mailer writing into `dir`, which is created when missing.
    ///
    /// # Parameters:
    /// - `dir`: the directory.
    ///
    /// # Returns
    /// The mailer.
    ///
    /// # Errors
    /// When the directory cannot be created.
    pub fn new(dir: impl Into<PathBuf>) -> std::io::Result<Self> {
        let dir = dir.into();
        std::fs::create_dir_all(&dir)?;
        Ok(Self { dir, seq: Default::default() })
    }
}

impl Mailer for DirMailer {
    async fn send(&self, mail: Mail) -> Result<(), StorageError> {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        let n = self.seq.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let path = self.dir.join(format!("{nanos}-{n}.eml"));
        let mut text = format!("To: {}\nSubject: {}\nX-Template: {}\n\n{}\n", mail.to, mail.subject, mail.template, mail.body);
        if let Some(html) = &mail.html {
            text.push_str("\n--- text/html ---\n");
            text.push_str(html);
        }
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)
            .map_err(|e| StorageError::Other(format!("development mail: {}", e.kind())))?;
        f.write_all(text.as_bytes()).map_err(|e| StorageError::Other(format!("development mail: {}", e.kind())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn totp_steps_are_claimed_once() {
        let s = MemSignInStore::new();
        s.put_two_factor(TwoFactorRecord { user_id: 1, otp_secret: vec![], enabled_at: Some(1), last_step: None }).await.unwrap();
        assert!(s.claim_totp_step(1, 10).await.unwrap());
        assert!(!s.claim_totp_step(1, 10).await.unwrap());
        assert!(!s.claim_totp_step(1, 9).await.unwrap());
        assert!(s.claim_totp_step(1, 11).await.unwrap());
    }

    #[tokio::test]
    async fn recovery_codes_are_single_use() {
        let s = MemSignInStore::new();
        s.set_recovery_codes(1, &["a".into(), "b".into()]).await.unwrap();
        assert!(s.consume_recovery_code(1, "a", 5).await.unwrap());
        assert!(!s.consume_recovery_code(1, "a", 6).await.unwrap());
        assert_eq!(s.recovery_codes_left(1).await.unwrap(), 1);
    }

    #[tokio::test]
    async fn newer_reset_tokens_replace_older_ones() {
        let s = MemSignInStore::new();
        let t = |h: &str| ResetToken { id: 0, user_id: 1, hashed_token: h.into(), created_at: 0, expires_at: 10 };
        s.replace_reset_token(t("one")).await.unwrap();
        s.replace_reset_token(t("two")).await.unwrap();
        assert!(s.reset_token("one").await.unwrap().is_none());
        let two = s.reset_token("two").await.unwrap().unwrap();
        assert!(s.take_reset_token(two.id).await.unwrap());
        assert!(!s.take_reset_token(two.id).await.unwrap());
    }

    #[tokio::test]
    async fn dir_mailer_writes_private_files() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("gv-mail-{}", std::process::id()));
        let m = DirMailer::new(&dir).unwrap();
        m.send(Mail { to: "a@example.test".into(), subject: "s".into(), body: "b".into(), html: None, template: "t" }).await.unwrap();
        let entry = std::fs::read_dir(&dir).unwrap().next().unwrap().unwrap();
        assert_eq!(entry.metadata().unwrap().permissions().mode() & 0o777, 0o600);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
