//! The recorder port: how other crates emit audit entries without knowing
//! where they are stored.
//!
//! Legacy logs through `GitVault.audit.log` (`Audit::Service#log`,
//! `lib/audit/service.rb:70-77`), fed by `GitVault.instrument` /
//! `Instrumentation::Model#instrument` (`lib/instrumentation/model.rb`). A
//! logging failure never fails the request: `log_payload` rescues and hands
//! the error to `on_error` (service.rb:232-252). [`Auditor::log`] keeps that
//! contract by returning the error for the caller to report, not to act on.
//!
//! Fundamental 08 prefers events recorded from the outbox (see
//! [`crate::outbox`]); the direct recorder is for producers that have no
//! outbox envelope yet.

use std::future::Future;

use crate::entry::{prepare, AuditEntry, AuditEvent, GeoLookup, RequestContext};
use crate::time::Millis;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RecordError {
    /// The store could not take the entry; retrying may help.
    Unavailable(String),
}

/// Stores prepared entries. Writing an entry whose `_document_id` already
/// exists replaces it, so producers with stable ids are idempotent (legacy
/// indexes with `op_type: create` keyed by the document id,
/// `lib/elastomer/adapters/audit_entry.rb:76-78`).
pub trait AuditRecorder: Send + Sync {
    fn record(&self, entry: AuditEntry) -> impl Future<Output = Result<(), RecordError>> + Send + '_;
}

impl<T: AuditRecorder> AuditRecorder for &T {
    fn record(&self, entry: AuditEntry) -> impl Future<Output = Result<(), RecordError>> + Send + '_ {
        (**self).record(entry)
    }
}

impl<T: AuditRecorder> AuditRecorder for std::sync::Arc<T> {
    fn record(&self, entry: AuditEntry) -> impl Future<Output = Result<(), RecordError>> + Send + '_ {
        (**self).record(entry)
    }
}

/// Prepares events with a context and records them.
pub struct Auditor<R, G> {
    pub recorder: R,
    pub geo: G,
}

impl<R: AuditRecorder, G: GeoLookup> Auditor<R, G> {
    pub fn new(recorder: R, geo: G) -> Self {
        Self { recorder, geo }
    }

    /// `GitVault.audit.log(action, payload)`.
    pub async fn log(&self, event: AuditEvent, ctx: &RequestContext, now: Millis) -> Result<AuditEntry, RecordError> {
        let entry = prepare(event, ctx, now, &self.geo);
        self.recorder.record(entry.clone()).await?;
        Ok(entry)
    }
}
