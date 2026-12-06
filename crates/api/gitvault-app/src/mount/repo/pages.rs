//! `gitvault-api-pages`: the Pages site (get, create, update, delete) and
//! its builds (list, latest, one, request).
//!
//! Authorization is the core Pages actions (`ReadPages`, `WritePages`,
//! `AdminPages`; `repos_access.rb:450-475`, `roles.rb:728-756`): never
//! public, and credentials need `pages` (plus `administration: write` for
//! the admin routes).
//!
//! - Sites and builds live in memory ([`MemPagesStore`]); the facts come
//!   from the core repository and account rows ([`PagesRepoFacts`] for
//!   [`Full`]).
//! - The site's branch and files are read from the core git adapter
//!   ([`GitPagesFiles`]).
//! - A CNAME change is one commit written by `gitvault_git_write` and moved
//!   through the core `UpdateRefService` ([`CnameCommitter`] for [`Full`]),
//!   so protections, rulesets and the `WriteRef` check apply (a credential
//!   without `contents: write` cannot commit it: stricter than legacy, whose
//!   `append_commit` does not authorize; the commit is not signed).
//! - A build request records a building [`PageBuild`] ([`RecordingBuilder`]),
//!   as `rebuild_pages` tracks one before queuing the job. Nothing builds or
//!   publishes a site: the builds stay `building`.
//! - Plans are not modelled: `plan_supports_pages?` is the free plan's
//!   (public repositories only) and private Pages are never available.
//!
//! Held back (404, see [`routes`]):
//! - `GET /repositories/{id}/pages/health`: the DNS health check has no
//!   adapter (the `pages_health_check` flag is off, as when legacy disables
//!   it).
//! - the deployment routes (`POST .../pages/deployment(s)`, deployment
//!   status, cancel): the deployer and the Actions OIDC validation have only
//!   in-memory fakes, and a fake OIDC check would let anyone with
//!   `pages: write` claim a deployment. The ports here refuse ([`NoDeployer`],
//!   [`NoActions`], [`NoHealth`]).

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
use gitvault_pages::build::PageBuild;
use gitvault_pages::domain_name::SimpleDomainNames;
use gitvault_pages::files::GitPagesFiles;
use gitvault_pages::health::HealthOutcome;
use gitvault_pages::memory::{MemCertificates, MemPagesStore, MemProtectedDomains};
use gitvault_pages::policy::RepoPagesFacts;
use gitvault_pages::ports::*;
use gitvault_pages::settings::{PagesFlags, PagesSettings};
use gitvault_pages::site::BuildStatus;
use gitvault_pages::url::UrlFacts;
use gitvault_repos::model::{AccountKind, Visibility};
use gitvault_repos::store::{AccountLookup, RepoStore};

use crate::state::{Core, Full, Git};

pub struct Stores {
    pub store: Arc<MemPagesStore>,
    pub certificates: MemCertificates,
    pub domains: MemProtectedDomains,
    pub names: SimpleDomainNames,
    pub files: GitPagesFiles<Git>,
    pub builder: RecordingBuilder,
    pub settings: PagesSettings,
}

impl Stores {
    pub fn new(core: &Arc<Core>) -> Self {
        let store = Arc::new(MemPagesStore::default());
        let settings = PagesSettings {
            help_url: core.config.docs_base.clone(),
            developer_help_url: core.config.docs_base.clone(),
            ..PagesSettings::default()
        };
        Self {
            builder: RecordingBuilder(store.clone()),
            store,
            certificates: MemCertificates::default(),
            domains: MemProtectedDomains::default(),
            // A few multi-label public suffixes; others parse as one label.
            names: SimpleDomainNames::with_suffixes(&["co.uk", "org.uk", "ac.uk", "com.au", "co.jp", "co.nz", "com.br"]),
            files: GitPagesFiles { objects: Git::new(core.git.locator().clone()) },
            settings,
        }
    }
}

/// The served subset: site CRUD and builds. Health and deployments are
/// held back (see the module docs) and answer 404 as unknown routes.
pub fn routes() -> Router<Arc<Full>> {
    gitvault_api_pages::site_routes::<Full>()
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
                    inherited_cname = self.repo.pages.store.page(user_site.id).and_then(|p| p.cname);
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

// ------------------------------------------------------------- builds

/// `rebuild_pages` without a build pipeline: tracks a building
/// [`PageBuild`] (with the actor as pusher) and marks the page `building`,
/// unless `skip_build`. No job runs, so the build never finishes.
pub struct RecordingBuilder(Arc<MemPagesStore>);

impl PagesBuilder for RecordingBuilder {
    async fn rebuild(&self, repo: RepoId, page_id: u64, actor_id: Option<u64>, skip_build: bool) -> Result<(), StorageError> {
        if skip_build {
            return Ok(());
        }
        let now = super::unix_now();
        self.0.insert_build(PageBuild::track(page_id, None, actor_id, None, now)).await?;
        if let Some(mut p) = self.0.page(repo) {
            p.status = Some(BuildStatus::Building);
            self.0.update_page(&p).await?;
        }
        Ok(())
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

/// No deployer service: every call fails (the deployment routes are not
/// mounted).
pub struct NoDeployer;

fn no_deployer() -> DeployerError {
    DeployerError("the Pages deployer is not available".into())
}

impl PagesDeployer for NoDeployer {
    async fn validate_url(&self, _url: &str, _repo: RepoId) -> Result<bool, DeployerError> {
        Err(no_deployer())
    }
    async fn request_deployment(&self, _id: &str, _repo: RepoId, _ref_name: &str) -> Result<String, DeployerError> {
        Err(no_deployer())
    }
    async fn update_status(&self, _id: &str, _repo: RepoId, _status: &str) -> Result<(), DeployerError> {
        Err(no_deployer())
    }
    async fn get_status(&self, _id: &str, _repo: RepoId, _owner_id: u64) -> Result<String, DeployerError> {
        Err(no_deployer())
    }
    async fn clear_status(&self, _id: &str, _repo: RepoId) -> Result<(), DeployerError> {
        Err(no_deployer())
    }
    async fn enqueue(&self, _payload: DeployPayload) -> Result<(), DeployerError> {
        Err(no_deployer())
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
    type Store = MemPagesStore;
    type Certs = MemCertificates;
    type Domains = MemProtectedDomains;
    type Names = SimpleDomainNames;
    type Files = GitPagesFiles<Git>;
    type Cname = Full;
    type Builder = RecordingBuilder;
    type Health = NoHealth;
    type Deployer = NoDeployer;
    type Actions = NoActions;

    fn api(&self) -> &Full {
        self
    }
    fn facts(&self) -> &Full {
        self
    }
    fn store(&self) -> &MemPagesStore {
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
    fn builder(&self) -> &RecordingBuilder {
        &self.repo.pages.builder
    }
    fn health(&self) -> &NoHealth {
        &NoHealth
    }
    fn deployer(&self) -> &NoDeployer {
        &NoDeployer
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
