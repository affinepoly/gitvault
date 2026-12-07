//! The build worker: claims queued builds under leases and runs them.

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use gitvault_core::error::StorageError;
use gitvault_core::outbox::UnixMillis;
use gitvault_jobs::{Clock, RetryPolicy, Shutdown};
use tokio::task::JoinSet;

use super::queue::{BuildJob, BuildQueue};
use super::runner::{BuildRunner, JobOutcome};
use super::source::SourceTree;
use super::statuses::DeploymentStatuses;
use super::store::SiteStore;
use crate::ports::{PagesRepoFacts, PagesStore};

/// Something that runs one claimed job ([`BuildRunner`]).
pub trait RunJob: Send + Sync {
    /// Runs a job.
    ///
    /// # Parameters:
    /// - `job`: the claimed job.
    ///
    /// # Returns
    /// What happened.
    ///
    /// # Errors
    /// Storage failures; the worker retries the job.
    fn run_job<'a>(&'a self, job: &'a BuildJob) -> impl Future<Output = Result<JobOutcome, StorageError>> + Send + 'a;
}

impl<T: RunJob> RunJob for Arc<T> {
    fn run_job<'a>(&'a self, job: &'a BuildJob) -> impl Future<Output = Result<JobOutcome, StorageError>> + Send + 'a {
        (**self).run_job(job)
    }
}

impl<P, F, T, S, D, C> RunJob for BuildRunner<P, F, T, S, D, C>
where
    P: PagesStore,
    F: PagesRepoFacts,
    T: SourceTree,
    S: SiteStore,
    D: DeploymentStatuses,
    C: Clock,
{
    fn run_job<'a>(&'a self, job: &'a BuildJob) -> impl Future<Output = Result<JobOutcome, StorageError>> + Send + 'a {
        self.run(job)
    }
}

/// Worker settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuildWorkerConfig {
    /// Lease owner; unique per worker process.
    pub owner: String,
    /// How long a claim lasts. Longer than the build timeout, so a running
    /// build keeps its site; a crashed worker's job is claimed again after.
    pub lease: Duration,
    /// Jobs claimed (and built concurrently) per pass.
    pub batch: usize,
    /// Sleep between passes that found nothing.
    pub poll_interval: Duration,
    /// Backoff and attempt cap for jobs that fail on storage errors.
    pub retry: RetryPolicy,
}

impl BuildWorkerConfig {
    /// Defaults for a build timeout.
    ///
    /// # Parameters:
    /// - `owner`: the lease owner.
    /// - `build_timeout`: [`super::limits::BuildLimits::timeout`].
    ///
    /// # Returns
    /// A lease of the timeout plus two minutes, 4 concurrent builds, a
    /// one-second poll and 5 attempts.
    pub fn new(owner: impl Into<String>, build_timeout: Duration) -> Self {
        Self {
            owner: owner.into(),
            lease: build_timeout + Duration::from_secs(120),
            batch: 4,
            poll_interval: Duration::from_secs(1),
            retry: RetryPolicy { base: Duration::from_secs(5), cap: Duration::from_secs(300), max_attempts: 5 },
        }
    }
}

/// What one pass did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BuildTick {
    /// `(job id, outcome)` of the jobs that ran to an end.
    pub outcomes: Vec<(u64, JobOutcome)>,
    /// Jobs released for a later attempt.
    pub retried: Vec<u64>,
    /// Jobs given up after the attempt cap.
    pub dropped: Vec<u64>,
    /// Jobs whose lease was lost before they were completed.
    pub leases_lost: usize,
}

impl BuildTick {
    /// Whether the pass claimed anything.
    ///
    /// # Returns
    /// `true` when a job ran.
    pub fn worked(&self) -> bool {
        !(self.outcomes.is_empty() && self.retried.is_empty() && self.dropped.is_empty())
    }
}

/// Claims and runs builds (fundamental 08: leases, capped retries, no
/// silent discards: a job given up is logged).
pub struct BuildWorker<Q, R, C> {
    pub queue: Q,
    pub runner: R,
    pub clock: C,
    pub config: BuildWorkerConfig,
}

/// One job's end, as reported by its task.
enum Ended {
    Done(u64, JobOutcome, bool),
    Retried(u64, bool),
    Dropped(u64, bool),
}

impl<Q, R, C> BuildWorker<Q, R, C>
where
    Q: BuildQueue + 'static,
    R: RunJob + 'static,
    C: Clock + 'static,
{
    async fn one(self: Arc<Self>, job: BuildJob) -> Result<Ended, StorageError> {
        let owner = self.config.owner.as_str();
        match self.runner.run_job(&job).await {
            Ok(outcome) => {
                let kept = self.queue.complete(job.id, owner).await?;
                Ok(Ended::Done(job.id, outcome, kept))
            }
            Err(e) => {
                let attempts = job.attempts + 1;
                if self.config.retry.exhausted(attempts) {
                    eprintln!("gitvault-pages: build job {} for site {} given up after {attempts} attempts: {e:?}", job.id, job.request.page_id);
                    let kept = self.queue.complete(job.id, owner).await?;
                    return Ok(Ended::Dropped(job.id, kept));
                }
                let delay = self.config.retry.delay(attempts, job.id ^ self.clock.now().0);
                let due = UnixMillis(self.clock.now().0.saturating_add(delay.as_millis() as u64));
                let kept = self.queue.retry(job.id, owner, attempts, due).await?;
                Ok(Ended::Retried(job.id, kept))
            }
        }
    }

    /// One pass: claims up to `batch` jobs and runs them concurrently.
    ///
    /// # Returns
    /// What the pass did.
    ///
    /// # Errors
    /// When the queue cannot be read or updated.
    pub async fn tick(self: &Arc<Self>) -> Result<BuildTick, StorageError> {
        let c = &self.config;
        let jobs = self.queue.claim(&c.owner, self.clock.now(), c.lease, c.batch.max(1)).await?;
        let mut set = JoinSet::new();
        for job in jobs {
            set.spawn(self.clone().one(job));
        }
        let mut tick = BuildTick::default();
        let mut first_error = None;
        while let Some(joined) = set.join_next().await {
            let ended = match joined {
                Ok(Ok(e)) => e,
                Ok(Err(e)) => {
                    first_error.get_or_insert(e);
                    continue;
                }
                // A panicking build leaves its job leased; it runs again after the lease.
                Err(_) => continue,
            };
            let kept = match ended {
                Ended::Done(id, outcome, kept) => {
                    tick.outcomes.push((id, outcome));
                    kept
                }
                Ended::Retried(id, kept) => {
                    tick.retried.push(id);
                    kept
                }
                Ended::Dropped(id, kept) => {
                    tick.dropped.push(id);
                    kept
                }
            };
            if !kept {
                tick.leases_lost += 1;
            }
        }
        tick.outcomes.sort_by_key(|(id, _)| *id);
        match first_error {
            Some(e) => Err(e),
            None => Ok(tick),
        }
    }

    /// Runs passes until one claims nothing (jobs backing off stay queued).
    ///
    /// # Parameters:
    /// - `shutdown`: stops between passes when triggered.
    ///
    /// # Returns
    /// Everything the passes did.
    ///
    /// # Errors
    /// When the queue fails.
    pub async fn drain(self: &Arc<Self>, shutdown: &Shutdown) -> Result<BuildTick, StorageError> {
        let mut all = BuildTick::default();
        while !shutdown.requested() {
            let t = self.tick().await?;
            if !t.worked() {
                break;
            }
            all.outcomes.extend(t.outcomes);
            all.retried.extend(t.retried);
            all.dropped.extend(t.dropped);
            all.leases_lost += t.leases_lost;
        }
        Ok(all)
    }

    /// Runs until shutdown, sleeping `poll_interval` when idle. Queue
    /// errors are logged and retried after the interval.
    ///
    /// # Parameters:
    /// - `shutdown`: stops the loop.
    pub async fn run(self: Arc<Self>, shutdown: Shutdown) {
        while !shutdown.requested() {
            let idle = match self.tick().await {
                Ok(t) => !t.worked(),
                Err(e) => {
                    eprintln!("gitvault-pages: build queue: {e:?}");
                    true
                }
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
