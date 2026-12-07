//! Ports. Storage, git, the build and deploy services, DNS and Actions
//! lookups are behind these traits; [`crate::memory`] has in-memory adapters
//! and [`crate::files::GitPagesFiles`] reads git through `gitvault-git`.

use std::future::Future;

use gitvault_core::auth::{Action, Authorizer, Decision, Principal};
use gitvault_core::error::StorageError;
use gitvault_core::ids::RepoId;

use crate::build::PageBuild;
use crate::certificate::Certificate;
use crate::deployment::PageDeployment;
use crate::health::HealthOutcome;
use crate::policy::RepoPagesFacts;
use crate::protected_domain::{ProtectedDomain, VerifyStatus};
use crate::site::Page;

/// The Pages abilities of `config/access_control/repos_access.rb:450-473`:
/// `repo_pages_reader` (`read_pages`, deployment status), `repo_pages_writer`
/// (`build_pages`, `write_pages`) and `repo_pages_admin` (`admin_pages`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PagesAbility {
    Read,
    Write,
    Admin,
}

/// Authorization for the Pages abilities. Credentials narrow: a token or
/// installation also needs the `pages` permission (and `administration:
/// write` for `Admin` with granular permissions, `roles.rb:742`).
pub trait PagesAuthorizer: Send + Sync {
    fn decide(&self, principal: &Principal, ability: PagesAbility, repo: RepoId) -> Decision;
}

/// Maps the Pages abilities onto the core Pages actions: read is
/// `ReadPages` (`repo_pages_reader`, `roles.rb:728`), write is `WritePages`
/// (`repo_pages_writer`, `roles.rb:735`), admin is `AdminPages`
/// (`repo_pages_admin`, `roles.rb:742-756`). Never public; credentials need
/// `pages: read/write` (and `administration: write` for admin).
pub struct CoreMappedPagesAuthorizer<A>(pub A);

impl<A: Authorizer> PagesAuthorizer for CoreMappedPagesAuthorizer<A> {
    fn decide(&self, p: &Principal, ability: PagesAbility, repo: RepoId) -> Decision {
        decide_with_core(&self.0, p, ability, repo)
    }
}

/// The mapping of [`CoreMappedPagesAuthorizer`] over a borrowed authorizer.
pub fn decide_with_core<A: Authorizer + ?Sized>(a: &A, p: &Principal, ability: PagesAbility, repo: RepoId) -> Decision {
    let action = match ability {
        PagesAbility::Read => Action::ReadPages,
        PagesAbility::Write => Action::WritePages,
        PagesAbility::Admin => Action::AdminPages,
    };
    a.decide(p, action, repo)
}

impl<A: PagesAuthorizer + ?Sized> PagesAuthorizer for &A {
    fn decide(&self, p: &Principal, ability: PagesAbility, repo: RepoId) -> Decision {
        (**self).decide(p, ability, repo)
    }
}

/// Repository, owner, plan and organization facts for the Pages rules.
pub trait PagesRepoFacts: Send + Sync {
    fn facts(&self, repo: RepoId) -> impl Future<Output = Result<Option<RepoPagesFacts>, StorageError>> + Send + '_;
}

/// `pages`, `page_builds` and `pages_deployments`.
pub trait PagesStore: Send + Sync {
    fn page_for_repo(&self, repo: RepoId) -> impl Future<Output = Result<Option<Page>, StorageError>> + Send + '_;
    /// The site whose custom domain is `cname` (`pages.cname`, unique), for
    /// the site reader.
    fn page_by_cname<'a>(&'a self, cname: &'a str) -> impl Future<Output = Result<Option<Page>, StorageError>> + Send + 'a;
    /// Assigns the id.
    fn insert_page(&self, page: Page) -> impl Future<Output = Result<Page, StorageError>> + Send + '_;
    fn update_page<'a>(&'a self, page: &'a Page) -> impl Future<Output = Result<(), StorageError>> + Send + 'a;
    /// Deletes the page with its builds and deployments.
    fn delete_page(&self, page_id: u64) -> impl Future<Output = Result<bool, StorageError>> + Send + '_;
    /// The owner id of another page using one of `cnames` (`validate_uniqueness`).
    fn cname_owner<'a>(
        &'a self,
        cnames: &'a [String],
        exclude_page: u64,
    ) -> impl Future<Output = Result<Option<u64>, StorageError>> + Send + 'a;

    /// One page of builds, `updated_at desc`, and the total count.
    fn list_builds(
        &self,
        page_id: u64,
        offset: u64,
        limit: u64,
    ) -> impl Future<Output = Result<(Vec<PageBuild>, u64), StorageError>> + Send + '_;
    fn get_build(&self, page_id: u64, id: u64) -> impl Future<Output = Result<Option<PageBuild>, StorageError>> + Send + '_;
    fn insert_build(&self, build: PageBuild) -> impl Future<Output = Result<PageBuild, StorageError>> + Send + '_;
    fn update_build<'a>(&'a self, build: &'a PageBuild) -> impl Future<Output = Result<(), StorageError>> + Send + 'a;

    fn deployment_for_ref<'a>(
        &'a self,
        page_id: u64,
        ref_name: &'a str,
    ) -> impl Future<Output = Result<Option<PageDeployment>, StorageError>> + Send + 'a;
    fn deployment_by_id(
        &self,
        page_id: u64,
        id: u64,
    ) -> impl Future<Output = Result<Option<PageDeployment>, StorageError>> + Send + '_;
    fn deployment_by_revision<'a>(
        &'a self,
        page_id: u64,
        revision: &'a str,
    ) -> impl Future<Output = Result<Option<PageDeployment>, StorageError>> + Send + 'a;
    /// Assigns the id and a token unique for the page.
    fn insert_deployment(&self, d: PageDeployment) -> impl Future<Output = Result<PageDeployment, StorageError>> + Send + '_;
    fn update_deployment<'a>(&'a self, d: &'a PageDeployment) -> impl Future<Output = Result<(), StorageError>> + Send + 'a;
}

impl<T: PagesRepoFacts> PagesRepoFacts for std::sync::Arc<T> {
    fn facts(&self, repo: RepoId) -> impl Future<Output = Result<Option<RepoPagesFacts>, StorageError>> + Send + '_ {
        (**self).facts(repo)
    }
}

impl<T: PagesStore> PagesStore for std::sync::Arc<T> {
    fn page_for_repo(&self, repo: RepoId) -> impl Future<Output = Result<Option<Page>, StorageError>> + Send + '_ {
        (**self).page_for_repo(repo)
    }
    fn page_by_cname<'a>(&'a self, cname: &'a str) -> impl Future<Output = Result<Option<Page>, StorageError>> + Send + 'a {
        (**self).page_by_cname(cname)
    }
    fn insert_page(&self, page: Page) -> impl Future<Output = Result<Page, StorageError>> + Send + '_ {
        (**self).insert_page(page)
    }
    fn update_page<'a>(&'a self, page: &'a Page) -> impl Future<Output = Result<(), StorageError>> + Send + 'a {
        (**self).update_page(page)
    }
    fn delete_page(&self, page_id: u64) -> impl Future<Output = Result<bool, StorageError>> + Send + '_ {
        (**self).delete_page(page_id)
    }
    fn cname_owner<'a>(
        &'a self,
        cnames: &'a [String],
        exclude_page: u64,
    ) -> impl Future<Output = Result<Option<u64>, StorageError>> + Send + 'a {
        (**self).cname_owner(cnames, exclude_page)
    }
    fn list_builds(
        &self,
        page_id: u64,
        offset: u64,
        limit: u64,
    ) -> impl Future<Output = Result<(Vec<PageBuild>, u64), StorageError>> + Send + '_ {
        (**self).list_builds(page_id, offset, limit)
    }
    fn get_build(&self, page_id: u64, id: u64) -> impl Future<Output = Result<Option<PageBuild>, StorageError>> + Send + '_ {
        (**self).get_build(page_id, id)
    }
    fn insert_build(&self, build: PageBuild) -> impl Future<Output = Result<PageBuild, StorageError>> + Send + '_ {
        (**self).insert_build(build)
    }
    fn update_build<'a>(&'a self, build: &'a PageBuild) -> impl Future<Output = Result<(), StorageError>> + Send + 'a {
        (**self).update_build(build)
    }
    fn deployment_for_ref<'a>(
        &'a self,
        page_id: u64,
        ref_name: &'a str,
    ) -> impl Future<Output = Result<Option<PageDeployment>, StorageError>> + Send + 'a {
        (**self).deployment_for_ref(page_id, ref_name)
    }
    fn deployment_by_id(&self, page_id: u64, id: u64) -> impl Future<Output = Result<Option<PageDeployment>, StorageError>> + Send + '_ {
        (**self).deployment_by_id(page_id, id)
    }
    fn deployment_by_revision<'a>(
        &'a self,
        page_id: u64,
        revision: &'a str,
    ) -> impl Future<Output = Result<Option<PageDeployment>, StorageError>> + Send + 'a {
        (**self).deployment_by_revision(page_id, revision)
    }
    fn insert_deployment(&self, d: PageDeployment) -> impl Future<Output = Result<PageDeployment, StorageError>> + Send + '_ {
        (**self).insert_deployment(d)
    }
    fn update_deployment<'a>(&'a self, d: &'a PageDeployment) -> impl Future<Output = Result<(), StorageError>> + Send + 'a {
        (**self).update_deployment(d)
    }
}

/// `pages_certificates`, looked up by domain.
pub trait CertificateStore: Send + Sync {
    fn by_domain<'a>(&'a self, domain: &'a str) -> impl Future<Output = Result<Option<Certificate>, StorageError>> + Send + 'a;
}

/// `pages_protected_domains`.
pub trait ProtectedDomainStore: Send + Sync {
    fn find<'a>(
        &'a self,
        owner_id: u64,
        name: &'a str,
    ) -> impl Future<Output = Result<Option<ProtectedDomain>, StorageError>> + Send + 'a;
    /// Verified or pending domains named one of `names`, any owner.
    fn protecting<'a>(
        &'a self,
        names: &'a [String],
    ) -> impl Future<Output = Result<Vec<ProtectedDomain>, StorageError>> + Send + 'a;
    fn save(&self, d: ProtectedDomain) -> impl Future<Output = Result<ProtectedDomain, StorageError>> + Send + '_;
}

/// The TXT lookup behind `ProtectedDomain#verify` (`GitVault::Pages::DnsResolver`).
pub trait DnsTxtResolver: Send + Sync {
    fn verify_challenge<'a>(&'a self, key: &'a str, token: &'a str) -> impl Future<Output = VerifyStatus> + Send + 'a;
}

/// Git reads on the repository a site is built from.
pub trait PagesFiles: Send + Sync {
    /// `repo.heads.include?(branch)`
    fn branch_exists<'a>(&'a self, repo: RepoId, branch: &'a str) -> impl Future<Output = Result<bool, StorageError>> + Send + 'a;
    /// The blob at `path` on the tip of `branch` (`repository.blob(pages_ref.commit.oid, path)`).
    fn read_file<'a>(
        &'a self,
        repo: RepoId,
        branch: &'a str,
        path: &'a str,
    ) -> impl Future<Output = Result<Option<Vec<u8>>, StorageError>> + Send + 'a;
    /// `repo.commits.exist?(sha)`; anything that is not an object id is `false`.
    fn commit_exists<'a>(&'a self, repo: RepoId, sha: &'a str) -> impl Future<Output = Result<bool, StorageError>> + Send + 'a;
    /// The commit at the tip of `branch` (`heads.find(branch)&.target.oid`).
    fn branch_tip<'a>(&'a self, repo: RepoId, branch: &'a str) -> impl Future<Output = Result<Option<String>, StorageError>> + Send + 'a;
}

/// Why committing the CNAME file failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CnameCommitError {
    /// `Git::Ref::ProtectedBranchUpdateError` or `RepositoryRuleViolationError`.
    Protected,
    Failed(String),
}

/// `Page#write_cname`'s commit (`repository.heads.read(pages_branch).append_commit`):
/// one commit on `branch` adding, replacing or removing `path`. The ref
/// update goes through `gitvault-core`'s `UpdateRefService`.
pub trait CnameCommitter: Send + Sync {
    #[allow(clippy::too_many_arguments)]
    fn commit<'a>(
        &'a self,
        principal: &'a Principal,
        repo: RepoId,
        branch: &'a str,
        path: &'a str,
        content: Option<&'a str>,
        message: &'a str,
    ) -> impl Future<Output = Result<(), CnameCommitError>> + Send + 'a;
}

/// `repo.rebuild_pages(publisher, skip_build:)` (`repository/pages_dependency.rb:237`):
/// the build pipeline. The adapter tracks a [`PageBuild`] and queues the
/// build unless `skip_build`.
pub trait PagesBuilder: Send + Sync {
    fn rebuild(
        &self,
        repo: RepoId,
        page_id: u64,
        actor_id: Option<u64>,
        skip_build: bool,
    ) -> impl Future<Output = Result<(), StorageError>> + Send + '_;
}

/// The DNS health check (`Pages::KV` cache plus `PagesDnsHealthCheckJob`).
pub trait HealthChecker: Send + Sync {
    fn check<'a>(&'a self, page_id: u64, cname: &'a str) -> impl Future<Output = Result<HealthOutcome, StorageError>> + Send + 'a;
}

/// A failed call to the deployer service.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeployerError(pub String);

/// What is enqueued for the deployer (`repository_pages.rb:609`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeployPayload {
    /// `GitVault::Routing.dpages_storage_path(page.id, revision:)`.
    pub page_id: u64,
    pub artifact_url: Option<String>,
    pub artifact_id: Option<String>,
    pub environment: String,
    pub pages_build_version: String,
    /// Only with deployment id tracking.
    pub deployment_id: Option<u64>,
    pub repo_id: u64,
    pub owner_id: u64,
    pub ref_name: String,
    pub preview: bool,
    /// `pages-deployer` or `pages-deployer-review-lab`.
    pub queue: String,
}

/// The `pages-deployer` service (`Page::Twirp::RequestClient`, `PagesDeployerClient`).
pub trait PagesDeployer: Send + Sync {
    /// `validate_url`; `true` when the deployer accepts the artifact URL.
    fn validate_url<'a>(&'a self, url: &'a str, repo: RepoId) -> impl Future<Output = Result<bool, DeployerError>> + Send + 'a;
    /// `request_deployment`: the id of the deployment now in progress.
    fn request_deployment<'a>(
        &'a self,
        deployment_id: &'a str,
        repo: RepoId,
        ref_name: &'a str,
    ) -> impl Future<Output = Result<String, DeployerError>> + Send + 'a;
    fn update_status<'a>(
        &'a self,
        deployment_id: &'a str,
        repo: RepoId,
        status: &'a str,
    ) -> impl Future<Output = Result<(), DeployerError>> + Send + 'a;
    /// `get_status`; `not_found` when unknown.
    fn get_status<'a>(
        &'a self,
        deployment_id: &'a str,
        repo: RepoId,
        owner_id: u64,
    ) -> impl Future<Output = Result<String, DeployerError>> + Send + 'a;
    fn clear_status<'a>(&'a self, deployment_id: &'a str, repo: RepoId) -> impl Future<Output = Result<(), DeployerError>> + Send + 'a;
    fn enqueue(&self, payload: DeployPayload) -> impl Future<Output = Result<(), DeployerError>> + Send + '_;
}

/// Claims of a validated Actions OIDC token (`validate_actions_jwt_token`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OidcClaims {
    /// `ref`, such as `refs/heads/main`.
    pub ref_name: String,
    pub sha: String,
    pub event_name: String,
    pub run_id: String,
    pub environment_node_id: Option<String>,
}

/// Why the environment of a deployment could not be resolved
/// (`valid_deployment_branch?`, `repository_pages.rb:1072`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EnvironmentError {
    /// Blank `environment_node_id`: 400 with the "Missing environment" help.
    Missing,
    /// Not an Environment id: 500 "Invalid environment node id".
    NotEnvironment,
}

/// The Actions lookups the deployment endpoints make.
pub trait ActionsBridge: Send + Sync {
    /// `validate_actions_jwt_token`: the claims, or the error text.
    fn validate_oidc<'a>(&'a self, token: Option<&'a str>, repo: RepoId) -> impl Future<Output = Result<OidcClaims, String>> + Send + 'a;
    /// `Artifact.where(repository_id:, id:)`: `Some(is_results_artifact?)`.
    fn artifact<'a>(&'a self, repo: RepoId, artifact_id: &'a str) -> impl Future<Output = Option<bool>> + Send + 'a;
    /// Whether the environment named by the global id has gates.
    fn environment_has_gates<'a>(
        &'a self,
        repo: RepoId,
        environment_node_id: Option<&'a str>,
    ) -> impl Future<Output = Result<bool, EnvironmentError>> + Send + 'a;
    /// For a `pull_request_target` run: the pull request's merge ref and head sha.
    fn pull_request_target<'a>(
        &'a self,
        repo: RepoId,
        run_id: &'a str,
    ) -> impl Future<Output = Option<(String, String)>> + Send + 'a;
}
