//! The worker's service runner end to end with in-memory stores, a real
//! bare git repository, and the reflog reader: `--once` mode drains the
//! outbox and repairs a lost history row; forever mode stops on shutdown.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

use gitvault_core::memory::{MemDeadLetters, MemOutbox};
use gitvault_core::outbox::{HandlerError, OutboxEnvelope, OutboxHandler, OutboxPayload, OutboxRecord, UnixMillis};
use gitvault_core::ports::{PushRecord, ReconcileQueue};
use gitvault_core::refs::{Oid, RefName, UpdateRef};
use gitvault_core::RepoId;
use gitvault_git::{FlatLocator, GitCli};
use gitvault_jobs::memory::{MemHistory, MemJobState, MemReconcileQueue};
use gitvault_jobs::metrics::ReconcileMetrics;
use gitvault_jobs::reconcile::{Evidence, Reconciler, ReconcilerConfig, Repair};
use gitvault_jobs::{OutboxWorker, Shared, Shutdown, SystemClock, WorkerConfig};
use gitvault_worker::app::{self, Mode};
use gitvault_worker::reflog::FileRefLog;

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

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_AUTHOR_NAME", "T")
        .env("GIT_AUTHOR_EMAIL", "t@example.test")
        .env("GIT_COMMITTER_NAME", "T")
        .env("GIT_COMMITTER_EMAIL", "t@example.test")
        .output()
        .expect("git runs");
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

/// Accepts everything except repository 9, which it refuses permanently.
struct Picky;

impl OutboxHandler for Picky {
    fn name(&self) -> &'static str {
        "picky"
    }
    async fn handle<'a>(&'a self, record: &'a OutboxRecord) -> Result<(), HandlerError> {
        if record.envelope.repo.get() == 9 {
            return Err(HandlerError::Permanent("no".into()));
        }
        Ok(())
    }
}

fn env(repo: u64) -> OutboxEnvelope {
    OutboxEnvelope {
        repo: RepoId::new(repo).unwrap(),
        occurred_at: UnixMillis(1),
        actor: None,
        payload: OutboxPayload::RefUpdated {
            ref_name: RefName::new("refs/heads/main").unwrap(),
            before: Oid::new(&"0".repeat(40)).unwrap(),
            after: Oid::new(&"a".repeat(40)).unwrap(),
            forced: None,
        },
    }
}

#[tokio::test]
async fn once_drains_the_outbox_and_repairs_history_from_the_reflog() {
    let root = TempDir::new("once");
    let repo_dir = root.0.join("42.git");
    git(&root.0, &["init", "-q", "--bare", repo_dir.to_str().unwrap()]);
    let tree = git(&repo_dir, &["hash-object", "-t", "tree", "-w", "--stdin"]);
    let commit = git(&repo_dir, &["commit-tree", &tree, "-m", "first"]);
    git(&repo_dir, &["-c", "core.logAllRefUpdates=always", "update-ref", "-m", "push", "refs/heads/main", &commit]);

    // The service moved the ref, then its commit failed and it queued a repair.
    let repo = RepoId::new(42).unwrap();
    let main = RefName::new("refs/heads/main").unwrap();
    let zero = Oid::new(&"0".repeat(40)).unwrap();
    let commit = Oid::new(&commit).unwrap();
    let queue = Shared::new(MemReconcileQueue::default());
    queue.enqueue(&UpdateRef::new(repo, main.clone(), zero.clone(), commit.clone()).unwrap()).await;

    let history = Shared::new(MemHistory::default());
    let locator = FlatLocator::new(&root.0);
    let reconciler = Reconciler {
        queue: queue.clone(),
        refs: GitCli::new(locator.clone()),
        reflog: FileRefLog::new(locator),
        history: history.clone(),
        tx: history.clone(),
        clock: SystemClock,
        config: ReconcilerConfig::new("test"),
        metrics: Arc::new(ReconcileMetrics::default()),
    };

    let outbox = Shared::new(MemOutbox::default());
    let ok = outbox.append(env(1));
    let refused = outbox.append(env(9));
    let letters = Shared::new(MemDeadLetters::default());
    let worker = Arc::new(OutboxWorker::new(
        outbox.clone(),
        (Picky,),
        letters.clone(),
        Arc::new(MemJobState::default()),
        SystemClock,
        WorkerConfig::new("test"),
    ));

    let sd = Shutdown::new();
    let summary = app::run(Some(&worker), Some(&reconciler), None::<&app::Idle>, Mode::Once, &sd).await.unwrap();
    let o = summary.outbox.as_ref().unwrap();
    let mut published = o.published.clone();
    published.sort();
    assert_eq!(published, [ok, refused]);
    assert_eq!(o.dead_lettered, [refused]);
    assert_eq!(letters.letters(), [(refused, "picky: no".to_string())]);
    assert_eq!(summary.reconcile.as_ref().unwrap().repaired, [(1, Repair::Recorded(Evidence::Reflog))]);
    assert_eq!(history.records(), [PushRecord { repo, ref_name: main, before: zero, after: commit }]);
    assert_eq!(
        app::describe(&summary),
        "outbox: published=2 dead_lettered=1 retried=0 lease_conflicts=0; reconcile: repaired=1 retried=0 dead=0"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn forever_mode_returns_after_shutdown() {
    let outbox = Shared::new(MemOutbox::default());
    let mut config = WorkerConfig::new("test");
    config.poll_interval = Duration::from_millis(5);
    let worker = Arc::new(OutboxWorker::new(
        outbox.clone(),
        (Picky,),
        Shared::new(MemDeadLetters::default()),
        Arc::new(MemJobState::default()),
        SystemClock,
        config,
    ));
    let sd = Shutdown::new();
    let task = {
        let (w, sd) = (worker.clone(), sd.clone());
        tokio::spawn(async move {
            type NoReconciler = Reconciler<
                Shared<MemReconcileQueue>,
                GitCli<FlatLocator>,
                FileRefLog<FlatLocator>,
                Shared<MemHistory>,
                Shared<MemHistory>,
                SystemClock,
            >;
            app::run::<_, NoReconciler, app::Idle>(Some(&w), None, None, Mode::Forever, &sd).await.unwrap();
        })
    };
    let id = outbox.append(env(1));
    for _ in 0..200 {
        if outbox.unpublished().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert!(outbox.unpublished().is_empty(), "row {id:?} relayed while running");
    sd.trigger();
    tokio::time::timeout(Duration::from_secs(5), task).await.expect("stops on shutdown").unwrap();
}
