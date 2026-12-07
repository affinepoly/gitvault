//! One build: from a queued job to an active deployment and the build and
//! deployment records the API serves.

use gitvault_core::error::StorageError;
use gitvault_core::ids::RepoId;
use gitvault_core::refs::Oid;
use gitvault_jobs::Clock;

use super::generator::{SiteGenerator, StoredSite};
use super::limits::{BuildFailure, BuildLimits};
use super::manifest::Activation;
use super::queue::BuildJob;
use super::source::SourceTree;
use super::statuses::{DeploymentStatus, DeploymentStatuses};
use super::store::SiteStore;
use crate::build::PageBuild;
use crate::deployment::PageDeployment;
use crate::ports::{PagesRepoFacts, PagesStore};
use crate::site::{BuildStatus, Page};

/// What a job did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum JobOutcome {
    /// The site was built and its deployment activated.
    Built { build_id: u64 },
    /// The build failed; the build row carries the message.
    Errored { build_id: u64, failure: BuildFailure },
    /// Nothing to build (the reason is for logs): the site is gone,
    /// disabled, built by Actions, or the branch is not its source.
    Skipped(&'static str),
}

/// Runs builds. Legacy `PageBuildJob` and `GitVault::Pages::Builder`
/// without Jekyll (see [`super::generator`]): the build is tracked when it
/// starts (`Page::Build.track`, status `building`, the pusher, the commit
/// and the deployment row of the branch), the page status mirrors it, and
/// it ends `built` with its duration or `errored` with a message.
///
/// Only sites that exist, are not deleted, use the `legacy` build type and
/// whose plan supports Pages are built (`Page#publish`); a push to another
/// branch than the site's source builds nothing.
pub struct BuildRunner<P, F, T, S, D, C> {
    pub pages: P,
    pub facts: F,
    pub source: T,
    pub sites: S,
    pub statuses: D,
    pub clock: C,
    pub limits: BuildLimits,
    /// `Page#build_types_enabled?` ([`crate::settings::PagesSettings::build_types_enabled`]).
    pub build_types_enabled: bool,
}

/// The site and commit a job builds.
struct Target {
    page: Page,
    branch: String,
    commit: Oid,
}

impl<P, F, T, S, D, C> BuildRunner<P, F, T, S, D, C>
where
    P: PagesStore,
    F: PagesRepoFacts,
    T: SourceTree,
    S: SiteStore,
    D: DeploymentStatuses,
    C: Clock,
{
    fn secs(&self) -> i64 {
        (self.clock.now().0 / 1000) as i64
    }

    /// Decides what a job builds.
    async fn target(&self, job: &BuildJob) -> Result<Result<Target, &'static str>, StorageError> {
        let r = &job.request;
        let Some(page) = self.pages.page_for_repo(r.repo).await?.filter(|p| p.id == r.page_id) else {
            return Ok(Err("the site no longer exists"));
        };
        if page.deleted_at.is_some() {
            return Ok(Err("the site is disabled"));
        }
        if page.workflow_build_enabled(self.build_types_enabled) {
            return Ok(Err("the site is built by Actions"));
        }
        let Some(facts) = self.facts.facts(r.repo).await? else { return Ok(Err("the repository no longer exists")) };
        if !facts.plan_supports_pages || facts.owner_spammy {
            return Ok(Err("the plan does not support Pages"));
        }
        let branch = page.source_branch(facts.primary, &facts.default_branch);
        if r.ref_name.as_deref().is_some_and(|b| b != branch) {
            return Ok(Err("not the source branch"));
        }
        let commit = match r.commit.as_deref() {
            Some(c) => match Oid::new(c) {
                Some(oid) if !oid.is_zero() => Some(oid),
                _ => return Ok(Err("not a commit")),
            },
            None => self.source.branch_tip(r.repo, &branch).await?,
        };
        let Some(commit) = commit else { return Ok(Err("the source branch does not exist")) };
        Ok(Ok(Target { page, branch, commit }))
    }

    async fn deployment(&self, page: &Page, branch: &str) -> Result<PageDeployment, StorageError> {
        if let Some(d) = self.pages.deployment_for_ref(page.id, branch).await? {
            return Ok(d);
        }
        let d = PageDeployment {
            id: 0,
            page_id: page.id,
            ref_name: branch.to_owned(),
            token: String::new(),
            revision: None,
            check_run_id: None,
            updated_at: self.secs(),
        };
        self.pages.insert_deployment(d).await
    }

    /// Updates the page row as it is now (a settings change during the
    /// build is kept).
    async fn update_page(&self, repo: RepoId, page_id: u64, f: impl FnOnce(&mut Page)) -> Result<(), StorageError> {
        if let Some(mut page) = self.pages.page_for_repo(repo).await?.filter(|p| p.id == page_id) {
            f(&mut page);
            self.pages.update_page(&page).await?;
        }
        Ok(())
    }

    async fn generate(&self, repo: RepoId, commit: &Oid, dir: &str) -> Result<StoredSite, BuildFailure> {
        let plan = SiteGenerator::plan(&self.source, repo, commit, dir, &self.limits).await?;
        SiteGenerator::store(&self.source, &self.sites, repo, plan, &self.limits).await
    }

    /// Generates within the timeout, then activates unless cancelled or
    /// superseded.
    async fn publish(&self, job: &BuildJob, t: &Target, deployment: &PageDeployment) -> Result<StoredSite, BuildFailure> {
        let repo = job.request.repo;
        let commit = t.commit.as_str();
        let site = match tokio::time::timeout(self.limits.timeout, self.generate(repo, &t.commit, &t.page.source_dir())).await {
            Ok(r) => r?,
            Err(_) => return Err(BuildFailure::Timeout),
        };
        let status = self.statuses.get(repo, commit).await.map_err(|_| BuildFailure::System)?;
        if status.as_deref() == Some(DeploymentStatus::CANCELLED) {
            return Err(BuildFailure::Cancelled);
        }
        self.statuses.set(repo, commit, DeploymentStatus::UPDATING).await.map_err(|_| BuildFailure::System)?;
        let activation =
            Activation { sequence: job.id, manifest: site.manifest.clone(), deployment_id: deployment.id, commit: commit.to_owned() };
        match self.sites.activate(t.page.id, &activation).await {
            Ok(true) => Ok(site),
            Ok(false) => Err(BuildFailure::Superseded),
            Err(_) => Err(BuildFailure::System),
        }
    }

    /// Runs a job.
    ///
    /// # Parameters:
    /// - `job`: the claimed job.
    ///
    /// # Returns
    /// What happened. A failed build is `Ok(Errored)`: it is recorded, not
    /// retried (legacy records build errors and does not retry them).
    ///
    /// # Errors
    /// Storage failures before the build is recorded; the worker retries
    /// the job.
    pub async fn run(&self, job: &BuildJob) -> Result<JobOutcome, StorageError> {
        let t = match self.target(job).await? {
            Ok(t) => t,
            Err(reason) => return Ok(JobOutcome::Skipped(reason)),
        };
        let repo = job.request.repo;
        let commit = t.commit.as_str().to_owned();
        let deployment = self.deployment(&t.page, &t.branch).await?;
        let started = self.clock.now();
        let build = PageBuild::track(t.page.id, Some(commit.clone()), job.request.pusher_id, Some(deployment.id), self.secs());
        let mut build = self.pages.insert_build(build).await?;
        self.update_page(repo, t.page.id, |p| p.status = Some(BuildStatus::Building)).await?;
        self.statuses.set(repo, &commit, DeploymentStatus::IN_PROGRESS).await?;

        let result = self.publish(job, &t, &deployment).await;
        let duration = self.clock.now().0.saturating_sub(started.0) as i64;
        let now = self.secs();
        match result {
            Ok(site) => {
                let mut d = self.pages.deployment_by_id(t.page.id, deployment.id).await?.unwrap_or(deployment);
                d.revision = Some(commit.clone());
                d.updated_at = now;
                self.pages.update_deployment(&d).await?;
                self.update_page(repo, t.page.id, |p| {
                    p.status = Some(BuildStatus::Built);
                    p.built_revision = Some(commit.clone());
                    p.four_oh_four = site.four_oh_four;
                })
                .await?;
                build.complete(duration, now);
                build.warning = (!site.warnings.is_empty()).then(|| site.warnings.join("\n"));
                self.pages.update_build(&build).await?;
                self.statuses.set(repo, &commit, DeploymentStatus::COMPLETE).await?;
                Ok(JobOutcome::Built { build_id: build.id })
            }
            Err(failure) => {
                build.fail(failure.message(), duration, now);
                self.pages.update_build(&build).await?;
                match failure {
                    BuildFailure::Superseded => {
                        // The newer build's site is the one served.
                        self.update_page(repo, t.page.id, |p| p.status = Some(BuildStatus::Built)).await?;
                        let failed = DeploymentStatus::failed(DeploymentStatus::UPDATING);
                        self.statuses.set(repo, &commit, &failed).await?;
                    }
                    BuildFailure::Cancelled => self.update_page(repo, t.page.id, |p| p.status = Some(BuildStatus::Errored)).await?,
                    _ => {
                        self.update_page(repo, t.page.id, |p| p.status = Some(BuildStatus::Errored)).await?;
                        let failed = DeploymentStatus::failed(DeploymentStatus::IN_PROGRESS);
                        self.statuses.set(repo, &commit, &failed).await?;
                    }
                }
                Ok(JobOutcome::Errored { build_id: build.id, failure })
            }
        }
    }
}
