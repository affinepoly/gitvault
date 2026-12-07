//! The processing worker: claims queued uploads under a lease (one per
//! repository at a time), processes them ([`SarifIngest`]), and retries
//! storage failures with capped exponential backoff and jitter. When the
//! retries run out the upload is marked failed, so its status never stays
//! pending. Runs in `gitvault-worker`, or in the server for development.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use gitvault_core::outbox::UnixMillis;
use gitvault_core::StorageError;
use gitvault_jobs::retry::entropy;
use gitvault_jobs::{Clock, RetryPolicy, Shutdown};

use crate::ingest::{IngestOutcome, SarifIngest};
use crate::ports::{CodeScanningEnv, SarifJob, SarifJobQueue};

/// Worker settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SarifWorkerConfig {
    /// The lease owner id (unique per process).
    pub owner: String,
    /// Jobs claimed per tick.
    pub batch: usize,
    /// How long a claim lasts.
    pub lease: Duration,
    /// Backoff and attempt cap.
    pub retry: RetryPolicy,
    /// Sleep between empty ticks.
    pub poll_interval: Duration,
}

impl SarifWorkerConfig {
    /// Defaults: 4 jobs per tick, 5-minute leases (large files take a while
    /// to parse), 5 attempts from 10 s to 10 min apart, 500 ms polling.
    ///
    /// # Parameters:
    /// - `owner`: the lease owner id.
    ///
    /// # Returns
    /// The settings.
    pub fn new(owner: impl Into<String>) -> Self {
        Self {
            owner: owner.into(),
            batch: 4,
            lease: Duration::from_secs(300),
            retry: RetryPolicy { base: Duration::from_secs(10), cap: Duration::from_secs(600), max_attempts: 5 },
            poll_interval: Duration::from_millis(500),
        }
    }
}

/// What happened to one job.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SarifJobOutcome {
    /// Analyses created.
    Processed,
    /// The document was refused; the upload is failed.
    Rejected,
    /// Nothing to do (already processed or gone).
    Skipped,
    /// A storage failure; retried later.
    Retried,
    /// Retries ran out; the upload is failed.
    GaveUp,
    /// The lease expired before the job finished.
    LeaseLost,
}

/// One tick's outcomes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SarifTick {
    /// `(job id, outcome)`.
    pub jobs: Vec<(u64, SarifJobOutcome)>,
}

impl SarifTick {
    /// How many jobs had an outcome.
    ///
    /// # Parameters:
    /// - `outcome`: the outcome.
    ///
    /// # Returns
    /// The count.
    pub fn count(&self, outcome: SarifJobOutcome) -> usize {
        self.jobs.iter().filter(|(_, o)| *o == outcome).count()
    }
}

/// Counters.
#[derive(Debug, Default)]
pub struct SarifWorkerMetrics {
    /// Jobs claimed.
    pub claimed: AtomicU64,
    /// Jobs processed.
    pub processed: AtomicU64,
    /// Jobs retried.
    pub retried: AtomicU64,
    /// Uploads failed.
    pub failed: AtomicU64,
}

/// The worker.
pub struct SarifWorker<E, C> {
    /// The engine's environment.
    pub env: Arc<E>,
    /// The clock.
    pub clock: C,
    /// Settings.
    pub config: SarifWorkerConfig,
    /// Counters.
    pub metrics: SarifWorkerMetrics,
}

impl<E: CodeScanningEnv, C: Clock + 'static> SarifWorker<E, C> {
    /// A worker.
    ///
    /// # Parameters:
    /// - `env`: the engine's environment.
    /// - `clock`: the clock.
    /// - `config`: settings.
    ///
    /// # Returns
    /// The worker.
    pub fn new(env: Arc<E>, clock: C, config: SarifWorkerConfig) -> Self {
        Self { env, clock, config, metrics: SarifWorkerMetrics::default() }
    }

    /// Claims and processes one batch.
    ///
    /// # Returns
    /// The outcomes.
    ///
    /// # Errors
    /// When the queue cannot be read.
    pub async fn tick(&self) -> Result<SarifTick, StorageError> {
        let now = self.clock.now();
        let jobs = self.env.queue().claim(&self.config.owner, now, self.config.lease, self.config.batch.max(1)).await?;
        self.metrics.claimed.fetch_add(jobs.len() as u64, Ordering::Relaxed);
        let mut tick = SarifTick::default();
        for job in jobs {
            let id = job.id;
            if let Ok(outcome) = self.process(job).await {
                tick.jobs.push((id, outcome));
            }
            // A storage error while finishing: the lease expires and the job
            // runs again.
        }
        Ok(tick)
    }

    async fn process(&self, job: SarifJob) -> Result<SarifJobOutcome, StorageError> {
        let now_s = self.clock.now().0 / 1000;
        let ingest = SarifIngest { env: &*self.env };
        let outcome = match ingest.process(job.repo, &job.sarif_id, now_s).await {
            Ok(IngestOutcome::Complete(_)) => {
                self.metrics.processed.fetch_add(1, Ordering::Relaxed);
                SarifJobOutcome::Processed
            }
            Ok(IngestOutcome::Failed(_)) => {
                self.metrics.failed.fetch_add(1, Ordering::Relaxed);
                SarifJobOutcome::Rejected
            }
            Ok(IngestOutcome::Skipped) => SarifJobOutcome::Skipped,
            Err(_) => {
                let failures = job.failures.saturating_add(1);
                if !self.config.retry.exhausted(failures) {
                    let delay = self.config.retry.delay(failures, entropy(job.id, failures));
                    let due = UnixMillis(self.clock.now().0.saturating_add(delay.as_millis() as u64));
                    return if self.env.queue().retry(job.id, &self.config.owner, failures, due).await? {
                        self.metrics.retried.fetch_add(1, Ordering::Relaxed);
                        Ok(SarifJobOutcome::Retried)
                    } else {
                        Ok(SarifJobOutcome::LeaseLost)
                    };
                }
                ingest.give_up(job.repo, &job.sarif_id).await?;
                self.metrics.failed.fetch_add(1, Ordering::Relaxed);
                SarifJobOutcome::GaveUp
            }
        };
        if self.env.queue().complete(job.id, &self.config.owner).await? {
            Ok(outcome)
        } else {
            Ok(SarifJobOutcome::LeaseLost)
        }
    }

    /// Ticks until nothing is due (for `--once` and tests).
    ///
    /// # Parameters:
    /// - `shutdown`: stops between ticks.
    ///
    /// # Returns
    /// Every outcome.
    ///
    /// # Errors
    /// When the queue cannot be read.
    pub async fn drain(&self, shutdown: &Shutdown) -> Result<SarifTick, StorageError> {
        let mut all = SarifTick::default();
        while !shutdown.requested() {
            let t = self.tick().await?;
            if t.jobs.is_empty() {
                break;
            }
            all.jobs.extend(t.jobs);
        }
        Ok(all)
    }

    /// Ticks until shutdown, sleeping when idle.
    ///
    /// # Parameters:
    /// - `shutdown`: stops the loop.
    pub async fn run(self: Arc<Self>, shutdown: Shutdown) {
        while !shutdown.requested() {
            let idle = match self.tick().await {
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
