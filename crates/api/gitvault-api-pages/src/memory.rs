//! A test backend over the in-memory adapters of `gitvault_pages::memory`.

use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;

use gitvault_pages::domain_name::SimpleDomainNames;
use gitvault_pages::memory::*;
use gitvault_pages::settings::PagesSettings;

use crate::PagesBackend;

/// Every port in memory, around an API backend `A`.
pub struct MemPages<A> {
    pub api: A,
    pub facts: MemRepoFacts,
    pub store: Arc<MemPagesStore>,
    pub certificates: MemCertificates,
    pub domains: MemProtectedDomains,
    pub names: SimpleDomainNames,
    pub files: Arc<MemPagesFiles>,
    pub cname: MemCnameCommitter,
    pub builder: MemPagesBuilder,
    pub health: MemHealth,
    pub deployer: MemDeployer,
    pub actions: MemActions,
    pub settings: PagesSettings,
    pub clock: AtomicI64,
}

impl<A> MemPages<A> {
    pub fn new(api: A) -> Self {
        let store = Arc::new(MemPagesStore::default());
        let files = Arc::new(MemPagesFiles::default());
        *store.now.lock().unwrap() = 1_700_000_000;
        Self {
            api,
            facts: MemRepoFacts::default(),
            builder: MemPagesBuilder::new(store.clone()),
            cname: MemCnameCommitter::new(files.clone()),
            store,
            files,
            certificates: MemCertificates::default(),
            domains: MemProtectedDomains::default(),
            names: SimpleDomainNames::with_suffixes(&["co.uk"]),
            health: MemHealth::default(),
            deployer: MemDeployer::default(),
            actions: MemActions::default(),
            settings: PagesSettings::default(),
            clock: AtomicI64::new(1_700_000_000),
        }
    }
}

impl<A: gitvault_api::Backend> PagesBackend for MemPages<A> {
    type Api = A;
    type Facts = MemRepoFacts;
    type Store = MemPagesStore;
    type Certs = MemCertificates;
    type Domains = MemProtectedDomains;
    type Names = SimpleDomainNames;
    type Files = MemPagesFiles;
    type Cname = MemCnameCommitter;
    type Builder = MemPagesBuilder;
    type Health = MemHealth;
    type Deployer = MemDeployer;
    type Actions = MemActions;

    fn api(&self) -> &A {
        &self.api
    }
    fn facts(&self) -> &MemRepoFacts {
        &self.facts
    }
    fn store(&self) -> &MemPagesStore {
        &self.store
    }
    fn certificates(&self) -> &MemCertificates {
        &self.certificates
    }
    fn domains(&self) -> &MemProtectedDomains {
        &self.domains
    }
    fn names(&self) -> &SimpleDomainNames {
        &self.names
    }
    fn files(&self) -> &MemPagesFiles {
        &self.files
    }
    fn cname_committer(&self) -> &MemCnameCommitter {
        &self.cname
    }
    fn builder(&self) -> &MemPagesBuilder {
        &self.builder
    }
    fn health(&self) -> &MemHealth {
        &self.health
    }
    fn deployer(&self) -> &MemDeployer {
        &self.deployer
    }
    fn actions(&self) -> &MemActions {
        &self.actions
    }
    fn settings(&self) -> &PagesSettings {
        &self.settings
    }
    fn now(&self) -> i64 {
        self.clock.load(Ordering::SeqCst)
    }
}
