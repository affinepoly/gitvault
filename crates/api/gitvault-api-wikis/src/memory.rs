//! A test backend.

use std::sync::atomic::{AtomicI64, Ordering};

use gitvault_api::ApiConfig;
use gitvault_wikis::memory::MemWikiStore;

use crate::hmac::KeyedRequestHmac;
use crate::WikisBackend;

pub struct MemWikis {
    pub store: MemWikiStore,
    pub hmac: KeyedRequestHmac,
    pub config: ApiConfig,
    pub clock: AtomicI64,
}

impl MemWikis {
    pub fn new(keys: &[&str]) -> Self {
        Self {
            store: MemWikiStore::new(1_000_000),
            hmac: KeyedRequestHmac { keys: keys.iter().map(|k| k.to_string()).collect() },
            config: ApiConfig { api_base: "https://api.test".into(), docs_base: "https://docs.test".into() },
            clock: AtomicI64::new(1_700_000_000),
        }
    }
}

impl WikisBackend for MemWikis {
    type Store = MemWikiStore;
    type Hmac = KeyedRequestHmac;

    fn store(&self) -> &MemWikiStore {
        &self.store
    }
    fn hmac(&self) -> &KeyedRequestHmac {
        &self.hmac
    }
    fn config(&self) -> &ApiConfig {
        &self.config
    }
    fn now(&self) -> i64 {
        self.clock.load(Ordering::SeqCst)
    }
}
