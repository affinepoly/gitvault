//! The engine end to end over in-memory adapters: trigger, queue, worker,
//! runner, store and reader.

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use gitvault_core::error::StorageError;
use gitvault_core::ids::RepoId;
use gitvault_core::outbox::{EventId, OutboxEnvelope, OutboxPayload, OutboxRecord, UnixMillis};
use gitvault_core::refs::{Oid, RefName};
use gitvault_jobs::{Shutdown, SystemClock};

use super::consumer::PushTrigger;
use super::limits::{BuildFailure, BuildLimits};
use super::queue::{BuildJob, BuildQueue, BuildRequest, MemBuildQueue};
use super::reader::{PagesSiteReader, SiteDirectory, SiteReader, SiteRef};
use super::runner::{BuildRunner, JobOutcome};
use super::source::{EntryKind, MemEntry, MemSourceTree, SourceListing, SourceTree};
use super::statuses::{DeploymentStatus, DeploymentStatuses, MemDeploymentStatuses};
use super::store::{MemSiteStore, SiteStore};
use super::worker::{BuildWorker, BuildWorkerConfig};
use crate::memory::{MemPagesStore, MemRepoFacts};
use crate::policy::RepoPagesFacts;
use crate::ports::PagesStore;
use crate::settings::PagesFlags;
use crate::site::{BuildStatus, BuildType, Page};
use crate::url::UrlFacts;

fn repo() -> RepoId {
    RepoId::new(7).unwrap()
}

fn facts() -> RepoPagesFacts {
    RepoPagesFacts {
        owner_id: 1,
        owner_is_org: false,
        owner_spammy: false,
        public: true,
        default_branch: "main".into(),
        primary: false,
        enterprise_managed: false,
        plan_supports_pages: true,
        plan_supports_private_pages: false,
        org_members_can_create_public_pages: true,
        org_members_can_create_private_pages: true,
        can_have_public_pages: true,
        can_have_private_pages: false,
        url: UrlFacts {
            owner_login: "octo".into(),
            repo_name: "hello".into(),
            primary: false,
            owner_pages_host_name: "gitvault.io".into(),
            inherited_cname: None,
            repo_created_at: 0,
            owner_created_at: 0,
        },
        flags: PagesFlags::default(),
    }
}

/// A source tree whose listing takes a while.
struct Slow(MemSourceTree, Duration);

impl SourceTree for Slow {
    fn branch_tip<'a>(&'a self, repo: RepoId, branch: &'a str) -> impl Future<Output = Result<Option<Oid>, StorageError>> + Send + 'a {
        self.0.branch_tip(repo, branch)
    }
    async fn list(&self, repo: RepoId, commit: &Oid, dir: &str) -> Result<Option<SourceListing>, StorageError> {
        tokio::time::sleep(self.1).await;
        self.0.list(repo, commit, dir).await
    }
    fn read<'a>(&'a self, repo: RepoId, blob: &'a Oid, max: u64) -> impl Future<Output = Result<Option<Vec<u8>>, StorageError>> + Send + 'a {
        self.0.read(repo, blob, max)
    }
}

type Runner<T> = BuildRunner<Arc<MemPagesStore>, Arc<MemRepoFacts>, T, Arc<MemSiteStore>, Arc<MemDeploymentStatuses>, SystemClock>;

struct World<T> {
    pages: Arc<MemPagesStore>,
    sites: Arc<MemSiteStore>,
    statuses: Arc<MemDeploymentStatuses>,
    queue: Arc<MemBuildQueue>,
    runner: Arc<Runner<T>>,
    page: Page,
}

async fn world_with<T: SourceTree>(source: T, limits: BuildLimits) -> World<T> {
    let pages = Arc::new(MemPagesStore::default());
    let repo_facts = Arc::new(MemRepoFacts::default());
    repo_facts.set(repo(), facts());
    let mut page = Page::new(repo());
    page.source_ref_name = Some("gh-pages".into());
    page.source_subdir = Some("/".into());
    let page = pages.insert_page(page).await.unwrap();
    let sites = Arc::new(MemSiteStore::default());
    let statuses = Arc::new(MemDeploymentStatuses::default());
    let runner = Arc::new(BuildRunner {
        pages: pages.clone(),
        facts: repo_facts,
        source,
        sites: sites.clone(),
        statuses: statuses.clone(),
        clock: SystemClock,
        limits,
        build_types_enabled: true,
    });
    World { pages, sites, statuses, queue: Arc::new(MemBuildQueue::default()), runner, page }
}

fn file(path: &str, content: &str) -> MemEntry {
    MemEntry { path: path.into(), kind: EntryKind::File, content: content.as_bytes().to_vec() }
}

fn job(id: u64, page: u64, commit: &Oid) -> BuildJob {
    BuildJob {
        id,
        request: BuildRequest {
            page_id: page,
            repo: repo(),
            ref_name: Some("gh-pages".into()),
            commit: Some(commit.as_str().into()),
            pusher_id: Some(1),
            dedupe_key: None,
        },
        attempts: 0,
    }
}

struct OneSite(u64);

impl SiteDirectory for OneSite {
    fn user_site<'a>(&'a self, _login: &'a str) -> impl Future<Output = Result<Option<SiteRef>, StorageError>> + Send + 'a {
        std::future::ready(Ok(None))
    }
    fn project_site<'a>(&'a self, _l: &'a str, r: &'a str) -> impl Future<Output = Result<Option<SiteRef>, StorageError>> + Send + 'a {
        std::future::ready(Ok((r == "hello").then_some(SiteRef { page_id: self.0, public: true })))
    }
    fn custom_domain<'a>(&'a self, _host: &'a str) -> impl Future<Output = Result<Option<SiteRef>, StorageError>> + Send + 'a {
        std::future::ready(Ok(None))
    }
}

fn push(id: u64, branch: &str, after: &Oid) -> OutboxRecord {
    OutboxRecord {
        id: EventId(id),
        envelope: OutboxEnvelope {
            repo: repo(),
            occurred_at: UnixMillis(1),
            actor: Some(1),
            payload: OutboxPayload::RefUpdated {
                ref_name: RefName::new(&format!("refs/heads/{branch}")).unwrap(),
                before: Oid::new(&"0".repeat(40)).unwrap(),
                after: after.clone(),
                forced: None,
            },
        },
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn push_builds_and_activates() {
    let tree = MemSourceTree::default();
    let c1 = tree.commit(repo(), "gh-pages", vec![file("index.html", "v1"), file("_config.yml", "x")]);
    let w = world_with(tree, BuildLimits::default()).await;
    let trigger = PushTrigger { pages: w.pages.clone(), facts: w.runner.facts.clone(), queue: w.queue.clone(), build_types_enabled: true };
    // Another branch queues nothing; the source branch queues once per event.
    assert_eq!(trigger.trigger(&push(1, "main", &c1)).await.unwrap(), None);
    assert!(trigger.trigger(&push(2, "gh-pages", &c1)).await.unwrap().is_some());
    assert_eq!(trigger.trigger(&push(2, "gh-pages", &c1)).await.unwrap(), None);

    let worker = Arc::new(BuildWorker {
        queue: w.queue.clone(),
        runner: w.runner.clone(),
        clock: SystemClock,
        config: BuildWorkerConfig::new("w1", Duration::from_secs(60)),
    });
    let tick = worker.drain(&Shutdown::new()).await.unwrap();
    assert_eq!(tick.outcomes.len(), 1, "{tick:?}");
    assert!(matches!(tick.outcomes[0].1, JobOutcome::Built { .. }), "{tick:?}");
    assert!(w.queue.is_empty());

    let builds = w.pages.builds(w.page.id);
    assert_eq!(builds.len(), 1);
    let b = &builds[0];
    assert_eq!(b.status, BuildStatus::Built);
    assert_eq!(b.commit.as_deref(), Some(c1.as_str()));
    assert_eq!(b.pusher_id, Some(1));
    assert_eq!(b.warning.as_deref(), Some(super::generator::SiteGenerator::JEKYLL_WARNING));
    let page = w.pages.page(repo()).unwrap();
    assert_eq!(page.status, Some(BuildStatus::Built));
    assert_eq!(page.built_revision.as_deref(), Some(c1.as_str()));
    let d = w.pages.deployment_for_ref(page.id, "gh-pages").await.unwrap().unwrap();
    assert_eq!(d.revision.as_deref(), Some(c1.as_str()));
    assert_eq!(b.page_deployment_id, Some(d.id));
    assert_eq!(w.statuses.get(repo(), c1.as_str()).await.unwrap().as_deref(), Some(DeploymentStatus::COMPLETE));

    let reader = SiteReader { directory: OneSite(page.id), sites: w.sites.clone(), pages_host: "gitvault.io".into(), max_file_bytes: 1 << 20 };
    let f = reader.resolve("octo.gitvault.io", "/hello/").await.unwrap().unwrap();
    assert_eq!((f.status, f.body.as_slice()), (200, &b"v1"[..]));
    assert_eq!(reader.resolve("octo.gitvault.io", "/hello/_config.yml").await.unwrap(), None);
}

#[tokio::test]
async fn an_older_build_finishing_late_is_superseded() {
    let tree = MemSourceTree::default();
    let c1 = tree.commit(repo(), "gh-pages", vec![file("index.html", "v1")]);
    let c2 = tree.commit(repo(), "gh-pages", vec![file("index.html", "v2")]);
    let w = world_with(tree, BuildLimits::default()).await;
    let new = w.runner.run(&job(2, w.page.id, &c2)).await.unwrap();
    assert!(matches!(new, JobOutcome::Built { .. }));
    let old = w.runner.run(&job(1, w.page.id, &c1)).await.unwrap();
    assert!(matches!(old, JobOutcome::Errored { failure: BuildFailure::Superseded, .. }), "{old:?}");
    let active = w.sites.active(w.page.id).await.unwrap().unwrap();
    assert_eq!(active.commit, c2.as_str());
    let page = w.pages.page(repo()).unwrap();
    assert_eq!(page.built_revision.as_deref(), Some(c2.as_str()));
    assert_eq!(page.status, Some(BuildStatus::Built));
}

#[tokio::test]
async fn timeouts_and_limits_fail_the_build_and_keep_the_old_site() {
    let tree = MemSourceTree::default();
    let c1 = tree.commit(repo(), "gh-pages", vec![file("index.html", "v1")]);
    let limits = BuildLimits { timeout: Duration::from_millis(50), ..BuildLimits::default() };
    let w = world_with(Slow(tree, Duration::from_millis(500)), limits).await;
    let out = w.runner.run(&job(1, w.page.id, &c1)).await.unwrap();
    assert!(matches!(out, JobOutcome::Errored { failure: BuildFailure::Timeout, .. }), "{out:?}");
    let b = &w.pages.builds(w.page.id)[0];
    assert_eq!(b.status, BuildStatus::Errored);
    assert_eq!(b.error.as_deref(), Some("Page build timed out. Please try again later."));
    assert_eq!(w.pages.page(repo()).unwrap().status, Some(BuildStatus::Errored));
    assert_eq!(
        w.statuses.get(repo(), c1.as_str()).await.unwrap().as_deref(),
        Some("deployment_in_progress_failed")
    );
    assert_eq!(w.sites.active(w.page.id).await.unwrap(), None);
}

#[tokio::test]
async fn cancelled_deployments_are_not_activated() {
    let tree = MemSourceTree::default();
    let c1 = tree.commit(repo(), "gh-pages", vec![file("index.html", "v1")]);
    let w = world_with(Slow(tree, Duration::from_millis(200)), BuildLimits::default()).await;
    let statuses = w.statuses.clone();
    let commit = c1.as_str().to_owned();
    let cancel = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(50)).await;
        statuses.set(repo(), &commit, DeploymentStatus::CANCELLED).await.unwrap();
    });
    let out = w.runner.run(&job(1, w.page.id, &c1)).await.unwrap();
    cancel.await.unwrap();
    assert!(matches!(out, JobOutcome::Errored { failure: BuildFailure::Cancelled, .. }), "{out:?}");
    assert_eq!(w.sites.active(w.page.id).await.unwrap(), None);
}

#[tokio::test]
async fn only_enabled_legacy_sites_build() {
    let tree = MemSourceTree::default();
    let c1 = tree.commit(repo(), "gh-pages", vec![file("index.html", "v1")]);
    let w = world_with(tree, BuildLimits::default()).await;
    // Another branch than the source.
    let mut j = job(1, w.page.id, &c1);
    j.request.ref_name = Some("main".into());
    assert!(matches!(w.runner.run(&j).await.unwrap(), JobOutcome::Skipped(_)));
    // A workflow site.
    let mut page = w.pages.page(repo()).unwrap();
    page.build_type = BuildType::Workflow;
    w.pages.update_page(&page).await.unwrap();
    assert!(matches!(w.runner.run(&job(2, w.page.id, &c1)).await.unwrap(), JobOutcome::Skipped(_)));
    // A deleted (disabled by plan) site.
    page.build_type = BuildType::Legacy;
    page.deleted_at = Some(1);
    w.pages.update_page(&page).await.unwrap();
    assert!(matches!(w.runner.run(&job(3, w.page.id, &c1)).await.unwrap(), JobOutcome::Skipped(_)));
    // A site that is gone.
    assert!(matches!(w.runner.run(&job(4, 999, &c1)).await.unwrap(), JobOutcome::Skipped(_)));
    assert!(w.pages.builds(w.page.id).is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_workers_build_each_site_once_and_the_last_push_wins() {
    let tree = MemSourceTree::default();
    let mut commits = Vec::new();
    for i in 0..5 {
        commits.push(tree.commit(repo(), "gh-pages", vec![file("index.html", &format!("v{i}"))]));
    }
    let w = world_with(Slow(tree, Duration::from_millis(20)), BuildLimits::default()).await;
    let workers: Vec<_> = (0..3)
        .map(|n| {
            Arc::new(BuildWorker {
                queue: w.queue.clone(),
                runner: w.runner.clone(),
                clock: SystemClock,
                config: BuildWorkerConfig::new(format!("w{n}"), Duration::from_secs(60)),
            })
        })
        .collect();
    let mut tasks = Vec::new();
    for (i, c) in commits.iter().enumerate() {
        let mut r = job(0, w.page.id, c).request;
        r.dedupe_key = Some(format!("e{i}"));
        w.queue.enqueue(r, UnixMillis::now()).await.unwrap();
        for wk in &workers {
            let wk = wk.clone();
            tasks.push(tokio::spawn(async move { wk.drain(&Shutdown::new()).await.unwrap() }));
        }
    }
    for t in tasks {
        t.await.unwrap();
    }
    for wk in &workers {
        wk.drain(&Shutdown::new()).await.unwrap();
    }
    let last = commits.last().unwrap();
    let active = w.sites.active(w.page.id).await.unwrap().unwrap();
    assert_eq!(active.commit, last.as_str());
    let builds = w.pages.builds(w.page.id);
    assert!(builds.iter().all(|b| b.status == BuildStatus::Built), "{builds:?}");
    assert_eq!(w.pages.page(repo()).unwrap().built_revision.as_deref(), Some(last.as_str()));
}
