//! `gitvault-api-meta`: `/`, `/emojis`, `/rate_limit`, `/meta`, `/octocat`,
//! `/zen`, `/versions`, gitignore templates, licenses, codes of conduct.
//!
//! The platform state (rate-limit counters, versions) is the core
//! platform, so `/rate_limit` reports what the platform layer charges.
//!
//! `POST /markdown` and `POST /markdown/raw` render without a repository
//! context and without user or issue lookups: `@mentions` and `#123`
//! stay text, so a render reveals nothing about repositories or users the
//! caller may not see. The renderer caps nesting depth and the sanitizer
//! prefixes user `id` / `name` attributes with `user-content-`
//! (`lib/github/goomba.rb:233-235`); gitvault-api-meta tests both, and its
//! allow-list against legacy goomba's.

use std::hash::{BuildHasher, RandomState};
use std::sync::Arc;

use axum::Router;

use gitvault_api::platform::{Platform, VersionDefinition};
use gitvault_api::shared::request::Authed;
use gitvault_api::ApiConfig;
use gitvault_api_meta::{MarkdownLookups, MetaBackend, MetaSettings, NoLookups};

use crate::state::{Core, Full};

pub struct Stores {
    pub settings: MetaSettings,
}

impl Stores {
    pub fn new(core: &Arc<Core>) -> Self {
        Self { settings: MetaSettings { web_base: core.config.web_base.clone(), ..MetaSettings::default() } }
    }
}

impl MetaBackend for Full {
    fn api_config(&self) -> &ApiConfig {
        Full::api_config(self)
    }
    fn settings(&self) -> &MetaSettings {
        &self.people.meta.settings
    }
    fn platform(&self) -> &Platform {
        &self.core.platform
    }
    /// The core platform's `ApiVersions::default()` definitions.
    fn version_definitions(&self) -> Vec<VersionDefinition> {
        vec![
            VersionDefinition { name: "2022-11-28".into(), retirement_date: Some("2027-02-01".into()) },
            VersionDefinition { name: "2026-03-10".into(), retirement_date: None },
        ]
    }
    fn random_index(&self, n: usize) -> usize {
        (RandomState::new().hash_one(self.now()) as usize) % n.max(1)
    }
    /// No repository context (see the module docs).
    fn markdown_repository(&self, _authed: &Authed, _nwo: &str) -> Option<String> {
        None
    }
    /// No lookups (see the module docs).
    fn markdown_lookups(&self, _authed: &Authed) -> Box<dyn MarkdownLookups + '_> {
        Box::new(NoLookups)
    }
}

pub fn routes() -> Router<Arc<Full>> {
    gitvault_api_meta::routes::<Full>()
}
