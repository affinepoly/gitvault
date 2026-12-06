//! Activity events, ported from the legacy Stratocaster library
//! (`lib/stratocaster/`, `packages/stratocaster/`).
//!
//! Legacy builds an event from an `Attributes` class per event type
//! (`lib/stratocaster/attributes/*.rb`), stores it, and fans its id out to
//! timeline indexes (`fanout.rb`). An index is a list of event ids, newest
//! first, capped at [`DEFAULT_INDEX_SIZE`] (`indexers/mysql_indexer.rb:34,48`).
//! Reading a timeline loads the ids, the events, and runs the viewer's
//! filters (`timeline.rb`, `filters/*.rb`).
//!
//! * [`event`]: event types and the stored event.
//! * [`payload`]: per-type payloads in the legacy key order.
//! * [`timeline`]: timeline keys (`timeline_types.rb`) and fanout (`fanout.rb`).
//! * [`filters`]: viewer filters.
//! * [`reader`]: the four read strategies (`Timeline.for`), pagination and
//!   the ETag fingerprint.
//! * [`consumer`]: the outbox handler that turns ref updates, issue events
//!   and comments into events (fundamental 08).
//! * [`ports`], [`memory`]: storage and lookup ports, in-memory adapters.
//!
//! Visibility is decided when an event is dispatched, as in legacy: a
//! private repository's event never enters a public index (`public`,
//! `actor:N:public`, `network:N:public`, `org:N:public`, `user:N:public`),
//! and enters `user:N` and `org:N` only for users who could read the
//! repository at dispatch time (`attributes.rb:155-182`,
//! `filters/team_members_filter.rb:884-929`). The repository index is
//! guarded by the endpoint's access check, and `actor:N` by the
//! `event_reader` role (the actor themselves).

pub mod consumer;
pub mod event;
pub mod filters;
pub mod json;
pub mod memory;
pub mod payload;
pub mod ports;
pub mod reader;
pub mod timeline;

#[cfg(test)]
mod tests;

pub use gitvault_core::ids::RepoId;

/// `Stratocaster::DEFAULT_INDEX_SIZE` (`lib/stratocaster.rb:28`): the most
/// event ids one timeline index keeps.
pub const DEFAULT_INDEX_SIZE: usize = 300;
/// `Stratocaster::DEFAULT_PAGE_SIZE` (`lib/stratocaster.rb:29`).
pub const DEFAULT_PAGE_SIZE: usize = 30;
/// `Api::Events::MAX_EVENTS` (`app/api/events.rb:8`): `page * per_page`
/// beyond this is refused with 422.
pub const MAX_EVENTS: u64 = 300;
/// `Api::Events#poll_interval` (`app/api/events.rb:558-560`), seconds.
pub const POLL_INTERVAL_SECONDS: u64 = 60;

/// A user (or organization, or bot) account id.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct UserId(pub u64);

/// An organization id.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct OrgId(pub u64);

/// A stored event id. Ids grow with time; timelines sort by id.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct EventId(pub u64);

/// Seconds since the Unix epoch, UTC.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct UnixTime(pub i64);

/// Port failures. Legacy wraps every store read in `Stratocaster::Response`
/// and answers 503 when one failed (`timeline.rb:146-152`,
/// `app/api/events.rb:40-41`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ActivityError {
    /// The store or a lookup is unavailable; retry later.
    Unavailable(String),
}

impl std::fmt::Display for ActivityError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ActivityError::Unavailable(m) => write!(f, "activity store unavailable: {m}"),
        }
    }
}

impl std::error::Error for ActivityError {}
