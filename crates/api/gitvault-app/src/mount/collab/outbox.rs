//! The outbox of the assembled in-memory application, and its in-process
//! relay (fundamental 08).
//!
//! Writers: the store wrappers of this group append an envelope in the
//! same call that writes the row ([`super::issues::OutboxIssues`] for the
//! issue endpoints, [`super::pulls::Pulls`] and
//! [`super::pulls::IssueBacked`] for pull requests, the comment and
//! reaction stores of [`super::timeline`], [`super::repos::OutboxRepos`]
//! for repository updates). The in-memory stores complete their work when
//! called, so the row and its outbox row are written together; there is
//! no enqueue anywhere else.
//!
//! Relay: the production relay is `gitvault-worker` (MySQL). The in-memory
//! application has no worker, so [`relay`] runs the core `Relay` in
//! process: [`relay_after_request`] (a middleware on every route) drains
//! the outbox after each request that left unpublished rows, before the
//! response is returned, so the writer and every later request see the
//! effects (read-your-writes for the development server and tests). The
//! consumers are the search index (`gitvault_search::IssueIndexer`,
//! idempotent by event id through `Idempotent` and by construction, since
//! it rebuilds documents from the stores) and the activity feeds
//! (`gitvault_activity::consumer::ActivityHandler`, idempotent through
//! `Idempotent` and its store's source key), and, as a development option,
//! the webhooks consumer (`mount::repo::webhooks::InProcessWebhooks`, which
//! only queues deliveries), the Pages push consumer
//! (`mount::repo::pages_engine::InProcessPages`, which only queues builds)
//! and the Actions triggers
//! (`mount::repo::actions::triggers::ActionsTriggers`, which start workflow
//! runs for pushes and pull requests, once per event through `Idempotent`).
//! Ref updates commit through
//! the core transaction, whose outbox is imported into this one before
//! each drain ([`Outbox::import_ref_updates`]). A retryable failure leaves
//! the row for the next drain; permanent failures are dead-lettered.

use std::sync::Arc;

use axum::extract::{Request, State};
use axum::middleware::Next;
use axum::response::Response;

use gitvault_core::ids::RepoId;
use gitvault_core::memory::{MemDeadLetters, MemOutbox, MemProcessedLog};
use gitvault_core::outbox::{EventId, Idempotent, OutboxEnvelope, OutboxPayload, Relay, UnixMillis};
use gitvault_activity::consumer::ActivityHandler;
use gitvault_search::IssueIndexer;

use crate::state::Full;

/// Rows one relay pass reads.
const BATCH: usize = 256;

#[derive(Default)]
pub struct Outbox {
    table: MemOutbox,
    processed: MemProcessedLog,
    dead: MemDeadLetters,
    /// One relay at a time (rows stay ordered; two drains would deliver the
    /// same row twice, which is harmless but wasted).
    relay: tokio::sync::Mutex<()>,
    /// Rows of the core ref-update outbox already imported.
    ref_updates_seen: std::sync::Mutex<usize>,
}

impl Outbox {
    /// Appends an event. Called by the store wrappers in the call that
    /// writes the row.
    pub fn emit(&self, repo: RepoId, actor: Option<u64>, payload: OutboxPayload) -> EventId {
        self.table.append(OutboxEnvelope { repo, occurred_at: UnixMillis::now(), actor, payload })
    }

    /// Ids of rows not relayed yet.
    pub fn unpublished(&self) -> Vec<EventId> {
        self.table.unpublished()
    }

    pub fn dead_letters(&self) -> Vec<(EventId, String)> {
        self.dead.letters()
    }

    /// Whether the ref-update outbox grew since the last import.
    ///
    /// # Parameters:
    /// - `len`: the ref-update outbox's current length.
    ///
    /// # Returns
    /// `true` when rows wait for [`Outbox::import_ref_updates`].
    pub fn has_new_ref_updates(&self, len: usize) -> bool {
        len > *self.ref_updates_seen.lock().unwrap()
    }

    /// Appends the ref-update outbox's new rows to this outbox, so the
    /// relay's consumers see pushes too.
    ///
    /// # Parameters:
    /// - `rows`: the whole ref-update outbox (`MemDb::outbox`), oldest
    ///   first; rows already imported are skipped.
    ///
    /// # Note
    /// Ref updates commit through the core transaction (`MemDb`), which
    /// keeps its own append-only outbox; in production both are the one
    /// `outbox_events` table the worker relays.
    pub fn import_ref_updates(&self, rows: &[OutboxEnvelope]) {
        let mut seen = self.ref_updates_seen.lock().unwrap();
        for env in rows.iter().skip(*seen) {
            self.table.append(env.clone());
        }
        *seen = (*seen).max(rows.len());
    }
}

/// Relays every unpublished row to the consumers. Stops early when a
/// consumer asks for a retry (the row stays for the next drain).
pub async fn relay(full: &Full) {
    let outbox = &full.collab.outbox;
    let _one = outbox.relay.lock().await;
    outbox.import_ref_updates(&full.core.tx.outbox());
    loop {
        let relay = Relay {
            source: &outbox.table,
            handlers: (
                Idempotent {
                    inner: IssueIndexer { source: full, index: &full.collab.search },
                    processed: &outbox.processed,
                },
                Idempotent {
                    inner: ActivityHandler {
                        store: &full.collab.events,
                        directory: full,
                        api_base: full.core.config.api_base.clone(),
                    },
                    processed: &outbox.processed,
                },
                crate::mount::repo::webhooks::InProcessWebhooks { full },
                crate::mount::repo::pages_engine::InProcessPages { full },
                Idempotent {
                    inner: crate::mount::repo::actions::triggers::ActionsTriggers { full },
                    processed: &outbox.processed,
                },
            ),
            dead_letters: &outbox.dead,
            batch: BATCH,
        };
        match relay.run_once().await {
            Ok(r) if r.stalled_at.is_none()
                && !(r.published.is_empty() && r.dead_lettered.is_empty())
                && !outbox.table.unpublished().is_empty() =>
            {
                continue
            }
            _ => return,
        }
    }
}

/// Middleware: drains the outbox after the request when it left rows.
pub async fn relay_after_request(State(full): State<Arc<Full>>, req: Request, next: Next) -> Response {
    let res = next.run(req).await;
    let outbox = &full.collab.outbox;
    if !outbox.unpublished().is_empty() || outbox.has_new_ref_updates(full.core.tx.outbox().len()) {
        relay(&full).await;
    }
    res
}
