//! `gitvault-api-protection`: classic branch protection and rulesets.
//!
//! Its stores are also `Full`'s core `ProtectionStore` and `RulesetStore`
//! (see `state.rs`), so `UpdateRefService` enforces what this API writes on
//! every ref write path. Only `routes()` is merged; the branch protection
//! suffixes are dispatched from `crate::routes::branch_splat` with
//! `dispatch_branch_suffix`.

use gitvault_api::stores::AnyOrgs;
use std::future::Future;
use std::sync::Arc;

use axum::Router;

use gitvault_api_protection::memory::{MemActors, MemPolicy, MemRuleSuites};
use gitvault_api_protection::ruleset::{RulesetRecord, RulesetSource};
use gitvault_api_protection::{ProtectionBackend, ProtectionSettings, RulesetWriter};
use gitvault_core::ids::RepoId;
use gitvault_core::ports::RulesetStore;
use gitvault_core::rulesets::{RepositoryRulesets, Target};
use gitvault_core::StorageError;
use gitvault_repos::model::AccountKind;
use gitvault_repos::store::RepoStore;

use crate::state::{Core, Full};
use crate::stores::{AnyProtections, AnyRulesets};

pub struct Stores {
    pub protections: AnyProtections,
    pub rulesets: LinkedRulesets,
    pub actors: MemActors,
    pub policy: MemPolicy,
    pub suites: MemRuleSuites,
    pub settings: ProtectionSettings,
}

impl Stores {
    pub fn new(core: &Arc<Core>) -> Self {
        Self {
            protections: AnyProtections::default(),
            rulesets: LinkedRulesets {
                inner: AnyRulesets::default(),
                core: core.clone(),
            },
            actors: MemActors::default(),
            policy: MemPolicy::default(),
            suites: MemRuleSuites::default(),
            settings: ProtectionSettings {
                web_base: core.config.web_base.clone(),
                avatars_base: core.config.avatars_base.clone(),
                ..ProtectionSettings::default()
            },
        }
    }
}

/// The protection API's ruleset store, which as the core `RulesetStore`
/// needs each repository's organization, name and default branch: they are
/// read from the repository store on every lookup, so repositories created
/// or renamed later are seen as they are now.
pub struct LinkedRulesets {
    pub inner: AnyRulesets,
    core: Arc<Core>,
}

impl RulesetWriter for LinkedRulesets {
    fn list(
        &self,
        source: RulesetSource,
    ) -> impl Future<Output = Result<Vec<RulesetRecord>, StorageError>> + Send + '_ {
        self.inner.list(source)
    }
    fn save(
        &self,
        rec: RulesetRecord,
    ) -> impl Future<Output = Result<RulesetRecord, StorageError>> + Send + '_ {
        self.inner.save(rec)
    }
    fn delete(
        &self,
        source: RulesetSource,
        id: u64,
    ) -> impl Future<Output = Result<bool, StorageError>> + Send + '_ {
        self.inner.delete(source, id)
    }
}

impl RulesetStore for LinkedRulesets {
    async fn rulesets(&self, repo: RepoId) -> Result<RepositoryRulesets, StorageError> {
        let row = match self.core.repos.get(repo).await {
            Ok(r) => r,
            // An unreadable repository row must not read as "no rulesets".
            Err(e) => return Err(StorageError::Other(format!("repository store: {e:?}"))),
        };
        let org = row.as_ref().and_then(|r| (r.owner_kind == AccountKind::Organization).then_some(r.owner_id));
        let name = row.as_ref().map(|r| r.name.clone()).unwrap_or_default();
        let rulesets = self
            .inner
            .candidates(repo, org)
            .await?
            .iter()
            .filter(|r| match r.source {
                RulesetSource::Repository(_) => true,
                RulesetSource::Organization(_) => r.applies_to_repo(repo, &name),
            })
            .map(RulesetRecord::to_core)
            .filter(|r| matches!(r.target, Target::Branch | Target::Tag))
            .collect();
        Ok(RepositoryRulesets { default_branch: row.map(|r| r.default_branch), rulesets })
    }
}

impl ProtectionBackend for Full {
    type Api = Full;
    type Orgs = AnyOrgs;
    type Protections = AnyProtections;
    type Rulesets = LinkedRulesets;
    type Actors = MemActors;
    type Policy = MemPolicy;
    type Suites = MemRuleSuites;

    fn api(&self) -> &Full {
        self
    }
    fn orgs(&self) -> &AnyOrgs {
        &self.core.orgs
    }
    fn protections(&self) -> &AnyProtections {
        &self.protection.protections
    }
    fn rulesets(&self) -> &LinkedRulesets {
        &self.protection.rulesets
    }
    fn actors(&self) -> &MemActors {
        &self.protection.actors
    }
    fn policy(&self) -> &MemPolicy {
        &self.protection.policy
    }
    fn suites(&self) -> &MemRuleSuites {
        &self.protection.suites
    }
    fn settings(&self) -> &ProtectionSettings {
        &self.protection.settings
    }
    fn now(&self) -> i64 {
        Full::now(self)
    }
}

/// The ruleset routes. The branch protection routes are dispatched by
/// `crate::routes` (see the module docs).
pub fn routes() -> Router<Arc<Full>> {
    gitvault_api_protection::routes::<Full>()
}
