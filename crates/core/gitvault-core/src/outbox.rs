//! The outbox envelope and relay (fundamental 08).
//!
//! A command writes [`OutboxEnvelope`]s in the same transaction as its state
//! change. The store assigns each row an [`EventId`] (the row id), which is
//! the idempotency key for every consumer. The [`Relay`] reads committed rows
//! in id order, hands each to every [`OutboxHandler`], and marks the row
//! published only after all handlers succeed. Delivery is at-least-once:
//! a crash or a failing handler means the row is offered again, to every
//! handler, so handlers must be idempotent ([`Idempotent`], [`ProcessedLog`]).
//!
//! # Wire form
//!
//! Envelopes are persisted as JSON with a schema version:
//!
//! ```json
//! {"v":1,"repo":42,"occurred_at_ms":1700000000000,"actor":7,
//!  "type":"ref.updated",
//!  "data":{"ref":"refs/heads/main","before":"…","after":"…","forced":null}}
//! ```
//!
//! Rules for evolving it: adding an optional field or a new `type` keeps
//! `v`; renaming or removing a field, or changing a meaning, bumps
//! [`SCHEMA_VERSION`]. Decoders reject versions newer than they know
//! ([`DecodeError::UnsupportedVersion`]) and unknown types
//! ([`DecodeError::UnknownType`]); the relay treats both as dead letters,
//! never as silent drops.

use std::future::Future;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::error::StorageError;
use crate::ids::RepoId;
use crate::refs::{Oid, RefName};

/// Current version of the persisted envelope.
pub const SCHEMA_VERSION: u32 = 1;

/// Unique, monotonically assigned outbox row id. Stable across redeliveries.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct EventId(pub u64);

/// Milliseconds since the Unix epoch, UTC.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct UnixMillis(pub u64);

impl UnixMillis {
    pub fn now() -> Self {
        let ms = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
        Self(ms)
    }
}

/// A fact recorded in the same transaction as the change it describes.
/// Carries ids and the minimal facts a consumer cannot recover later
/// (`before` of a ref update, the body a mention diff needs).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutboxEnvelope {
    /// The bus partition key: ordering holds per repository.
    pub repo: RepoId,
    pub occurred_at: UnixMillis,
    /// The user who caused the event; `None` for anonymous or system actors.
    pub actor: Option<u64>,
    pub payload: OutboxPayload,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OutboxPayload {
    RefUpdated {
        ref_name: RefName,
        before: Oid,
        after: Oid,
        /// `Some(true)` for a non-fast-forward update; `None` if not computed.
        forced: Option<bool>,
    },
    IssueEvent {
        issue_id: u64,
        /// The issue backs a pull request.
        pull_request: bool,
        action: IssueAction,
        /// Body after the event, for mention diffing.
        body: Option<String>,
        /// Body before an edit.
        previous_body: Option<String>,
    },
    CommentCreated {
        comment_id: u64,
        issue_id: u64,
        pull_request: bool,
        body: String,
    },
    /// An issue or pull request changed in a way [`IssueAction`] does not
    /// name (labels, assignees, review requests, merge, ...). Carries no
    /// state: consumers reload the issue when they run (decision 5).
    IssueChanged {
        issue_id: u64,
        /// The issue backs a pull request.
        pull_request: bool,
        change: IssueChange,
    },
    /// Repository facts that copies elsewhere depend on changed
    /// (visibility, archived, features, name), or the repository is gone.
    /// Consumers reload the repository and what they derived from it.
    RepositoryChanged,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IssueAction {
    Opened,
    Edited,
    Closed,
    Reopened,
}

/// What an [`OutboxPayload::IssueChanged`] event changed. Informational:
/// consumers that keep a copy reload the whole issue whatever it says.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IssueChange {
    Labels,
    Assignees,
    Milestone,
    Lock,
    ReviewRequests,
    Reviews,
    Merged,
    /// Draft / ready for review, base branch, timestamps.
    PullRequest,
    /// A comment was edited, deleted or minimized.
    Comments,
    Reactions,
    SubIssues,
    Deleted,
    /// A change newer than this decoder; reload as for any other.
    #[serde(other)]
    Other,
}

impl OutboxPayload {
    /// The stable `type` tag, also stored in the `kind` column.
    pub fn kind(&self) -> &'static str {
        match self {
            OutboxPayload::RefUpdated { .. } => kind::REF_UPDATED,
            OutboxPayload::IssueEvent { .. } => kind::ISSUE_EVENT,
            OutboxPayload::CommentCreated { .. } => kind::COMMENT_CREATED,
            OutboxPayload::IssueChanged { .. } => kind::ISSUE_CHANGED,
            OutboxPayload::RepositoryChanged => kind::REPOSITORY_CHANGED,
        }
    }
}

/// Stable `type` tags.
pub mod kind {
    pub const REF_UPDATED: &str = "ref.updated";
    pub const ISSUE_EVENT: &str = "issue.event";
    pub const COMMENT_CREATED: &str = "comment.created";
    pub const ISSUE_CHANGED: &str = "issue.changed";
    pub const REPOSITORY_CHANGED: &str = "repository.changed";
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DecodeError {
    UnsupportedVersion(u32),
    UnknownType(String),
    Malformed(String),
}

impl std::fmt::Display for DecodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DecodeError::UnsupportedVersion(v) => write!(f, "unsupported outbox schema version {v}"),
            DecodeError::UnknownType(t) => write!(f, "unknown outbox event type {t:?}"),
            DecodeError::Malformed(m) => write!(f, "malformed outbox envelope: {m}"),
        }
    }
}

#[derive(Serialize, Deserialize)]
struct Wire<D> {
    v: u32,
    repo: u64,
    occurred_at_ms: u64,
    actor: Option<u64>,
    #[serde(rename = "type")]
    kind: String,
    data: D,
}

#[derive(Serialize, Deserialize)]
struct WireRef {
    #[serde(rename = "ref")]
    ref_name: String,
    before: String,
    after: String,
    #[serde(default)]
    forced: Option<bool>,
}

#[derive(Serialize, Deserialize)]
struct WireIssue {
    issue_id: u64,
    #[serde(default)]
    pull_request: bool,
    action: IssueAction,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    previous_body: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct WireIssueChanged {
    issue_id: u64,
    #[serde(default)]
    pull_request: bool,
    change: IssueChange,
}

#[derive(Serialize, Deserialize)]
struct WireEmpty {}

#[derive(Serialize, Deserialize)]
struct WireComment {
    comment_id: u64,
    issue_id: u64,
    #[serde(default)]
    pull_request: bool,
    body: String,
}

impl OutboxEnvelope {
    /// The persisted JSON form.
    pub fn encode(&self) -> String {
        match &self.payload {
            OutboxPayload::RefUpdated { ref_name, before, after, forced } => self.wire(WireRef {
                ref_name: ref_name.as_str().to_owned(),
                before: before.as_str().to_owned(),
                after: after.as_str().to_owned(),
                forced: *forced,
            }),
            OutboxPayload::IssueEvent { issue_id, pull_request, action, body, previous_body } => self.wire(WireIssue {
                issue_id: *issue_id,
                pull_request: *pull_request,
                action: *action,
                body: body.clone(),
                previous_body: previous_body.clone(),
            }),
            OutboxPayload::CommentCreated { comment_id, issue_id, pull_request, body } => self.wire(WireComment {
                comment_id: *comment_id,
                issue_id: *issue_id,
                pull_request: *pull_request,
                body: body.clone(),
            }),
            OutboxPayload::IssueChanged { issue_id, pull_request, change } => self.wire(WireIssueChanged {
                issue_id: *issue_id,
                pull_request: *pull_request,
                change: *change,
            }),
            OutboxPayload::RepositoryChanged => self.wire(WireEmpty {}),
        }
    }

    fn wire<D: Serialize>(&self, data: D) -> String {
        let wire = Wire {
            v: SCHEMA_VERSION,
            repo: self.repo.get(),
            occurred_at_ms: self.occurred_at.0,
            actor: self.actor,
            kind: self.payload.kind().to_owned(),
            data,
        };
        serde_json::to_string(&wire).expect("outbox envelope serializes")
    }

    pub fn decode(json: &str) -> Result<Self, DecodeError> {
        let bad = |e: serde_json::Error| DecodeError::Malformed(e.to_string());
        let wire: Wire<serde_json::Value> = serde_json::from_str(json).map_err(bad)?;
        if wire.v == 0 || wire.v > SCHEMA_VERSION {
            return Err(DecodeError::UnsupportedVersion(wire.v));
        }
        let repo = RepoId::new(wire.repo).ok_or_else(|| DecodeError::Malformed("repo is 0".into()))?;
        let payload = match wire.kind.as_str() {
            kind::REF_UPDATED => {
                let r: WireRef = serde_json::from_value(wire.data).map_err(bad)?;
                let oid = |s: &str| Oid::new(s).ok_or_else(|| DecodeError::Malformed(format!("bad oid {s:?}")));
                OutboxPayload::RefUpdated {
                    ref_name: RefName::new(&r.ref_name).map_err(|e| DecodeError::Malformed(format!("{e:?}")))?,
                    before: oid(&r.before)?,
                    after: oid(&r.after)?,
                    forced: r.forced,
                }
            }
            kind::ISSUE_EVENT => {
                let i: WireIssue = serde_json::from_value(wire.data).map_err(bad)?;
                OutboxPayload::IssueEvent {
                    issue_id: i.issue_id,
                    pull_request: i.pull_request,
                    action: i.action,
                    body: i.body,
                    previous_body: i.previous_body,
                }
            }
            kind::COMMENT_CREATED => {
                let c: WireComment = serde_json::from_value(wire.data).map_err(bad)?;
                OutboxPayload::CommentCreated {
                    comment_id: c.comment_id,
                    issue_id: c.issue_id,
                    pull_request: c.pull_request,
                    body: c.body,
                }
            }
            kind::ISSUE_CHANGED => {
                let c: WireIssueChanged = serde_json::from_value(wire.data).map_err(bad)?;
                OutboxPayload::IssueChanged { issue_id: c.issue_id, pull_request: c.pull_request, change: c.change }
            }
            kind::REPOSITORY_CHANGED => {
                let _: WireEmpty = serde_json::from_value(wire.data).map_err(bad)?;
                OutboxPayload::RepositoryChanged
            }
            other => return Err(DecodeError::UnknownType(other.to_owned())),
        };
        Ok(OutboxEnvelope { repo, occurred_at: UnixMillis(wire.occurred_at_ms), actor: wire.actor, payload })
    }
}

/// A committed outbox row as the relay reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutboxRecord {
    pub id: EventId,
    pub envelope: OutboxEnvelope,
}

/// A row the relay could not decode. Never dropped silently.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Undecodable {
    pub id: EventId,
    pub error: DecodeError,
}

/// Read side of the outbox table, used only by the relay.
pub trait OutboxSource {
    /// Up to `limit` unpublished rows in id order. Rows that fail to decode
    /// come back as `Err` items so the relay can dead-letter them.
    fn fetch_unpublished(
        &self,
        limit: usize,
    ) -> impl Future<Output = Result<Vec<Result<OutboxRecord, Undecodable>>, StorageError>> + Send + '_;
    fn mark_published(&self, id: EventId) -> impl Future<Output = Result<(), StorageError>> + Send + '_;
}

/// Where undecodable rows and permanently failing events go (decision 7).
pub trait DeadLetters {
    fn dead_letter<'a>(&'a self, id: EventId, reason: &'a str) -> impl Future<Output = Result<(), StorageError>> + Send + 'a;
}

/// What a handler reports for one record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HandlerError {
    /// Leave the row unpublished; the relay offers it again later.
    Retryable(String),
    /// Will never succeed; dead-letter the row for this handler.
    Permanent(String),
}

/// One outbox consumer. Must be idempotent by `record.id`: it may see the
/// same record more than once.
pub trait OutboxHandler {
    /// Stable consumer name, the key of its processed-id table.
    fn name(&self) -> &'static str;
    fn handle<'a>(&'a self, record: &'a OutboxRecord) -> impl Future<Output = Result<(), HandlerError>> + Send + 'a;
}

/// Processed ids per consumer (decision 4).
///
/// For a database-backed consumer, `mark` must run in the same transaction as
/// the consumer's effect (insert into `<consumer>_processed` with a unique key
/// on the event id, then write the effect, then commit). `Idempotent` models
/// that contract for effects that report success only after committing: the
/// marker is written after the effect, never before, so a crash in between
/// re-runs the effect instead of losing it.
pub trait ProcessedLog {
    fn is_processed<'a>(&'a self, consumer: &'a str, id: EventId) -> impl Future<Output = Result<bool, StorageError>> + Send + 'a;
    fn mark<'a>(&'a self, consumer: &'a str, id: EventId) -> impl Future<Output = Result<(), StorageError>> + Send + 'a;
}

/// Wraps a handler with a processed-id check.
pub struct Idempotent<H, P> {
    pub inner: H,
    pub processed: P,
}

#[allow(clippy::manual_async_fn)] // explicit `Send` future, as the trait requires
impl<H: OutboxHandler + Sync, P: ProcessedLog + Sync> OutboxHandler for Idempotent<H, P> {
    fn name(&self) -> &'static str {
        self.inner.name()
    }

    fn handle<'a>(&'a self, record: &'a OutboxRecord) -> impl Future<Output = Result<(), HandlerError>> + Send + 'a {
        async move {
            let name = self.inner.name();
            let storage = |e: StorageError| HandlerError::Retryable(format!("{e:?}"));
            if self.processed.is_processed(name, record.id).await.map_err(storage)? {
                return Ok(());
            }
            self.inner.handle(record).await?;
            self.processed.mark(name, record.id).await.map_err(storage)
        }
    }
}

/// The handlers one relay dispatches to. Implemented for tuples so handler
/// types stay static (no boxed futures).
pub trait Handlers {
    /// Runs every handler; returns `(name, error)` for each failure.
    fn dispatch<'a>(&'a self, record: &'a OutboxRecord) -> impl Future<Output = Vec<(&'static str, HandlerError)>> + Send + 'a;
}

#[allow(clippy::manual_async_fn)]
impl<A: OutboxHandler + Sync> Handlers for (A,) {
    fn dispatch<'a>(&'a self, record: &'a OutboxRecord) -> impl Future<Output = Vec<(&'static str, HandlerError)>> + Send + 'a {
        async move { self.0.handle(record).await.err().map(|e| (self.0.name(), e)).into_iter().collect() }
    }
}

#[allow(clippy::manual_async_fn)]
impl<A: OutboxHandler + Sync, B: OutboxHandler + Sync> Handlers for (A, B) {
    fn dispatch<'a>(&'a self, record: &'a OutboxRecord) -> impl Future<Output = Vec<(&'static str, HandlerError)>> + Send + 'a {
        async move {
            let mut out = Vec::new();
            if let Err(e) = self.0.handle(record).await {
                out.push((self.0.name(), e));
            }
            if let Err(e) = self.1.handle(record).await {
                out.push((self.1.name(), e));
            }
            out
        }
    }
}

#[allow(clippy::manual_async_fn)]
impl<A: OutboxHandler + Sync, B: OutboxHandler + Sync, C: OutboxHandler + Sync> Handlers for (A, B, C) {
    fn dispatch<'a>(&'a self, record: &'a OutboxRecord) -> impl Future<Output = Vec<(&'static str, HandlerError)>> + Send + 'a {
        async move {
            let mut out = Vec::new();
            if let Err(e) = self.0.handle(record).await {
                out.push((self.0.name(), e));
            }
            if let Err(e) = self.1.handle(record).await {
                out.push((self.1.name(), e));
            }
            if let Err(e) = self.2.handle(record).await {
                out.push((self.2.name(), e));
            }
            out
        }
    }
}

#[allow(clippy::manual_async_fn)]
impl<A: OutboxHandler + Sync, B: OutboxHandler + Sync, C: OutboxHandler + Sync, D: OutboxHandler + Sync> Handlers
    for (A, B, C, D)
{
    fn dispatch<'a>(&'a self, record: &'a OutboxRecord) -> impl Future<Output = Vec<(&'static str, HandlerError)>> + Send + 'a {
        async move {
            let mut out = Vec::new();
            if let Err(e) = self.0.handle(record).await {
                out.push((self.0.name(), e));
            }
            if let Err(e) = self.1.handle(record).await {
                out.push((self.1.name(), e));
            }
            if let Err(e) = self.2.handle(record).await {
                out.push((self.2.name(), e));
            }
            if let Err(e) = self.3.handle(record).await {
                out.push((self.3.name(), e));
            }
            out
        }
    }
}

#[allow(clippy::manual_async_fn)]
impl<A: OutboxHandler + Sync, B: OutboxHandler + Sync, C: OutboxHandler + Sync, D: OutboxHandler + Sync, E: OutboxHandler + Sync>
    Handlers for (A, B, C, D, E)
{
    fn dispatch<'a>(&'a self, record: &'a OutboxRecord) -> impl Future<Output = Vec<(&'static str, HandlerError)>> + Send + 'a {
        async move {
            let mut out = Vec::new();
            if let Err(e) = self.0.handle(record).await {
                out.push((self.0.name(), e));
            }
            if let Err(e) = self.1.handle(record).await {
                out.push((self.1.name(), e));
            }
            if let Err(e) = self.2.handle(record).await {
                out.push((self.2.name(), e));
            }
            if let Err(e) = self.3.handle(record).await {
                out.push((self.3.name(), e));
            }
            if let Err(e) = self.4.handle(record).await {
                out.push((self.4.name(), e));
            }
            out
        }
    }
}

/// Result of one relay pass.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RelayReport {
    pub published: Vec<EventId>,
    pub dead_lettered: Vec<EventId>,
    /// The record the pass stopped at because a handler asked for a retry.
    pub stalled_at: Option<EventId>,
}

pub struct Relay<S, H, D> {
    pub source: S,
    pub handlers: H,
    pub dead_letters: D,
    pub batch: usize,
}

impl<S: OutboxSource, H: Handlers, D: DeadLetters> Relay<S, H, D> {
    /// One pass: fetch, dispatch in id order, mark published.
    ///
    /// A retryable failure stops the pass at that record, so later events
    /// (possibly for the same repository) are not delivered ahead of it. A
    /// production relay would stall only that repository's partition; this
    /// skeleton stalls the batch. Permanent failures and undecodable rows are
    /// dead-lettered and then marked published so they do not block the queue.
    pub async fn run_once(&self) -> Result<RelayReport, StorageError> {
        let mut report = RelayReport::default();
        for item in self.source.fetch_unpublished(self.batch).await? {
            let record = match item {
                Ok(r) => r,
                Err(bad) => {
                    self.dead_letters.dead_letter(bad.id, &bad.error.to_string()).await?;
                    self.source.mark_published(bad.id).await?;
                    report.dead_lettered.push(bad.id);
                    continue;
                }
            };
            let failures = self.handlers.dispatch(&record).await;
            if failures.iter().any(|(_, e)| matches!(e, HandlerError::Retryable(_))) {
                report.stalled_at = Some(record.id);
                return Ok(report);
            }
            for (name, e) in &failures {
                if let HandlerError::Permanent(msg) = e {
                    self.dead_letters.dead_letter(record.id, &format!("{name}: {msg}")).await?;
                }
            }
            if !failures.is_empty() {
                report.dead_lettered.push(record.id);
            }
            self.source.mark_published(record.id).await?;
            report.published.push(record.id);
        }
        Ok(report)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::{MemDeadLetters, MemOutbox, MemProcessedLog};
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::Mutex;

    fn ref_env(after: char) -> OutboxEnvelope {
        OutboxEnvelope {
            repo: RepoId::new(42).unwrap(),
            occurred_at: UnixMillis(1_700_000_000_000),
            actor: Some(7),
            payload: OutboxPayload::RefUpdated {
                ref_name: RefName::new("refs/heads/main").unwrap(),
                before: Oid::new(&"0".repeat(40)).unwrap(),
                after: Oid::new(&after.to_string().repeat(40)).unwrap(),
                forced: None,
            },
        }
    }

    #[test]
    fn wire_form_is_stable() {
        let json = ref_env('b').encode();
        assert_eq!(
            json,
            format!(
                r#"{{"v":1,"repo":42,"occurred_at_ms":1700000000000,"actor":7,"type":"ref.updated","data":{{"ref":"refs/heads/main","before":"{}","after":"{}","forced":null}}}}"#,
                "0".repeat(40),
                "b".repeat(40)
            )
        );
        assert_eq!(OutboxEnvelope::decode(&json).unwrap(), ref_env('b'));
    }

    #[test]
    fn every_payload_round_trips() {
        for payload in [
            OutboxPayload::IssueEvent {
                issue_id: 3,
                pull_request: true,
                action: IssueAction::Edited,
                body: Some("hi @a".into()),
                previous_body: Some("hi".into()),
            },
            OutboxPayload::CommentCreated { comment_id: 9, issue_id: 3, pull_request: false, body: "x".into() },
            OutboxPayload::IssueChanged { issue_id: 3, pull_request: true, change: IssueChange::ReviewRequests },
            OutboxPayload::RepositoryChanged,
        ] {
            let env = OutboxEnvelope { payload, ..ref_env('a') };
            assert_eq!(OutboxEnvelope::decode(&env.encode()).unwrap(), env);
        }
    }

    #[test]
    fn issue_changed_wire_form() {
        let env = OutboxEnvelope {
            payload: OutboxPayload::IssueChanged { issue_id: 3, pull_request: false, change: IssueChange::Labels },
            ..ref_env('a')
        };
        let json = env.encode();
        assert!(json.contains(r#""type":"issue.changed","data":{"issue_id":3,"pull_request":false,"change":"labels"}"#), "{json}");
        // A change this decoder does not know still decodes (consumers reload).
        let newer = OutboxEnvelope::decode(&json.replace(r#""labels""#, r#""pinned""#)).unwrap();
        assert!(matches!(newer.payload, OutboxPayload::IssueChanged { change: IssueChange::Other, .. }));
        let repo = OutboxEnvelope { payload: OutboxPayload::RepositoryChanged, ..ref_env('a') }.encode();
        assert!(repo.ends_with(r#""type":"repository.changed","data":{}}"#), "{repo}");
    }

    #[test]
    fn rejects_future_versions_and_unknown_types() {
        let json = ref_env('a').encode();
        assert_eq!(
            OutboxEnvelope::decode(&json.replace(r#""v":1"#, r#""v":2"#)),
            Err(DecodeError::UnsupportedVersion(2))
        );
        assert_eq!(
            OutboxEnvelope::decode(&json.replace("ref.updated", "ref.exploded")),
            Err(DecodeError::UnknownType("ref.exploded".into()))
        );
        assert!(matches!(OutboxEnvelope::decode("{}"), Err(DecodeError::Malformed(_))));
    }

    /// Counts effects; fails while `fail_left` > 0.
    struct Counter {
        name: &'static str,
        effects: Mutex<Vec<EventId>>,
        fail_left: AtomicU32,
        permanent: bool,
    }
    impl Counter {
        fn new(name: &'static str, fail: u32) -> Self {
            Self { name, effects: Mutex::default(), fail_left: AtomicU32::new(fail), permanent: false }
        }
    }
    #[allow(clippy::manual_async_fn)]
    impl OutboxHandler for &Counter {
        fn name(&self) -> &'static str {
            self.name
        }
        fn handle<'a>(&'a self, r: &'a OutboxRecord) -> impl Future<Output = Result<(), HandlerError>> + Send + 'a {
            async move {
                if self.fail_left.load(Ordering::SeqCst) > 0 {
                    self.fail_left.fetch_sub(1, Ordering::SeqCst);
                    return Err(if self.permanent {
                        HandlerError::Permanent("nope".into())
                    } else {
                        HandlerError::Retryable("later".into())
                    });
                }
                self.effects.lock().unwrap().push(r.id);
                Ok(())
            }
        }
    }

    #[tokio::test]
    async fn retryable_failure_redelivers_and_idempotency_suppresses_duplicates() {
        let outbox = MemOutbox::default();
        let a = outbox.append(ref_env('a'));
        let b = outbox.append(ref_env('b'));
        let ok = Counter::new("ok", 0);
        let flaky = Counter::new("flaky", 1);
        let processed = MemProcessedLog::default();
        let relay = Relay {
            source: &outbox,
            handlers: (Idempotent { inner: &ok, processed: &processed }, Idempotent { inner: &flaky, processed: &processed }),
            dead_letters: MemDeadLetters::default(),
            batch: 10,
        };

        let first = relay.run_once().await.unwrap();
        assert_eq!(first.stalled_at, Some(a));
        assert!(outbox.unpublished().contains(&a));

        // At-least-once: both handlers see `a` again; `ok` already applied it.
        let second = relay.run_once().await.unwrap();
        assert_eq!(second.published, [a, b]);
        assert_eq!(*ok.effects.lock().unwrap(), [a, b]);
        assert_eq!(*flaky.effects.lock().unwrap(), [a, b]);
        assert!(outbox.unpublished().is_empty());
    }

    #[tokio::test]
    async fn crash_before_mark_published_does_not_repeat_effects() {
        let outbox = MemOutbox::default();
        let a = outbox.append(ref_env('a'));
        outbox.fail_next_mark();
        let ok = Counter::new("ok", 0);
        let processed = MemProcessedLog::default();
        let relay = Relay {
            source: &outbox,
            handlers: (Idempotent { inner: &ok, processed: &processed },),
            dead_letters: MemDeadLetters::default(),
            batch: 10,
        };
        assert!(relay.run_once().await.is_err());
        assert_eq!(outbox.unpublished(), [a]);
        assert_eq!(relay.run_once().await.unwrap().published, [a]);
        assert_eq!(*ok.effects.lock().unwrap(), [a]);
    }

    #[tokio::test]
    async fn permanent_failures_and_undecodable_rows_are_dead_lettered() {
        let outbox = MemOutbox::default();
        let bad = outbox.append_raw(r#"{"v":9}"#);
        let a = outbox.append(ref_env('a'));
        let mut broken = Counter::new("broken", 1);
        broken.permanent = true;
        let relay = Relay { source: &outbox, handlers: (&broken,), dead_letters: MemDeadLetters::default(), batch: 10 };
        let report = relay.run_once().await.unwrap();
        assert_eq!(report.published, [a]);
        assert_eq!(report.dead_lettered, [bad, a]);
        let letters = relay.dead_letters.letters();
        assert_eq!(letters[0].0, bad);
        assert_eq!(letters[1], (a, "broken: nope".to_string()));
        assert!(outbox.unpublished().is_empty());
    }
}
