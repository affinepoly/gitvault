//! The Pages consumers as the worker runs them: the outbox relay with the
//! push consumer (`PushTrigger`) queues a build, and the build worker
//! (leases, `--once` through the `Service` runner) builds the site from a
//! real bare repository into the filesystem site store, where the reader
//! finds it. In-memory Pages stores: the MySQL adapters are not built yet.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

use gitvault_core::memory::{MemDeadLetters, MemOutbox};
use gitvault_core::outbox::{OutboxEnvelope, OutboxPayload, UnixMillis};
use gitvault_core::refs::{Oid, RefName};
use gitvault_core::{RepoId, StorageError};
use gitvault_git::{FlatLocator, GitCli};
use gitvault_jobs::memory::MemJobState;
use gitvault_jobs::{OutboxWorker, Shared, Shutdown, SystemClock, WorkerConfig};
use gitvault_pages::engine::consumer::PushTrigger;
use gitvault_pages::engine::limits::BuildLimits;
use gitvault_pages::engine::queue::MemBuildQueue;
use gitvault_pages::engine::reader::{PagesSiteReader, SiteDirectory, SiteReader, SiteRef};
use gitvault_pages::engine::runner::{BuildRunner, JobOutcome};
use gitvault_pages::engine::source::GitSourceTree;
use gitvault_pages::engine::statuses::MemDeploymentStatuses;
use gitvault_pages::engine::store::FsSiteStore;
use gitvault_pages::engine::worker::{BuildWorker, BuildWorkerConfig};
use gitvault_pages::memory::{MemPagesStore, MemRepoFacts};
use gitvault_pages::policy::RepoPagesFacts;
use gitvault_pages::ports::PagesStore;
use gitvault_pages::settings::PagesFlags;
use gitvault_pages::site::{BuildStatus, Page};
use gitvault_pages::url::UrlFacts;
use gitvault_worker::app::Service;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let p = std::env::temp_dir().join(format!("gitvault-worker-{tag}-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&p).unwrap();
        TempDir(p)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn git(dir: &Path, args: &[&str], stdin: Option<&str>) -> String {
    use std::io::Write as _;
    let mut child = Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_AUTHOR_NAME", "T")
        .env("GIT_AUTHOR_EMAIL", "t@example.test")
        .env("GIT_COMMITTER_NAME", "T")
        .env("GIT_COMMITTER_EMAIL", "t@example.test")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .expect("git runs");
    child.stdin.take().unwrap().write_all(stdin.unwrap_or("").as_bytes()).unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "git {args:?}");
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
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

struct Hello(u64);

impl SiteDirectory for Hello {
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

#[tokio::test]
async fn push_is_relayed_built_and_published() {
    let root = TempDir::new("pages");
    let repos = root.0.join("repos");
    std::fs::create_dir_all(&repos).unwrap();
    let repo_dir = repos.join("42.git");
    git(&repos, &["init", "-q", "--bare", repo_dir.to_str().unwrap()], None);
    let blob = git(&repo_dir, &["hash-object", "-w", "--stdin"], Some("<p>hi</p>"));
    let link = git(&repo_dir, &["hash-object", "-w", "--stdin"], Some("../../../etc/passwd"));
    let tree = git(&repo_dir, &["mktree"], Some(&format!("100644 blob {blob}\tindex.html\n")));
    let commit = git(&repo_dir, &["commit-tree", &tree, "-m", "site"], None);
    git(&repo_dir, &["update-ref", "refs/heads/gh-pages", &commit], None);

    let repo = RepoId::new(42).unwrap();
    let pages = Arc::new(MemPagesStore::default());
    let repo_facts = Arc::new(MemRepoFacts::default());
    repo_facts.set(repo, facts());
    let mut page = Page::new(repo);
    page.source_ref_name = Some("gh-pages".into());
    page.source_subdir = Some("/".into());
    let page = pages.insert_page(page).await.unwrap();
    let queue = Arc::new(MemBuildQueue::default());

    // The relay: a push to gh-pages queues one build.
    let outbox = Shared::new(MemOutbox::default());
    let push = |after: &str| OutboxEnvelope {
        repo,
        occurred_at: UnixMillis(1),
        actor: Some(7),
        payload: OutboxPayload::RefUpdated {
            ref_name: RefName::new("refs/heads/gh-pages").unwrap(),
            before: Oid::new(&"0".repeat(40)).unwrap(),
            after: Oid::new(after).unwrap(),
            forced: None,
        },
    };
    outbox.append(push(&commit));
    let trigger = PushTrigger { pages: pages.clone(), facts: repo_facts.clone(), queue: queue.clone(), build_types_enabled: true };
    let relay = Arc::new(OutboxWorker::new(
        outbox.clone(),
        (trigger,),
        Shared::new(MemDeadLetters::default()),
        Arc::new(MemJobState::default()),
        SystemClock,
        WorkerConfig::new("test"),
    ));
    let sd = Shutdown::new();
    relay.once(&sd).await.unwrap();
    assert_eq!(queue.len(), 1);

    // The build worker.
    let sites = Arc::new(FsSiteStore::new(root.0.join("sites")));
    let runner = BuildRunner {
        pages: pages.clone(),
        facts: repo_facts.clone(),
        source: GitSourceTree { objects: GitCli::new(FlatLocator::new(&repos)) },
        sites: sites.clone(),
        statuses: Arc::new(MemDeploymentStatuses::default()),
        clock: SystemClock,
        limits: BuildLimits::default(),
        build_types_enabled: true,
    };
    let worker = Arc::new(BuildWorker {
        queue: queue.clone(),
        runner,
        clock: SystemClock,
        config: BuildWorkerConfig::new("test", Duration::from_secs(60)),
    });
    let tick = worker.once(&sd).await.unwrap();
    assert!(matches!(tick.outcomes.as_slice(), [(_, JobOutcome::Built { .. })]), "{tick:?}");
    let builds = pages.builds(page.id);
    assert_eq!((builds[0].status, builds[0].commit.as_deref(), builds[0].pusher_id), (BuildStatus::Built, Some(commit.as_str()), Some(7)));

    let reader = SiteReader { directory: Hello(page.id), sites: sites.clone(), pages_host: "gitvault.io".into(), max_file_bytes: 1 << 20 };
    let f = reader.resolve("octo.gitvault.io", "/hello/").await.unwrap().unwrap();
    assert_eq!((f.status, f.content_type.as_str(), f.body.as_slice()), (200, "text/html; charset=utf-8", &b"<p>hi</p>"[..]));

    // A push whose symlink leaves the site fails; the site stays.
    let tree2 = git(&repo_dir, &["mktree"], Some(&format!("100644 blob {blob}\tindex.html\n120000 blob {link}\tevil.html\n")));
    let commit2 = git(&repo_dir, &["commit-tree", &tree2, "-p", &commit, "-m", "evil"], None);
    git(&repo_dir, &["update-ref", "refs/heads/gh-pages", &commit2], None);
    outbox.append(push(&commit2));
    relay.once(&sd).await.unwrap();
    worker.once(&sd).await.unwrap();
    let builds = pages.builds(page.id);
    let last = builds.iter().max_by_key(|b| b.id).unwrap();
    assert_eq!(last.status, BuildStatus::Errored);
    assert_eq!(
        last.error.as_deref(),
        Some("The symbolic link \"evil.html\" targets a file which does not exist within your site source.")
    );
    assert_eq!(reader.resolve("octo.gitvault.io", "/hello/evil.html").await.unwrap(), None);
    assert_eq!(reader.resolve("octo.gitvault.io", "/hello/").await.unwrap().unwrap().body, b"<p>hi</p>");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn build_worker_stops_on_shutdown() {
    let pages = Arc::new(MemPagesStore::default());
    let root = TempDir::new("pages-forever");
    let mut config = BuildWorkerConfig::new("test", Duration::from_secs(60));
    config.poll_interval = Duration::from_millis(5);
    let worker = Arc::new(BuildWorker {
        queue: Arc::new(MemBuildQueue::default()),
        runner: BuildRunner {
            pages,
            facts: Arc::new(MemRepoFacts::default()),
            source: GitSourceTree { objects: GitCli::new(FlatLocator::new(&root.0)) },
            sites: Arc::new(FsSiteStore::new(root.0.join("sites"))),
            statuses: Arc::new(MemDeploymentStatuses::default()),
            clock: SystemClock,
            limits: BuildLimits::default(),
            build_types_enabled: true,
        },
        clock: SystemClock,
        config,
    });
    let sd = Shutdown::new();
    let task = {
        let (w, sd) = (worker.clone(), sd.clone());
        tokio::spawn(async move { w.forever(sd).await })
    };
    tokio::time::sleep(Duration::from_millis(20)).await;
    sd.trigger();
    tokio::time::timeout(Duration::from_secs(5), task).await.expect("stops on shutdown").unwrap();
}
