//! Graceful shutdown (fundamental 05, decision 9).
//!
//! `trigger` asks workers to stop. A worker then takes no new partition and
//! no new record, waits for the handlers already running (up to its grace
//! period), releases its leases and returns. A handler is never interrupted
//! inside the grace period.

use tokio::sync::watch;

#[derive(Clone, Debug)]
pub struct Shutdown {
    tx: std::sync::Arc<watch::Sender<bool>>,
    rx: watch::Receiver<bool>,
}

impl Default for Shutdown {
    fn default() -> Self {
        Self::new()
    }
}

impl Shutdown {
    pub fn new() -> Self {
        let (tx, rx) = watch::channel(false);
        Self { tx: std::sync::Arc::new(tx), rx }
    }

    pub fn trigger(&self) {
        self.tx.send_replace(true);
    }

    pub fn requested(&self) -> bool {
        *self.rx.borrow()
    }

    /// Resolves once shutdown is requested.
    pub async fn wait(&self) {
        let mut rx = self.rx.clone();
        // An error means every sender is gone; `self.tx` keeps one alive.
        let _ = rx.wait_for(|stop| *stop).await;
    }
}
