//! `gitvault-worker [--once]`: the outbox relay, the webhook delivery
//! worker and the reconciler. Several workers may run at once: the relay
//! leases partitions, the delivery worker leases queued deliveries, and the
//! reconciler leases its queue rows.
//!
//! Settings come from the environment (`config.rs`). `--once` works until
//! nothing more can run now (rows backing off stay), prints a summary line
//! and exits; without it the worker runs until SIGINT or SIGTERM, then lets
//! in-flight handlers finish (`GITVAULT_WORKER_SHUTDOWN_GRACE_SECS`).
//!
//! Exit codes: 0 success, 1 runtime failure, 2 invalid configuration or usage.

use std::process::ExitCode;
use std::sync::Arc;

use gitvault_git::{FlatLocator, GitCli};
use gitvault_jobs::metrics::ReconcileMetrics;
use gitvault_jobs::reconcile::{Reconciler, ReconcilerConfig};
use gitvault_jobs::{OutboxWorker, RetryPolicy, Shared, Shutdown, SystemClock, Toggle, WorkerConfig};
use gitvault_notify::memory::{MemDirectory, MemOutgoing};
use gitvault_secrets::{AeadCodec, Keyring, PlaintextReads};
use gitvault_store_mysql::MysqlTransactional;
use gitvault_store_mysql::accounts::{MysqlUserStore, UserPools};
use gitvault_store_mysql::jobs::{MysqlHistoryLookup, MysqlJobState, MysqlReconcileQueue};
use gitvault_store_mysql::repos::Pools;
use gitvault_store_mysql::repos::MysqlRepoStore;
use gitvault_store_mysql::webhooks::{MysqlDeadLetters, MysqlDeliveryLog, MysqlHookStore, MysqlProcessedLog};
use gitvault_webhooks::consumer::{DerivedGuids, OutboxConsumer};
use gitvault_webhooks::delivery::DeliveryPolicy;
use gitvault_outbound::{HttpsSender, SystemResolver};
use gitvault_webhooks::worker::{DeliveryMetrics, DeliveryWorker, DeliveryWorkerConfig};
use gitvault_worker::adapters::{MysqlRepoContext, NotifyHandler};
use gitvault_worker::delivery::{MysqlDeliveryQueue, MysqlHooks};
use gitvault_worker::app::{self, Mode};
use gitvault_worker::config::{Config, Secret};
use gitvault_worker::reflog::FileRefLog;
use sqlx::mysql::MySqlPoolOptions;
use sqlx::MySqlPool;

type Webhooks = OutboxConsumer<MysqlHookStore<Arc<AeadCodec>>, MysqlRepoContext, DerivedGuids, Arc<MysqlDeliveryQueue>, MysqlProcessedLog>;
type Deliverer = DeliveryWorker<
    Arc<MysqlDeliveryQueue>,
    MysqlHooks<Arc<AeadCodec>>,
    MysqlDeliveryLog,
    HttpsSender,
    SystemResolver,
    SystemClock,
>;
/// The notify handler's port types are placeholders: the config refuses
/// `notify` until production `Directory` and `Outgoing` adapters exist, so
/// this toggle is always off.
type Notify = NotifyHandler<MemDirectory, MemOutgoing>;
type Relay = OutboxWorker<
    Shared<MysqlTransactional>,
    (Toggle<Shared<Webhooks>>, Toggle<Shared<Notify>>),
    Shared<MysqlDeadLetters>,
    Arc<MysqlJobState>,
    SystemClock,
>;
type Repairer = Reconciler<
    MysqlReconcileQueue,
    GitCli<FlatLocator>,
    FileRefLog<FlatLocator>,
    MysqlHistoryLookup,
    MysqlTransactional,
    SystemClock,
>;

fn pool(url: &Secret, size: u32, variable: &str) -> Result<MySqlPool, String> {
    // The error text could quote the URL; report only the variable.
    MySqlPoolOptions::new()
        .max_connections(size)
        .connect_lazy(url.expose())
        .map_err(|_| format!("{variable} is not a valid MySQL URL"))
}

fn retry(cfg: &Config) -> RetryPolicy {
    RetryPolicy { base: cfg.backoff_base, cap: cfg.backoff_cap, max_attempts: cfg.max_attempts }
}

fn relay(cfg: &Config, main: &MySqlPool, hooks: &MySqlPool, repos: &MySqlPool, codec: &Arc<AeadCodec>, queue: &Arc<MysqlDeliveryQueue>) -> Relay {
    let webhooks = cfg.consumers.webhooks.then(|| {
        let context = MysqlRepoContext {
            repos: MysqlRepoStore::new(Pools {
                repositories: repos.clone(),
                users: repos.clone(),
                configurations: repos.clone(),
                abilities: repos.clone(),
                ballast: repos.clone(),
            }),
            users: MysqlUserStore::new(UserPools { users: repos.clone(), ballast: repos.clone() }),
            base_url: cfg.web_base.clone().unwrap_or_default(),
        };
        Shared::new(OutboxConsumer {
            hooks: MysqlHookStore::with_codec(hooks.clone(), codec.clone()).with_users(repos.clone()),
            context,
            guids: DerivedGuids,
            queue: queue.clone(),
            processed: MysqlProcessedLog::new(hooks.clone()),
        })
    });
    let mut wc = WorkerConfig::new(cfg.worker_id.clone());
    wc.batch = cfg.batch;
    wc.concurrency = cfg.concurrency;
    wc.lease_ttl = cfg.lease_ttl;
    wc.retry = retry(cfg);
    wc.poll_interval = cfg.poll_interval;
    wc.shutdown_grace = cfg.shutdown_grace;
    OutboxWorker::new(
        Shared::new(MysqlTransactional::new(main.clone())),
        (Toggle(webhooks), Toggle(None)),
        Shared::new(MysqlDeadLetters::new(hooks.clone())),
        Arc::new(MysqlJobState::new(main.clone())),
        SystemClock,
        wc,
    )
}

fn deliverer(cfg: &Config, hooks: &MySqlPool, repos: &MySqlPool, codec: &Arc<AeadCodec>, queue: &Arc<MysqlDeliveryQueue>) -> Result<Deliverer, String> {
    let roots = match &cfg.webhooks_ca_file {
        Some(p) => Some(std::fs::read(p).map_err(|e| format!("GITVAULT_WEBHOOKS_CA_FILE: {}", e.kind()))?),
        None => None,
    };
    let sender = HttpsSender::new(roots.as_deref()).map_err(|e| format!("GITVAULT_WEBHOOKS_CA_FILE: {e}"))?;
    let mut config = DeliveryWorkerConfig::new(cfg.worker_id.clone());
    config.batch = cfg.webhooks_batch;
    config.retry.max_attempts = cfg.webhooks_max_attempts;
    config.lease = cfg.lease_ttl.max(cfg.webhooks_timeout * 3);
    config.poll_interval = cfg.poll_interval;
    config.shutdown_grace = cfg.shutdown_grace;
    Ok(DeliveryWorker {
        queue: queue.clone(),
        hooks: MysqlHooks(MysqlHookStore::with_codec(hooks.clone(), codec.clone()).with_users(repos.clone())),
        log: MysqlDeliveryLog::new(hooks.clone()),
        sender,
        resolver: SystemResolver,
        clock: SystemClock,
        policy: DeliveryPolicy { allow_loopback: cfg.allow_loopback, timeout: cfg.webhooks_timeout, ..DeliveryPolicy::default() },
        config,
        metrics: DeliveryMetrics::default(),
    })
}

fn repairer(cfg: &Config, main: &MySqlPool, root: &std::path::Path) -> Repairer {
    let metrics = Arc::new(ReconcileMetrics::default());
    let locator = FlatLocator::new(root);
    let mut rc = ReconcilerConfig::new(cfg.worker_id.clone());
    rc.lease_ttl = cfg.lease_ttl;
    rc.retry = retry(cfg);
    rc.poll_interval = cfg.poll_interval;
    Reconciler {
        queue: MysqlReconcileQueue::with_metrics(main.clone(), metrics.clone()),
        refs: GitCli::new(locator.clone()),
        reflog: FileRefLog::new(locator),
        history: MysqlHistoryLookup::new(main.clone()),
        tx: MysqlTransactional::new(main.clone()),
        clock: SystemClock,
        config: rc,
        metrics,
    }
}

async fn signals(shutdown: Shutdown) {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        let Ok(mut term) = signal(SignalKind::terminate()) else {
            let _ = tokio::signal::ctrl_c().await;
            shutdown.trigger();
            return;
        };
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = term.recv() => {}
        }
    }
    #[cfg(not(unix))]
    let _ = tokio::signal::ctrl_c().await;
    eprintln!("gitvault-worker: shutting down, finishing in-flight work");
    shutdown.trigger();
}

#[tokio::main]
async fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mode = match args.as_slice() {
        [] => Mode::Forever,
        [a] if a == "--once" => Mode::Once,
        _ => {
            eprintln!("usage: gitvault-worker [--once]");
            return ExitCode::from(2);
        }
    };
    let cfg = match Config::from_env() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("gitvault-worker: invalid configuration: {e}");
            return ExitCode::from(2);
        }
    };
    let pools = (|| {
        Ok::<_, String>((
            pool(&cfg.mysql_url, cfg.pool_size, "GITVAULT_MYSQL_URL")?,
            pool(&cfg.hooks_mysql_url, cfg.pool_size, "GITVAULT_HOOKS_MYSQL_URL")?,
            pool(&cfg.repositories_mysql_url, cfg.pool_size, "GITVAULT_REPOSITORIES_MYSQL_URL")?,
        ))
    })();
    let (main_pool, hooks_pool, repos_pool) = match pools {
        Ok(p) => p,
        Err(e) => {
            eprintln!("gitvault-worker: invalid configuration: {e}");
            return ExitCode::from(2);
        }
    };

    // A missing or unreadable keyring stops the worker before any work.
    let keyring = match &cfg.secrets_keyring {
        Some(path) => match Keyring::load(path) {
            Ok(k) => k,
            Err(e) => {
                eprintln!("gitvault-worker: invalid configuration: GITVAULT_SECRETS_KEYRING: {e}");
                return ExitCode::from(2);
            }
        },
        None => Keyring::ephemeral(),
    };
    let plaintext = if cfg.secrets_accept_plaintext { PlaintextReads::Accept } else { PlaintextReads::Refuse };
    let codec = Arc::new(AeadCodec::new(keyring, plaintext));
    let queue = Arc::new(MysqlDeliveryQueue::new(hooks_pool.clone()));
    let outbox = (cfg.consumers.webhooks || cfg.consumers.notify)
        .then(|| Arc::new(relay(&cfg, &main_pool, &hooks_pool, &repos_pool, &codec, &queue)));
    let delivery = match cfg.consumers.webhooks.then(|| deliverer(&cfg, &hooks_pool, &repos_pool, &codec, &queue)) {
        Some(Ok(d)) => Some(Arc::new(d)),
        Some(Err(e)) => {
            eprintln!("gitvault-worker: invalid configuration: {e}");
            return ExitCode::from(2);
        }
        None => None,
    };
    let reconciler = match (&cfg.git_root, cfg.consumers.reconcile) {
        (Some(root), true) => {
            let r = repairer(&cfg, &main_pool, root);
            if let Err(e) = r.refs.check_version().await {
                eprintln!("gitvault-worker: git is not usable: {e:?}");
                return ExitCode::from(1);
            }
            Some(r)
        }
        _ => None,
    };
    // No secret in this line: the worker id and switches only.
    eprintln!(
        "gitvault-worker: {} as {} (webhooks {}, reconcile {})",
        if mode == Mode::Once { "running once" } else { "starting" },
        cfg.worker_id,
        cfg.consumers.webhooks,
        reconciler.is_some(),
    );

    let shutdown = Shutdown::new();
    if mode == Mode::Forever {
        tokio::spawn(signals(shutdown.clone()));
    }
    match app::run(outbox.as_ref(), reconciler.as_ref(), delivery.as_ref(), mode, &shutdown).await {
        Ok(summary) => {
            if mode == Mode::Once {
                println!("{}", app::describe(&summary));
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("gitvault-worker: storage error: {e:?}");
            ExitCode::from(1)
        }
    }
}
