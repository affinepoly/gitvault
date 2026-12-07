//! `gitvault-api-pages`: the Pages site (get, create, update, delete) and
//! its builds (list, latest, one, request).
//!
//! Authorization is the core Pages actions (`ReadPages`, `WritePages`,
//! `AdminPages`; `repos_access.rb:450-475`, `roles.rb:728-756`): never
//! public, and credentials need `pages` (plus `administration: write` for
//! the admin routes).
//!
//! - Sites, builds and deployment records are in memory, or in MySQL
//!   ([`crate::stores::AnyPagesStore`]); the facts come
//!   from the core repository and account rows ([`PagesRepoFacts`] for
//!   [`Full`]).
//! - The site's branch and files are read from the core git adapter
//!   ([`GitPagesFiles`]).
//! - A CNAME change is one commit written by `gitvault_git_write` and moved
//!   through the core `UpdateRefService` ([`CnameCommitter`] for [`Full`]),
//!   so protections, rulesets and the `WriteRef` check apply (a credential
//!   without `contents: write` cannot commit it: stricter than legacy, whose
//!   `append_commit` does not authorize; the commit is not signed).
//! - A build request queues a build ([`QueueingBuilder`]); pushes to the
//!   source branch queue one through the outbox. The build worker records
//!   the build when it starts, builds the site from git and activates it
//!   (`super::pages_engine`, `gitvault_pages::engine`).
//! - Plans are not modelled: `plan_supports_pages?` is the free plan's
//!   (public repositories only) and private Pages are never available.
//!
//! Held back (404, see [`routes`]):
//! - `GET /repositories/{id}/pages/health`: the DNS health check has no
//!   adapter (the `pages_health_check` flag is off, as when legacy disables
//!   it).
//! - creating a deployment (`POST .../pages/deployment(s)`): it needs the
//!   Actions OIDC validation, and a fake check would let anyone with
//!   `pages: write` claim a deployment ([`NoActions`] refuses). The status
//!   and cancel routes are served: they read and write the statuses the
//!   build worker records ([`EngineDeployer`]).

use std::sync::Arc;

use axum::Router;
use serde_json::Value;

use gitvault_api::Backend;
use gitvault_api_contents::ContentsBackend;
use gitvault_api_pages::PagesBackend;
use gitvault_core::auth::Principal;
use gitvault_core::error::{GitError, ServiceError, StorageError};
use gitvault_core::ids::RepoId;
use gitvault_core::memory::FailClosedStatusChecks;
use gitvault_core::refs::{RefName, UpdateRef};
use gitvault_core::service::UpdateRefService;
use gitvault_git::objects::ObjectReader;
use gitvault_git_write::{Ident, NewCommit, ObjectWriter, TreeChange};
use gitvault_pages::domain_name::SimpleDomainNames;
use gitvault_pages::files::GitPagesFiles;
use gitvault_pages::health::HealthOutcome;
use gitvault_pages::engine::consumer::QueueingBuilder;
use gitvault_pages::engine::statuses::EngineDeployer;
use gitvault_pages::memory::{MemCertificates, MemProtectedDomains};
use sqlx::MySqlPool;

use crate::stores::{AnyBuildQueue, AnyDeploymentStatuses, AnyPagesStore};
use gitvault_pages::policy::RepoPagesFacts;
use gitvault_pages::ports::*;
use gitvault_pages::settings::{PagesFlags, PagesSettings};
use gitvault_pages::url::UrlFacts;
use gitvault_repos::model::{AccountKind, Visibility};
use gitvault_repos::store::{AccountLookup, RepoStore};

use super::pages_engine::EngineStores;
use crate::state::{Core, Full, Git};

pub struct Stores {
    pub store: Arc<AnyPagesStore>,
    pub certificates: MemCertificates,
    pub domains: MemProtectedDomains,
    pub names: SimpleDomainNames,
    pub files: GitPagesFiles<Git>,
    pub settings: PagesSettings,
    /// The build engine (queue, statuses, site store, settings).
    pub engine: EngineStores,
}

impl Stores {
    pub fn new(core: &Arc<Core>) -> Self {
        let store = Arc::new(AnyPagesStore::default());
        let settings = PagesSettings {
            help_url: core.config.docs_base.clone(),
            developer_help_url: core.config.docs_base.clone(),
            ..PagesSettings::default()
        };
        Self {
            store,
            certificates: MemCertificates::default(),
            domains: MemProtectedDomains::default(),
            // A few multi-label public suffixes; others parse as one label.
            names: SimpleDomainNames::with_suffixes(&["co.uk", "org.uk", "ac.uk", "com.au", "co.jp", "co.nz", "com.br"]),
            files: GitPagesFiles { objects: Git::new(core.git.locator().clone()) },
            settings,
            engine: EngineStores::default(),
        }
    }

    /// Sites, builds, deployments, the build queue and deployment
    /// statuses in MySQL (`store-mysql::pages`); the rest as [`Stores::new`].
    ///
    /// # Parameters:
    /// - `core`: the core state.
    /// - `pool`: the database.
    ///
    /// # Returns
    /// The stores.
    pub fn mysql(core: &Arc<Core>, pool: &MySqlPool) -> Self {
        let mut s = Self::new(core);
        s.store = Arc::new(AnyPagesStore::Mysql(gitvault_store_mysql::pages::MysqlPagesStore::new(pool.clone())));
        s.engine = EngineStores::with_pool(s.engine.settings.clone(), Some(pool));
        s
    }
}

/// The served subset: site CRUD, builds, deployment status and cancel.
/// Health and deployment creation are held back (see the module docs) and
/// answer 404 as unknown routes.
pub fn routes() -> Router<Arc<Full>> {
    gitvault_api_pages::site_routes::<Full>().merge(gitvault_api_pages::deployment_status_routes::<Full>())
}

// ------------------------------------------------------------- facts

fn storage(e: gitvault_repos::store::StoreError) -> StorageError {
    match e {
        gitvault_repos::store::StoreError::Unavailable(_) => StorageError::Unavailable,
        other => StorageError::Other(format!("{other:?}")),
    }
}

impl PagesRepoFacts for Full {
    async fn facts(&self, repo: RepoId) -> Result<Option<RepoPagesFacts>, StorageError> {
        let repos = &self.core.repos;
        let Some(row) = repos.get(repo).await.map_err(storage)?.filter(|r| r.active) else { return Ok(None) };
        let Some(owner) = self.core.accounts.by_id(row.owner_id) else { return Ok(None) };
        let s = &self.repo.pages.settings;
        let login = owner.login.to_lowercase();
        let new_name = format!("{login}.{}", s.host_name_v2);
        let old_name = format!("{login}.{}", s.host_name_v1);
        let name = row.name.to_lowercase();
        // `async_is_user_pages_repo?` (repository/pages_dependency.rb:76).
        let primary = name == new_name
            || (name == old_name && repos.find_by_name(owner.id, &new_name).await.map_err(storage)?.is_none());
        // `async_inherited_cname`: the cname of the owner's user pages site.
        let mut inherited_cname = None;
        if !primary {
            for candidate in [&new_name, &old_name] {
                if let Some(user_site) = repos.find_by_name(owner.id, candidate).await.map_err(storage)? {
                    inherited_cname = self.repo.pages.store.page_for_repo(user_site.id).await?.and_then(|p| p.cname);
                    break;
                }
            }
        }
        // For `cname_owner` (`Page::CName#validate_uniqueness`).
        self.repo.pages.store.set_owner(repo, owner.id);
        let public = row.visibility == Visibility::Public;
        Ok(Some(RepoPagesFacts {
            owner_id: owner.id,
            owner_is_org: owner.kind == AccountKind::Organization,
            owner_spammy: false,
            public,
            default_branch: row.default_branch.clone(),
            primary,
            enterprise_managed: false,
            // The free plan: Pages for public repositories only.
            plan_supports_pages: public,
            plan_supports_private_pages: false,
            // `members_can_create_*_pages` default to true; organization
            // Pages policies are not modelled.
            org_members_can_create_public_pages: true,
            org_members_can_create_private_pages: true,
            can_have_public_pages: true,
            can_have_private_pages: false,
            url: UrlFacts {
                owner_login: owner.login.clone(),
                repo_name: row.name.clone(),
                primary,
                owner_pages_host_name: s.host_name_v2.clone(),
                inherited_cname,
                repo_created_at: row.created_at,
                owner_created_at: owner.created_at.unwrap_or(0),
            },
            flags: PagesFlags::default(),
        }))
    }
}

// ------------------------------------------------------------- CNAME commits

impl CnameCommitter for Full {
    /// `heads.read(pages_branch).append_commit({message:, author: committer}, committer)`
    /// (`page.rb:827`): one commit on the branch tip, as the current user,
    /// moved through `UpdateRefService`. A missing branch fails, as
    /// `append_commit` on `nil` does in legacy.
    async fn commit(
        &self,
        principal: &Principal,
        repo: RepoId,
        branch: &str,
        path: &str,
        content: Option<&str>,
        message: &str,
    ) -> Result<(), CnameCommitError> {
        let failed = |e: GitError| CnameCommitError::Failed(format!("{e:?}"));
        let git = &self.core.git;
        let tip = git
            .resolve(repo, &format!("refs/heads/{branch}"))
            .await
            .map_err(failed)?
            .ok_or_else(|| CnameCommitError::Failed("no pages branch".into()))?;
        let base = git
            .read_commit(repo, &tip)
            .await
            .map_err(failed)?
            .found()
            .ok_or_else(|| CnameCommitError::Failed("tip is not a commit".into()))?
            .tree;
        let change = match content {
            Some(c) => TreeChange::Content { path: path.to_owned(), mode: "100644".into(), data: c.as_bytes().to_vec() },
            None => TreeChange::Delete { path: path.to_owned() },
        };
        let writer = &self.repo.contents.writer;
        let tree = writer.write_tree(repo, Some(&base), std::slice::from_ref(&change)).await.map_err(failed)?;
        let who = ContentsBackend::git_author(self, principal);
        let ident = Ident { name: who.name, email: who.email, time: Full::now(self), tz: "+0000".into() };
        let commit = NewCommit {
            tree,
            parents: vec![tip.clone()],
            author: ident.clone(),
            committer: ident,
            message: message.to_owned(),
            signature: None,
        };
        let new = writer.write_commit(repo, &commit).await.map_err(failed)?;
        let name = RefName::new(&format!("refs/heads/{branch}")).map_err(|e| CnameCommitError::Failed(format!("{e:?}")))?;
        let cmd = UpdateRef::new(repo, name, tip, new).map_err(|e| CnameCommitError::Failed(format!("{e:?}")))?;
        let service = UpdateRefService {
            refs: self.refs(),
            tx: self.tx(),
            reconcile: self.reconcile(),
            authz: self.authz(),
            protections: self.protections(),
            hooks: self.hooks(),
            rulesets: self.rulesets(),
            status_checks: &FailClosedStatusChecks,
        };
        match service.update_ref(principal, cmd).await {
            Ok(_) => Ok(()),
            // `Git::Ref::ProtectedBranchUpdateError`, `RepositoryRuleViolationError`.
            Err(ServiceError::Rejected(
                gitvault_core::error::Rejection::ProtectedBranch { .. }
                | gitvault_core::error::Rejection::RulesetViolation { .. },
            )) => Err(CnameCommitError::Protected),
            Err(e) => Err(CnameCommitError::Failed(format!("{e:?}"))),
        }
    }
}

// ------------------------------------------------------------- refused ports

/// No DNS health checker: every check fails (its route is not mounted).
pub struct NoHealth;

impl HealthChecker for NoHealth {
    async fn check(&self, _page_id: u64, _cname: &str) -> Result<HealthOutcome, StorageError> {
        Err(StorageError::Unavailable)
    }
}

/// No Actions bridge: OIDC tokens never validate and artifacts are unknown.
pub struct NoActions;

impl ActionsBridge for NoActions {
    async fn validate_oidc(&self, _token: Option<&str>, _repo: RepoId) -> Result<OidcClaims, String> {
        Err("unavailable OIDC validation".into())
    }
    async fn artifact(&self, _repo: RepoId, _artifact_id: &str) -> Option<bool> {
        None
    }
    async fn environment_has_gates(&self, _repo: RepoId, _node: Option<&str>) -> Result<bool, EnvironmentError> {
        Err(EnvironmentError::Missing)
    }
    async fn pull_request_target(&self, _repo: RepoId, _run_id: &str) -> Option<(String, String)> {
        None
    }
}

// ------------------------------------------------------------- backend

impl PagesBackend for Full {
    type Api = Full;
    type Facts = Full;
    type Store = AnyPagesStore;
    type Certs = MemCertificates;
    type Domains = MemProtectedDomains;
    type Names = SimpleDomainNames;
    type Files = GitPagesFiles<Git>;
    type Cname = Full;
    type Builder = QueueingBuilder<Arc<AnyBuildQueue>>;
    type Health = NoHealth;
    type Deployer = EngineDeployer<Arc<AnyDeploymentStatuses>>;
    type Actions = NoActions;

    fn api(&self) -> &Full {
        self
    }
    fn facts(&self) -> &Full {
        self
    }
    fn store(&self) -> &AnyPagesStore {
        &self.repo.pages.store
    }
    fn certificates(&self) -> &MemCertificates {
        &self.repo.pages.certificates
    }
    fn domains(&self) -> &MemProtectedDomains {
        &self.repo.pages.domains
    }
    fn names(&self) -> &SimpleDomainNames {
        &self.repo.pages.names
    }
    fn files(&self) -> &GitPagesFiles<Git> {
        &self.repo.pages.files
    }
    fn cname_committer(&self) -> &Full {
        self
    }
    fn builder(&self) -> &QueueingBuilder<Arc<AnyBuildQueue>> {
        &self.repo.pages.engine.builder
    }
    fn health(&self) -> &NoHealth {
        &NoHealth
    }
    fn deployer(&self) -> &EngineDeployer<Arc<AnyDeploymentStatuses>> {
        &self.repo.pages.engine.deployer
    }
    fn actions(&self) -> &NoActions {
        &NoActions
    }
    fn settings(&self) -> &PagesSettings {
        &self.repo.pages.settings
    }
    fn now(&self) -> i64 {
        Full::now(self)
    }
    /// `user_hash(build.pusher)`.
    fn user_json(&self, user_id: u64) -> Value {
        crate::mount::people::simple_user_json(self, user_id)
    }
}
