//! Runs the configured services, once (`--once`) or until shutdown.

use std::future::Future;
use std::sync::Arc;

use gitvault_core::outbox::{DeadLetters, Handlers, OutboxSource};
use gitvault_core::ports::{RefStore, Transactional};
use gitvault_core::StorageError;
use gitvault_jobs::reconcile::{HistoryLookup, ReconcileReport, ReconcileStore, Reconciler, RefLog};
use gitvault_jobs::{AttemptStore, Clock, LeaseStore, OutboxWorker, Shutdown, TickReport};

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

/// What a `--once` run did.
#[derive(Debug)]
pub struct Summary<A, B> {
    pub outbox: Option<A>,
    pub reconcile: Option<B>,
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

/// Runs both services side by side. In `Forever` mode this returns after
/// `shutdown` is triggered and both services have finished their in-flight
/// work; the summary is then empty.
pub async fn run<A: Service, B: Service>(
    outbox: Option<&A>,
    reconcile: Option<&B>,
    mode: Mode,
    shutdown: &Shutdown,
) -> Result<Summary<A::Report, B::Report>, StorageError> {
    match mode {
        Mode::Once => {
            let (a, b) = tokio::join!(maybe_once(outbox, shutdown), maybe_once(reconcile, shutdown));
            Ok(Summary { outbox: a?, reconcile: b? })
        }
        Mode::Forever => {
            tokio::join!(maybe_forever(outbox, shutdown.clone()), maybe_forever(reconcile, shutdown.clone()));
            Ok(Summary { outbox: None, reconcile: None })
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
    parts.join("; ")
}
