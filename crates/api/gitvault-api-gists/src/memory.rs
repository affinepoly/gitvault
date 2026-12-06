//! In-memory backend: the domain's in-memory service (ref writes through
//! `UpdateRefService` over `gitvault-core`'s in-memory adapters) and
//! `MemTokens` for authentication.

use gitvault_core::memory::MemTokens;
use gitvault_gists::memory::{mem_service, FixedClock, MemCredentials, MemGistGit, MemGistRefs, MemGistStore, MemService, MemUsers};

use crate::{GistsBackend, GistsConfig, Service};

pub struct MemGistsBackend {
    pub service: MemService,
    pub tokens: MemTokens,
    pub config: GistsConfig,
    pub enabled: bool,
}

impl MemGistsBackend {
    pub fn new(now: i64) -> Self {
        Self {
            service: mem_service(now),
            tokens: MemTokens::default(),
            config: GistsConfig {
                api_base: "https://api.gitvault.test".into(),
                docs_base: "https://docs.gitvault.test".into(),
                web_base: "https://gitvault.test".into(),
                avatars_base: "https://avatars.gitvault.test".into(),
                gist_base: "https://gist.gitvault.test".into(),
                gist_raw_base: "https://gist.gitvaultusercontent.test".into(),
            },
            enabled: true,
        }
    }
}

impl GistsBackend for MemGistsBackend {
    type Store = MemGistStore;
    type Git = MemGistGit;
    type Refs = MemGistRefs<MemGistStore>;
    type Users = MemUsers;
    type Creds = MemCredentials;
    type Clock = FixedClock;
    type Authn = MemTokens;

    fn gists(&self) -> &Service<Self> {
        &self.service
    }
    fn authn(&self) -> &MemTokens {
        &self.tokens
    }
    fn gists_config(&self) -> &GistsConfig {
        &self.config
    }
    fn gists_enabled(&self) -> bool {
        self.enabled
    }
}
