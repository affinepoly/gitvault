//! gitvault-webhooks: repository, organization and app webhooks (unit 3c).
//!
//! Ported from legacy `packages/webhooks`, `packages/events` and
//! `packages/repository_hooks`. Legacy Ruby builds payloads and hands them to
//! Hookshot, an external Go service that signs, sends and records deliveries.
//! This crate does both halves; where the Hookshot half has no legacy Ruby
//! source, the behaviour follows the public webhook contract documented in
//! `app/api/description/webhooks/*.yaml` and is marked as such.
//!
//! - [`events`]: event registry (event types, supported targets, wildcard rules).
//! - [`hook`]: the `Hook` model, event normalization, and validation.
//! - [`url_rules`]: hook URL validation and SSRF address checks.
//! - [`signature`]: `X-Hub-Signature` (sha1) and `X-Hub-Signature-256`.
//! - [`payload`]: the push payload and the delivery envelope and headers.
//! - [`delivery`]: the HTTP sender port, delivery policy, status labels, redelivery.
//! - [`consumer`]: the outbox consumer that turns outbox `RefUpdated` envelopes into queued deliveries.
//! - [`queue`]: the delivery queue (leases, retry times) and its in-memory version.
//! - [`worker`]: the delivery worker: sends queued deliveries, logs every attempt, retries with backoff.
//! - [`log`]: an in-memory delivery log.

pub mod consumer;
pub mod delivery;
pub mod events;
pub mod hook;
pub mod log;
pub mod payload;
pub mod queue;
pub mod signature;
pub mod url_rules;
pub mod worker;
