//! In-memory adapters.

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use gitvault_core::StorageError;

use crate::client::{ClientRef, OAuthClient};
use crate::model::{DeviceGrant, OAuthAccess, OAuthAuthorization, RefreshTokenRecord};
use crate::ports::{OAuthStore, RateLimits, Users};

#[derive(Default)]
struct Data {
    clients: BTreeMap<ClientRef, OAuthClient>,
    accesses: BTreeMap<u64, OAuthAccess>,
    authorizations: BTreeMap<u64, OAuthAuthorization>,
    refresh: BTreeMap<u64, RefreshTokenRecord>,
    devices: BTreeMap<u64, DeviceGrant>,
}

#[derive(Default)]
pub struct MemOAuthStore {
    ids: AtomicU64,
    data: Mutex<Data>,
}

impl MemOAuthStore {
    pub fn new() -> Self {
        Self { ids: AtomicU64::new(1000), data: Mutex::default() }
    }

    fn lock(&self) -> Result<std::sync::MutexGuard<'_, Data>, StorageError> {
        self.data.lock().map_err(|_| StorageError::Unavailable)
    }

    /// Every access (tests).
    pub fn all_accesses(&self) -> Vec<OAuthAccess> {
        self.data.lock().unwrap().accesses.values().cloned().collect()
    }
}

impl OAuthStore for MemOAuthStore {
    fn next_id(&self) -> u64 {
        self.ids.fetch_add(1, Ordering::SeqCst) + 1
    }

    fn client_by_client_id(&self, client_id: &str) -> Result<Option<OAuthClient>, StorageError> {
        Ok(self.lock()?.clients.values().find(|c| c.client_id.eq_ignore_ascii_case(client_id)).cloned())
    }

    fn client(&self, r: ClientRef) -> Result<Option<OAuthClient>, StorageError> {
        Ok(self.lock()?.clients.get(&r).cloned())
    }

    fn save_client(&self, client: OAuthClient) -> Result<(), StorageError> {
        let mut d = self.lock()?;
        if d.clients.values().any(|c| c.client != client.client && c.client_id.eq_ignore_ascii_case(&client.client_id)) {
            return Err(StorageError::Conflict { table: "oauth_applications" });
        }
        d.clients.insert(client.client, client);
        Ok(())
    }

    fn insert_access(&self, access: OAuthAccess) -> Result<(), StorageError> {
        self.lock()?.accesses.insert(access.id, access);
        Ok(())
    }

    fn access(&self, id: u64) -> Result<Option<OAuthAccess>, StorageError> {
        Ok(self.lock()?.accesses.get(&id).cloned())
    }

    fn update_access(&self, access: OAuthAccess) -> Result<(), StorageError> {
        let mut d = self.lock()?;
        if let Some(h) = &access.hashed_token {
            if d.accesses.values().any(|a| a.id != access.id && a.hashed_token.as_ref() == Some(h)) {
                return Err(StorageError::Conflict { table: "oauth_accesses" });
            }
        }
        d.accesses.insert(access.id, access);
        Ok(())
    }

    fn delete_access(&self, id: u64) -> Result<(), StorageError> {
        let mut d = self.lock()?;
        d.accesses.remove(&id);
        d.refresh.retain(|_, r| r.access_id != id);
        Ok(())
    }

    fn take_code(&self, client: ClientRef, code_hash: &str) -> Result<Option<OAuthAccess>, StorageError> {
        let mut d = self.lock()?;
        let found = d.accesses.values_mut().find(|a| {
            a.client == client
                && a.code_hash.as_deref().is_some_and(|h| gitvault_auth::ct_eq(h.as_bytes(), code_hash.as_bytes()))
        });
        Ok(found.map(|a| {
            a.code_hash = None;
            a.clone()
        }))
    }

    fn access_by_token_hash(&self, hashed: &str) -> Result<Option<OAuthAccess>, StorageError> {
        Ok(self.lock()?.accesses.values().find(|a| a.hashed_token.as_deref() == Some(hashed)).cloned())
    }

    fn accesses_for_authorization(&self, authorization_id: u64) -> Result<Vec<OAuthAccess>, StorageError> {
        Ok(self.lock()?.accesses.values().filter(|a| a.authorization_id == authorization_id).cloned().collect())
    }

    fn authorization_for(&self, user_id: u64, client: ClientRef) -> Result<Option<OAuthAuthorization>, StorageError> {
        Ok(self.lock()?.authorizations.values().find(|a| a.user_id == user_id && a.client == client).cloned())
    }

    fn authorization(&self, id: u64) -> Result<Option<OAuthAuthorization>, StorageError> {
        Ok(self.lock()?.authorizations.get(&id).cloned())
    }

    fn authorizations_for_user(&self, user_id: u64) -> Result<Vec<OAuthAuthorization>, StorageError> {
        Ok(self.lock()?.authorizations.values().filter(|a| a.user_id == user_id).cloned().collect())
    }

    fn save_authorization(&self, a: OAuthAuthorization) -> Result<(), StorageError> {
        self.lock()?.authorizations.insert(a.id, a);
        Ok(())
    }

    fn delete_authorization(&self, id: u64) -> Result<(), StorageError> {
        self.lock()?.authorizations.remove(&id);
        Ok(())
    }

    fn refresh_by_hash(&self, hashed: &str) -> Result<Option<RefreshTokenRecord>, StorageError> {
        Ok(self.lock()?.refresh.values().find(|r| r.hashed_token == hashed).cloned())
    }

    fn refresh_for_access(&self, access_id: u64) -> Result<Option<RefreshTokenRecord>, StorageError> {
        Ok(self.lock()?.refresh.values().find(|r| r.access_id == access_id).cloned())
    }

    fn put_refresh(&self, r: RefreshTokenRecord) -> Result<(), StorageError> {
        let mut d = self.lock()?;
        d.refresh.retain(|_, x| x.access_id != r.access_id);
        d.refresh.insert(r.id, r);
        Ok(())
    }

    fn rotate_refresh(&self, id: u64, expected: &str, new_hash: &str, new_expires_at: u64) -> Result<bool, StorageError> {
        let mut d = self.lock()?;
        match d.refresh.get_mut(&id) {
            Some(r) if r.hashed_token == expected => {
                r.hashed_token = new_hash.to_owned();
                r.expires_at = new_expires_at;
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    fn delete_refresh_for_access(&self, access_id: u64) -> Result<(), StorageError> {
        self.lock()?.refresh.retain(|_, r| r.access_id != access_id);
        Ok(())
    }

    fn insert_device_grant(&self, g: DeviceGrant) -> Result<(), StorageError> {
        let mut d = self.lock()?;
        if let Some(code) = &g.user_code {
            if d.devices.values().any(|x| x.user_code.as_deref().is_some_and(|c| c.eq_ignore_ascii_case(code))) {
                return Err(StorageError::Conflict { table: "device_authorization_grants" });
            }
        }
        d.devices.insert(g.id, g);
        Ok(())
    }

    fn device_grant_by_hash(&self, client: ClientRef, hashed: &str) -> Result<Option<DeviceGrant>, StorageError> {
        Ok(self.lock()?.devices.values().find(|g| g.client == client && g.hashed_device_code == hashed).cloned())
    }

    fn device_grant_by_user_code(&self, user_code: &str) -> Result<Option<DeviceGrant>, StorageError> {
        Ok(self
            .lock()?
            .devices
            .values()
            .find(|g| g.user_code.as_deref().is_some_and(|c| c.eq_ignore_ascii_case(user_code)))
            .cloned())
    }

    fn update_device_grant(&self, g: DeviceGrant) -> Result<(), StorageError> {
        self.lock()?.devices.insert(g.id, g);
        Ok(())
    }
}

/// In-memory limiters with expiry by the caller's clock.
#[derive(Default)]
pub struct MemRateLimits {
    /// key -> (value, expires_at)
    backoff: Mutex<HashMap<String, (u64, u64)>>,
    counters: Mutex<HashMap<String, (u64, u64)>>,
}

impl MemRateLimits {
    pub fn new() -> Self {
        Self::default()
    }
}

impl RateLimits for MemRateLimits {
    fn backoff_check(&self, key: &str, interval: u64, now: u64) -> (bool, u64) {
        let Ok(mut m) = self.backoff.lock() else { return (false, interval) };
        let current = m.get(key).filter(|(_, exp)| *exp > now).map_or(0, |(v, _)| *v);
        let new = current + interval;
        m.insert(key.to_owned(), (new, now + new));
        (current != 0, new)
    }

    fn increment(&self, key: &str, max: u64, ttl: u64, now: u64) -> bool {
        let Ok(mut m) = self.counters.lock() else { return false };
        let e = m.entry(key.to_owned()).or_insert((0, now + ttl));
        if e.1 <= now {
            *e = (0, now + ttl);
        }
        e.0 += 1;
        e.0 > max
    }

    fn at_limit(&self, key: &str, max: u64, now: u64) -> bool {
        let Ok(m) = self.counters.lock() else { return false };
        m.get(key).is_some_and(|(n, exp)| *exp > now && *n >= max)
    }

    fn clear(&self, key: &str) {
        if let Ok(mut m) = self.counters.lock() {
            m.remove(key);
        }
    }
}

/// In-memory users: logins, and the set of users who may not use OAuth.
#[derive(Default)]
pub struct MemUsers {
    pub logins: Mutex<HashMap<u64, String>>,
    pub blocked: Mutex<Vec<u64>>,
}

impl MemUsers {
    pub fn with(users: &[(u64, &str)]) -> Self {
        let m = Self::default();
        m.logins.lock().unwrap().extend(users.iter().map(|(i, l)| (*i, l.to_string())));
        m
    }
}

impl Users for MemUsers {
    fn login(&self, user_id: u64) -> Option<String> {
        self.logins.lock().ok()?.get(&user_id).cloned()
    }

    fn can_authenticate_via_oauth(&self, user_id: u64) -> bool {
        self.blocked.lock().map(|b| !b.contains(&user_id)).unwrap_or(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backoff_follows_legacy() {
        let l = MemRateLimits::new();
        assert_eq!(l.backoff_check("k", 5, 100), (false, 5));
        assert_eq!(l.backoff_check("k", 5, 102), (true, 10));
        assert_eq!(l.backoff_check("k", 5, 111), (true, 15));
        // Expired after 15 seconds of quiet.
        assert_eq!(l.backoff_check("k", 5, 127), (false, 5));
    }

    #[test]
    fn counters() {
        let l = MemRateLimits::new();
        for _ in 0..10 {
            assert!(!l.increment("a", 10, 3600, 0));
        }
        assert!(l.at_limit("a", 10, 0));
        assert!(l.increment("a", 10, 3600, 0));
        l.clear("a");
        assert!(!l.at_limit("a", 10, 0));
    }
}
