//! The audit log (legacy `lib/audit*`, `packages/admin/app/models/audit_log_entry*`,
//! `packages/admin/app/models/search/queries/audit_log_query.rb`,
//! `lib/audit/driftwood/query.rb`, `app/api/audit_log/*`).
//!
//! - [`entry`]: the entry model and its context fields (actor, `actor_ip`,
//!   location, user agent, org/business/repo, token id/type/scopes,
//!   `operation_type`, `@timestamp`, `_document_id`) and `PreparedData`.
//! - [`catalog`]: the actions this rewrite emits, with their operation type,
//!   category, log visibility, IP-safety and API field list; [`fields`] has
//!   the legacy allowlists.
//! - [`events`]: typed constructors for each catalogued event.
//! - [`phrase`]: the search phrase language (`action:`, `actor:`, `repo:`,
//!   `created:` ranges, `-` negation) and its errors.
//! - [`retention`]: curator retention, the default three-month window and
//!   limited history.
//! - [`redact`]: excluded keys, query-string filtering, IP disclosure and
//!   the API view of an entry.
//! - [`recorder`]: the [`AuditRecorder`] port other crates emit through, and
//!   [`Auditor`] (context + event -> entry).
//! - [`search`]: the [`AuditSearch`] port and its request/page types.
//! - [`outbox`]: an `OutboxHandler` recording `git.push` for `RefUpdated`.
//! - [`memory`]: [`MemAuditLog`], an in-memory recorder and searcher.
//!
//! # Gaps
//!
//! - Driftwood (the cloud query service) is not reproduced; the phrase
//!   language follows the legacy Elasticsearch query, which is the only
//!   implementation in the legacy tree. Time zones: ranges are UTC (legacy
//!   uses the reader's `Time.zone`).
//! - Staff-actor masking (`set_staff_actor`, `set_impersonated_actor`,
//!   `rewrite_staff_user_fields!`), external identity lookup, and the
//!   `api.request` / `public_repo` disclosure marker are not ported.
//! - The outbox envelope has no request facts and no bypass outcome, so
//!   outbox-recorded `git.push` entries lack IP/token fields and
//!   `protected_branch.policy_override` is emitted only through the
//!   recorder.

pub mod catalog;
pub mod entry;
pub mod events;
pub mod fields;
pub mod memory;
pub mod outbox;
pub mod phrase;
pub mod recorder;
pub mod redact;
pub mod retention;
pub mod search;
pub mod time;

pub use catalog::{ActionInfo, Category, LogKind, OperationType};
pub use entry::{prepare, AuditEntry, AuditEvent, GeoLookup, Location, Named, NoGeo, RepoRef, RequestContext, TokenContext};
pub use memory::MemAuditLog;
pub use outbox::{AuditDirectory, AuditOutboxHandler, RepoFacts};
pub use phrase::{compile, AuditQuery, PhraseError, QueryOptions, Terms};
pub use recorder::{AuditRecorder, Auditor, RecordError};
pub use redact::{api_document, Deployment, ViewPolicy};
pub use retention::RetentionPolicy;
pub use search::{AuditSearch, Include, Order, SearchError, SearchPage, SearchRequest, Target};
