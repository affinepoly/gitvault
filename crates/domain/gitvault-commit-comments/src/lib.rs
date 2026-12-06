//! Commit comments (legacy `CommitComment`,
//! `packages/pull_requests/app/models/commit_comment.rb`) and their
//! reactions (`CommitCommentReaction`). Domain only: no HTTP.
//!
//! - [`model`]: the record, attribute casting (`path=`, `clear_blank_path_line`)
//!   and the create/update validations with their exact legacy messages.
//! - [`reaction`]: commit comment reactions, reusing
//!   `gitvault_timeline::reaction::Emotion` and its rollup.
//! - [`ports`], [`memory`]: storage ports and in-memory adapters.
//! - [`service`]: create, update body, delete, react and unreact over the
//!   ports, validating first.
//!
//! Facts the validations need from other domains (blocks, interaction
//! limits, content authorization, commit locks) are passed in as
//! [`model::WriteFacts`]; the caller resolves them.

pub mod error;
pub mod memory;
pub mod model;
pub mod ports;
pub mod reaction;
pub mod service;

pub use error::CommitCommentError;
pub use gitvault_timeline::error::FieldError;
pub use model::{CommitComment, CommitCommentId, NewCommitComment, WriteFacts};
pub use reaction::{CommitCommentReaction, ReactionId};
