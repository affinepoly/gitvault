//! The delivery worker: claims queued deliveries under a lease, sends them
//! with the hook's current config, records every attempt in the delivery
//! log, and retries transient failures with capped exponential backoff and
//! jitter (`gitvault_jobs::RetryPolicy`).
//!
//! Legacy Hookshot sends one attempt per delivery and leaves retries to the
//! user ("Redeliver"); this worker additionally retries failures that a
//! later attempt may fix (no connection, timeouts, TLS errors, DNS
//! failures, 408, 429 and 5xx), up to the policy's attempt cap. Each
//! attempt is a row in the delivery log with the same guid, as a manual
//! redelivery would be. Refused URLs and addresses are never retried.

use std::future::Future;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use gitvault_core::outbox::UnixMillis;
use gitvault_core::StorageError;
use gitvault_jobs::retry::entropy;
use gitvault_jobs::{Clock, RetryPolicy, Shutdown};

use crate::consumer::DeliveryLog;
use crate::delivery::{self, DeliveryPolicy, HttpSender, Resolver};
use crate::hook::Hook;
use crate::queue::{DeliveryJob, DeliveryQueue};

/// Loads a hook by id with its current, decrypted config.
pub trait HookLookup: Send + Sync {
    /// The hook.
    ///
    /// # Parameters:
    /// - `id`: the hook id.
    ///
    /// # Returns
    /// The hook, or `None` when it was deleted.
    ///
    /// # Errors
    /// On storage failure (including a config value that does not decrypt).
    fn hook(&self, id: u64) -> impl Future<Output = Result<Option<Hook>, StorageError>> + Send + '_;
}

/// Worker settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeliveryWorkerConfig {
    /// This worker's id, the lease owner.
    pub owner: String,
    /// Jobs claimed per pass (and sent concurrently).
    pub batch: usize,
    /// How long a claim lasts; longer than a send can take.
    pub lease: Duration,
    /// Backoff and the attempt cap.
    pub retry: RetryPolicy,
    /// Sleep between passes that found nothing.
    pub poll_interval: Duration,
    /// How long in-flight sends may run after shutdown is requested.
    pub shutdown_grace: Duration,
}

impl DeliveryWorkerConfig {
    /// Defaults for a worker id: 16 jobs a pass, a 60 s lease (the send
    /// timeout is 10 s), 5 attempts backing off from 10 s to 10 minutes,
    /// 500 ms polls, 30 s grace.
    ///
    /// # Parameters:
    /// - `owner`: the worker id.
    ///
    /// # Returns
    /// The settings.
    pub fn new(owner: impl Into<String>) -> Self {
        Self {
            owner: owner.into(),
            batch: 16,
            lease: Duration::from_secs(60),
            retry: RetryPolicy { base: Duration::from_secs(10), cap: Duration::from_secs(600), max_attempts: 5 },
            poll_interval: Duration::from_millis(500),
            shutdown_grace: Duration::from_secs(30),
        }
    }
}

/// Counters, monotonic since start.
#[derive(Debug, Default)]
pub struct DeliveryMetrics {
    /// Jobs claimed.
    pub claimed: AtomicU64,
    /// Attempts answered with a 2xx.
    pub succeeded: AtomicU64,
    /// Attempts that failed and were scheduled again.
    pub retried: AtomicU64,
    /// Jobs given up: a final failure, or the attempt cap.
    pub failed: AtomicU64,
    /// Jobs dropped because the hook is gone or inactive.
    pub skipped: AtomicU64,
    /// Jobs whose lease was lost before they finished.
    pub lease_lost: AtomicU64,
}

/// A copy of [`DeliveryMetrics`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DeliveryMetricsSnapshot {
    /// See [`DeliveryMetrics::claimed`].
    pub claimed: u64,
    /// See [`DeliveryMetrics::succeeded`].
    pub succeeded: u64,
    /// See [`DeliveryMetrics::retried`].
    pub retried: u64,
    /// See [`DeliveryMetrics::failed`].
    pub failed: u64,
    /// See [`DeliveryMetrics::skipped`].
    pub skipped: u64,
    /// See [`DeliveryMetrics::lease_lost`].
    pub lease_lost: u64,
}

impl DeliveryMetrics {
    /// The current values.
    ///
    /// # Returns
    /// A snapshot.
    pub fn snapshot(&self) -> DeliveryMetricsSnapshot {
        let l = |c: &AtomicU64| c.load(Ordering::Relaxed);
        DeliveryMetricsSnapshot {
            claimed: l(&self.claimed),
            succeeded: l(&self.succeeded),
            retried: l(&self.retried),
            failed: l(&self.failed),
            skipped: l(&self.skipped),
            lease_lost: l(&self.lease_lost),
        }
    }
}

/// What happened to one job.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JobOutcome {
    /// Sent, 2xx.
    Succeeded,
    /// Failed; another attempt is scheduled.
    Retried,
    /// Failed for good.
    Failed,
    /// The hook is gone or inactive; nothing was sent.
    Skipped,
    /// Another worker owns the job now.
    LeaseLost,
}

/// What one pass did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeliveryTick {
    /// `(queue id, outcome)` per claimed job.
    pub jobs: Vec<(u64, JobOutcome)>,
}

impl DeliveryTick {
    /// How many jobs ended with `outcome`.
    ///
    /// # Parameters:
    /// - `outcome`: the outcome to count.
    ///
    /// # Returns
    /// The count.
    pub fn count(&self, outcome: JobOutcome) -> usize {
        self.jobs.iter().filter(|(_, o)| *o == outcome).count()
    }
}

/// Sends queued deliveries. Share it in an `Arc`; several workers (in one
/// process or many) may run over the same queue.
pub struct DeliveryWorker<Q, H, L, S, R, C> {
    /// The queue.
    pub queue: Q,
    /// Hooks by id.
    pub hooks: H,
    /// The delivery log.
    pub log: L,
    /// HTTP.
    pub sender: S,
    /// DNS.
    pub resolver: R,
    /// Time.
    pub clock: C,
    /// Timeouts, limits, loopback.
    pub policy: DeliveryPolicy,
    /// Worker settings.
    pub config: DeliveryWorkerConfig,
    /// Counters.
    pub metrics: DeliveryMetrics,
}

impl<Q, H, L, S, R, C> DeliveryWorker<Q, H, L, S, R, C>
where
    Q: DeliveryQueue + 'static,
    H: HookLookup + 'static,
    L: DeliveryLog + Send + Sync + 'static,
    S: HttpSender + Send + Sync + 'static,
    R: Resolver + Send + Sync + 'static,
    C: Clock + 'static,
{
    /// One pass: claims due jobs and sends them concurrently.
    ///
    /// # Returns
    /// What happened to each job.
    ///
    /// # Errors
    /// When the queue cannot be read. A job whose hook or log write fails
    /// keeps its lease and is claimed again after it expires.
    pub async fn tick(self: &Arc<Self>) -> Result<DeliveryTick, StorageError> {
        self.tick_until(None).await
    }

    async fn tick_until(self: &Arc<Self>, shutdown: Option<&Shutdown>) -> Result<DeliveryTick, StorageError> {
        let now = self.clock.now();
        let jobs = self.queue.claim(&self.config.owner, now, self.config.lease, self.config.batch.max(1)).await?;
        self.metrics.claimed.fetch_add(jobs.len() as u64, Ordering::Relaxed);
        let mut set = tokio::task::JoinSet::new();
        for job in jobs {
            let me = self.clone();
            set.spawn(async move {
                let id = job.id;
                (id, me.process(job).await)
            });
        }
        let mut tick = DeliveryTick::default();
        let deadline = std::pin::pin!(async {
            match shutdown {
                Some(s) => {
                    s.wait().await;
                    tokio::time::sleep(self.config.shutdown_grace).await;
                }
                None => std::future::pending::<()>().await,
            }
        });
        let mut deadline = deadline;
        loop {
            tokio::select! {
                next = set.join_next() => match next {
                    Some(Ok((id, Ok(outcome)))) => tick.jobs.push((id, outcome)),
                    // A storage error or a panic: the lease expires and the job is retried.
                    Some(Ok((_, Err(_)))) | Some(Err(_)) => {}
                    None => break,
                },
                _ = &mut deadline => {
                    // Grace is over: abandon in-flight sends; their leases expire.
                    set.abort_all();
                    break;
                }
            }
        }
        Ok(tick)
    }

    async fn process(&self, job: DeliveryJob) -> Result<JobOutcome, StorageError> {
        let owner = &self.config.owner;
        let hook = self.hooks.hook(job.hook_id).await?;
        let Some(hook) = hook.filter(|h| h.active || job.redelivery || job.envelope.event == "ping") else {
            self.metrics.skipped.fetch_add(1, Ordering::Relaxed);
            return self.finish(job.id, JobOutcome::Skipped).await;
        };
        let attempt = delivery::attempt(&hook, &job.envelope, job.redelivery, &self.sender, &self.resolver, &self.policy).await;
        self.log.record(&job.envelope, &attempt.record).await.map_err(StorageError::Other)?;
        if attempt.record.succeeded() {
            self.metrics.succeeded.fetch_add(1, Ordering::Relaxed);
            return self.finish(job.id, JobOutcome::Succeeded).await;
        }
        let failures = job.failures.saturating_add(1);
        if !attempt.retryable || self.config.retry.exhausted(failures) {
            self.metrics.failed.fetch_add(1, Ordering::Relaxed);
            return self.finish(job.id, JobOutcome::Failed).await;
        }
        let delay = self.config.retry.delay(failures, entropy(job.id, failures));
        let due = UnixMillis(self.clock.now().0.saturating_add(delay.as_millis() as u64));
        if self.queue.retry(job.id, owner, failures, due).await? {
            self.metrics.retried.fetch_add(1, Ordering::Relaxed);
            Ok(JobOutcome::Retried)
        } else {
            self.metrics.lease_lost.fetch_add(1, Ordering::Relaxed);
            Ok(JobOutcome::LeaseLost)
        }
    }

    async fn finish(&self, id: u64, outcome: JobOutcome) -> Result<JobOutcome, StorageError> {
        if self.queue.complete(id, &self.config.owner).await? {
            Ok(outcome)
        } else {
            self.metrics.lease_lost.fetch_add(1, Ordering::Relaxed);
            Ok(JobOutcome::LeaseLost)
        }
    }

    /// Works until a pass claims nothing (jobs backing off stay queued).
    ///
    /// # Parameters:
    /// - `shutdown`: stops early when triggered.
    ///
    /// # Returns
    /// Every job's outcome.
    ///
    /// # Errors
    /// When the queue cannot be read.
    pub async fn drain(self: &Arc<Self>, shutdown: &Shutdown) -> Result<DeliveryTick, StorageError> {
        let mut all = DeliveryTick::default();
        while !shutdown.requested() {
            let t = self.tick_until(Some(shutdown)).await?;
            if t.jobs.is_empty() {
                break;
            }
            all.jobs.extend(t.jobs);
        }
        Ok(all)
    }

    /// Works until shutdown, then lets in-flight sends finish (up to the
    /// grace period) and returns.
    ///
    /// # Parameters:
    /// - `shutdown`: the shutdown signal.
    pub async fn run(self: Arc<Self>, shutdown: Shutdown) {
        while !shutdown.requested() {
            let idle = match self.tick_until(Some(&shutdown)).await {
                Ok(t) => t.jobs.is_empty(),
                Err(_) => true,
            };
            if idle {
                tokio::select! {
                    _ = tokio::time::sleep(self.config.poll_interval) => {}
                    _ = shutdown.wait() => {}
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::delivery::testing::{public, FakeSender};
    use crate::delivery::{HttpResponse, SendError};
    use crate::events::TargetKind;
    use crate::hook::HookTarget;
    use crate::log::MemDeliveryLog;
    use crate::payload::Envelope;
    use crate::queue::{MemDeliveryQueue, NewDelivery};
    use gitvault_jobs::ManualClock;
    use serde_json::json;
    use std::collections::HashMap;
    use std::sync::Mutex;

    #[derive(Default)]
    struct Hooks(Mutex<HashMap<u64, Hook>>);
    impl HookLookup for Hooks {
        fn hook(&self, id: u64) -> impl Future<Output = Result<Option<Hook>, StorageError>> + Send + '_ {
            std::future::ready(Ok(self.0.lock().unwrap().get(&id).cloned()))
        }
    }

    type W = DeliveryWorker<Arc<MemDeliveryQueue>, Hooks, Arc<MemDeliveryLog>, FakeSender, crate::delivery::testing::FakeResolver, Arc<ManualClock>>;

    fn worker(owner: &str, queue: Arc<MemDeliveryQueue>, clock: Arc<ManualClock>) -> Arc<W> {
        let hooks = Hooks::default();
        let mut h = Hook::new_web(HookTarget { kind: TargetKind::Repository, id: 1 }, "https://example.com/hook", &["push"]);
        h.id = Some(9);
        h.set_config("secret", "s");
        hooks.0.lock().unwrap().insert(9, h);
        let mut config = DeliveryWorkerConfig::new(owner);
        config.retry = RetryPolicy { base: Duration::from_secs(1), cap: Duration::from_secs(4), max_attempts: 3 };
        Arc::new(DeliveryWorker {
            queue,
            hooks,
            log: Arc::new(MemDeliveryLog::default()),
            sender: FakeSender::default(),
            resolver: public(),
            clock,
            policy: DeliveryPolicy::default(),
            config,
            metrics: DeliveryMetrics::default(),
        })
    }

    fn env(guid: &str) -> Envelope {
        Envelope { event: "push".into(), action: None, guid: guid.into(), payload: json!({"a": 1}) }
    }

    #[tokio::test]
    async fn retries_with_backoff_then_gives_up() {
        let q = Arc::new(MemDeliveryQueue::default());
        let clock = Arc::new(ManualClock::at(1_000_000));
        let w = worker("w1", q.clone(), clock.clone());
        *w.sender.response.lock().unwrap() = Some(Ok(HttpResponse { status: 503, headers: vec![], body: vec![] }));
        q.enqueue(NewDelivery { hook_id: 9, envelope: env("g"), redelivery: false }, clock.now()).await.unwrap();

        assert_eq!(w.tick().await.unwrap().count(JobOutcome::Retried), 1);
        // Backing off: nothing due yet.
        assert!(w.tick().await.unwrap().jobs.is_empty());
        clock.advance(Duration::from_secs(1));
        assert_eq!(w.tick().await.unwrap().count(JobOutcome::Retried), 1);
        clock.advance(Duration::from_secs(2));
        assert_eq!(w.tick().await.unwrap().count(JobOutcome::Failed), 1);
        assert!(q.is_empty());
        let log = w.log.all();
        assert_eq!(log.len(), 3, "every attempt is logged");
        assert!(log.iter().all(|r| r.record.guid == "g" && r.record.status_code == 503));
        assert_eq!(w.metrics.snapshot().retried, 2);
    }

    #[tokio::test]
    async fn final_failures_and_deleted_hooks_are_not_retried() {
        let q = Arc::new(MemDeliveryQueue::default());
        let clock = Arc::new(ManualClock::at(0));
        let w = worker("w1", q.clone(), clock.clone());
        *w.sender.response.lock().unwrap() = Some(Ok(HttpResponse { status: 404, headers: vec![], body: vec![] }));
        q.enqueue(NewDelivery { hook_id: 9, envelope: env("a"), redelivery: false }, clock.now()).await.unwrap();
        q.enqueue(NewDelivery { hook_id: 77, envelope: env("b"), redelivery: false }, clock.now()).await.unwrap();
        let t = w.tick().await.unwrap();
        assert_eq!((t.count(JobOutcome::Failed), t.count(JobOutcome::Skipped)), (1, 1));
        assert!(q.is_empty());
        assert_eq!(w.sender.sent.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn transport_errors_retry_and_success_completes() {
        let q = Arc::new(MemDeliveryQueue::default());
        let clock = Arc::new(ManualClock::at(0));
        let w = worker("w1", q.clone(), clock.clone());
        *w.sender.response.lock().unwrap() = Some(Err(SendError::Timeout));
        q.enqueue(NewDelivery { hook_id: 9, envelope: env("a"), redelivery: false }, clock.now()).await.unwrap();
        assert_eq!(w.tick().await.unwrap().count(JobOutcome::Retried), 1);
        *w.sender.response.lock().unwrap() = None;
        clock.advance(Duration::from_secs(10));
        assert_eq!(w.tick().await.unwrap().count(JobOutcome::Succeeded), 1);
        let sent = w.sender.sent.lock().unwrap();
        let sig = sent[1].headers.iter().find(|(k, _)| k == "X-Hub-Signature-256").unwrap();
        assert!(crate::signature::verify_sha256(b"s", &sent[1].body, &sig.1));
    }

    #[tokio::test]
    async fn two_workers_share_a_queue_without_double_sends() {
        let q = Arc::new(MemDeliveryQueue::default());
        let clock = Arc::new(ManualClock::at(0));
        let a = worker("a", q.clone(), clock.clone());
        let b = worker("b", q.clone(), clock.clone());
        for i in 0..20 {
            q.enqueue(NewDelivery { hook_id: 9, envelope: env(&format!("g{i}")), redelivery: false }, clock.now()).await.unwrap();
        }
        let shutdown = Shutdown::new();
        let (ra, rb) = tokio::join!(a.drain(&shutdown), b.drain(&shutdown));
        let (ra, rb) = (ra.unwrap(), rb.unwrap());
        assert_eq!(ra.jobs.len() + rb.jobs.len(), 20);
        assert_eq!(a.sender.sent.lock().unwrap().len() + b.sender.sent.lock().unwrap().len(), 20);
        assert!(q.is_empty());
    }

    #[tokio::test]
    async fn run_stops_on_shutdown() {
        let q = Arc::new(MemDeliveryQueue::default());
        let w = worker("w", q.clone(), Arc::new(ManualClock::at(0)));
        let shutdown = Shutdown::new();
        let task = tokio::spawn(w.clone().run(shutdown.clone()));
        q.enqueue(NewDelivery { hook_id: 9, envelope: env("x"), redelivery: false }, UnixMillis(0)).await.unwrap();
        for _ in 0..100 {
            if q.is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        shutdown.trigger();
        tokio::time::timeout(Duration::from_secs(5), task).await.unwrap().unwrap();
        assert!(q.is_empty());
    }
}
