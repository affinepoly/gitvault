//! Unit 4b: issue/PR comments, reactions, issue events and the timeline.
//!
//! Domain only. Ids come from `gitvault_issues::ids`; ids that crate lacks are
//! defined in [`ids`]. Ports return `impl Future + Send`; in-memory adapters
//! live in [`memory`].

pub mod association;
pub mod comment;
pub mod cursor;
pub mod error;
pub mod event;
pub mod ids;
pub mod memory;
pub mod ports;
pub mod reaction;
pub mod record;
pub mod service;
pub mod timeline;

#[cfg(test)]
mod tests;
