//! In-memory [`KeysBackend`]: the domain's memory ports, the core token
//! table, a settable clock and a set of LDAP-managed users.

use std::collections::HashSet;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Mutex;

use gitvault_core::memory::MemTokens;
use gitvault_keys::memory::MemKeys;

use crate::policy::{KeyKind, TokenPolicy};
use crate::{KeysBackend, KeysConfig};

pub struct MemKeysBackend {
    pub authn: MemTokens,
    pub keys: MemKeys,
    pub config: KeysConfig,
    pub clock: AtomicI64,
    /// Users whose keys are synced from LDAP.
    pub ldap_managed: Mutex<HashSet<u64>>,
}

impl MemKeysBackend {
    pub fn new(config: KeysConfig, now: i64) -> Self {
        Self {
            authn: MemTokens::default(),
            keys: MemKeys::new(),
            config,
            clock: AtomicI64::new(now),
            ldap_managed: Mutex::new(HashSet::new()),
        }
    }

    pub fn set_now(&self, now: i64) {
        self.clock.store(now, Ordering::SeqCst);
    }
}

impl KeysBackend for MemKeysBackend {
    type Authn = MemTokens;
    type Ports = MemKeys;
    type Policy = TokenPolicy;

    fn authn(&self) -> &MemTokens {
        &self.authn
    }
    fn ports(&self) -> &MemKeys {
        &self.keys
    }
    fn policy(&self) -> &TokenPolicy {
        &TokenPolicy
    }
    fn config(&self) -> &KeysConfig {
        &self.config
    }
    fn now(&self) -> i64 {
        self.clock.load(Ordering::SeqCst)
    }
    fn managed_by_identity_provider(&self, user_id: u64, _kind: KeyKind) -> bool {
        self.ldap_managed.lock().expect("lock").contains(&user_id)
    }
}
