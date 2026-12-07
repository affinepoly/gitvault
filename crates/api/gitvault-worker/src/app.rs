//! Runs the configured services, once (`--once`) or until shutdown.

use std::future::Future;
use std::sync::Arc;

use gitvault_core::outbox::{DeadLetters, Handlers, OutboxSource};
use gitvault_core::ports::{RefStore, Transactional};
use gitvault_core::StorageError;
use gitvault_jobs::reconcile::{HistoryLookup, ReconcileReport, ReconcileStore, Reconciler, RefLog};
use gitvault_jobs::{AttemptStore, Clock, LeaseStore, OutboxWorker, Shutdown, TickReport};
use gitvault_code_scanning::ports::CodeScanningEnv;
use gitvault_code_scanning::worker::{SarifTick, SarifWorker};
use gitvault_pages::engine::queue::BuildQueue;
use gitvault_pages::engine::worker::{BuildTick, BuildWorker, RunJob};
use gitvault_webhooks::consumer::DeliveryLog;
use gitvault_webhooks::delivery::{HttpSender, Resolver};
use gitvault_webhooks::queue::DeliveryQueue;
use gitvault_webhooks::worker::{DeliveryTick, DeliveryWorker, HookLookup};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Work until nothing is left that can run now, then return.
    Once,
    /// Work until shutdown.
    Forever,
}

/// A background service the binary runs.
pub trait Service {
    type Report;
    fn once<'a>(&'a self, shutdown: &'a Shutdown) -> impl Future<Output = Result<Self::Report, StorageError>> + 'a;
    fn forever(&self, shutdown: Shutdown) -> impl Future<Output = ()> + '_;
}

impl<S, H, D, J, C> Service for Arc<OutboxWorker<S, H, D, J, C>>
where
    S: OutboxSource + Send + Sync + 'static,
    H: Handlers + Send + Sync + 'static,
    D: DeadLetters + Send + Sync + 'static,
    J: LeaseStore + AttemptStore + Send + Sync + 'static,
    C: Clock + 'static,
{
    type Report = TickReport;
    fn once<'a>(&'a self, shutdown: &'a Shutdown) -> impl Future<Output = Result<TickReport, StorageError>> + 'a {
        self.drain(shutdown)
    }
    fn forever(&self, shutdown: Shutdown) -> impl Future<Output = ()> + '_ {
        self.clone().run(shutdown)
    }
}

impl<Q, R, L, Hs, T, C> Service for Reconciler<Q, R, L, Hs, T, C>
where
    Q: ReconcileStore + Sync,
    R: RefStore + Sync,
    L: RefLog + Sync,
    Hs: HistoryLookup + Sync,
    T: Transactional + Sync,
    C: Clock,
{
    type Report = ReconcileReport;
    fn once<'a>(&'a self, shutdown: &'a Shutdown) -> impl Future<Output = Result<ReconcileReport, StorageError>> + 'a {
        self.drain(shutdown)
    }
    fn forever(&self, shutdown: Shutdown) -> impl Future<Output = ()> + '_ {
        self.run(shutdown)
    }
}

impl<Q, H, L, S, R, C> Service for Arc<DeliveryWorker<Q, H, L, S, R, C>>
where
    Q: DeliveryQueue + 'static,
    H: HookLookup + 'static,
    L: DeliveryLog + Send + Sync + 'static,
    S: HttpSender + Send + Sync + 'static,
    R: Resolver + Send + Sync + 'static,
    C: Clock + 'static,
{
    type Report = DeliveryTick;
    fn once<'a>(&'a self, shutdown: &'a Shutdown) -> impl Future<Output = Result<DeliveryTick, StorageError>> + 'a {
        self.drain(shutdown)
    }
    fn forever(&self, shutdown: Shutdown) -> impl Future<Output = ()> + '_ {
        self.clone().run(shutdown)
    }
}

/// The Pages build worker (`gitvault_pages::engine::worker`). Not wired in
/// `main.rs` until the Pages stores have MySQL adapters (`config` refuses
/// the `pages` consumer).
impl<Q, R, C> Service for Arc<BuildWorker<Q, R, C>>
where
    Q: BuildQueue + 'static,
    R: RunJob + 'static,
    C: Clock + 'static,
{
    type Report = BuildTick;
    fn once<'a>(&'a self, shutdown: &'a Shutdown) -> impl Future<Output = Result<BuildTick, StorageError>> + 'a {
        self.drain(shutdown)
    }
    fn forever(&self, shutdown: Shutdown) -> impl Future<Output = ()> + '_ {
        self.clone().run(shutdown)
    }
}

/// The SARIF processing worker (`gitvault_code_scanning::worker`). Not
/// wired in `main.rs` until the code scanning stores have MySQL adapters
/// (`config` refuses the `code-scanning` consumer); the server processes
/// uploads in process meanwhile.
impl<E, C> Service for Arc<SarifWorker<E, C>>
where
    E: CodeScanningEnv + 'static,
    C: Clock + 'static,
{
    type Report = SarifTick;
    fn once<'a>(&'a self, shutdown: &'a Shutdown) -> impl Future<Output = Result<SarifTick, StorageError>> + 'a {
        self.drain(shutdown)
    }
    fn forever(&self, shutdown: Shutdown) -> impl Future<Output = ()> + '_ {
        self.clone().run(shutdown)
    }
}

/// A service slot that is not configured (for `None` arguments of [`run`]).
pub struct Idle;

impl Service for Idle {
    type Report = DeliveryTick;
    fn once<'a>(&'a self, _shutdown: &'a Shutdown) -> impl Future<Output = Result<DeliveryTick, StorageError>> + 'a {
        std::future::ready(Ok(DeliveryTick::default()))
    }
    fn forever(&self, _shutdown: Shutdown) -> impl Future<Output = ()> + '_ {
        std::future::ready(())
    }
}

/// What a `--once` run did.
#[derive(Debug)]
pub struct Summary<A, B, D = DeliveryTick> {
    pub outbox: Option<A>,
    pub reconcile: Option<B>,
    pub delivery: Option<D>,
}

async fn maybe_once<X: Service>(s: Option<&X>, shutdown: &Shutdown) -> Result<Option<X::Report>, StorageError> {
    match s {
        Some(s) => s.once(shutdown).await.map(Some),
        None => Ok(None),
    }
}

async fn maybe_forever<X: Service>(s: Option<&X>, shutdown: Shutdown) {
    if let Some(s) = s {
        s.forever(shutdown).await;
    }
}

/// Runs the services side by side. In `Forever` mode this returns after
/// `shutdown` is triggered and every service has finished its in-flight
/// work; the summary is then empty. In `Once` mode the delivery worker
/// runs after the relay, so deliveries the relay queued are sent too.
pub async fn run<A: Service, B: Service, D: Service>(
    outbox: Option<&A>,
    reconcile: Option<&B>,
    delivery: Option<&D>,
    mode: Mode,
    shutdown: &Shutdown,
) -> Result<Summary<A::Report, B::Report, D::Report>, StorageError> {
    match mode {
        Mode::Once => {
            let (a, b) = tokio::join!(maybe_once(outbox, shutdown), maybe_once(reconcile, shutdown));
            let d = maybe_once(delivery, shutdown).await;
            Ok(Summary { outbox: a?, reconcile: b?, delivery: d? })
        }
        Mode::Forever => {
            tokio::join!(
                maybe_forever(outbox, shutdown.clone()),
                maybe_forever(reconcile, shutdown.clone()),
                maybe_forever(delivery, shutdown.clone())
            );
            Ok(Summary { outbox: None, reconcile: None, delivery: None })
        }
    }
}

/// One line for stdout after `--once`.
pub fn describe(summary: &Summary<TickReport, ReconcileReport>) -> String {
    let mut parts = Vec::new();
    if let Some(o) = &summary.outbox {
        parts.push(format!(
            "outbox: published={} dead_lettered={} retried={} lease_conflicts={}",
            o.published.len(),
            o.dead_lettered.len(),
            o.retried.len(),
            o.lease_conflicts
        ));
    }
    if let Some(r) = &summary.reconcile {
        parts.push(format!("reconcile: repaired={} retried={} dead={}", r.repaired.len(), r.retried.len(), r.dead.len()));
    }
    if let Some(d) = &summary.delivery {
        use gitvault_webhooks::worker::JobOutcome::*;
        parts.push(format!(
            "deliveries: succeeded={} retried={} failed={} skipped={}",
            d.count(Succeeded),
            d.count(Retried),
            d.count(Failed),
            d.count(Skipped)
        ));
    }
    parts.join("; ")
}
