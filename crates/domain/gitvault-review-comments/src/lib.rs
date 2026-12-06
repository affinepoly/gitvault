//! Pull request review comments and their threads (legacy
//! `PullRequestReviewComment` and `PullRequestReviewThread`,
//! `packages/pull_requests/app/models/`). Domain only: no HTTP.
//!
//! - [`diff`]: diff entries, the line walk and hunk excerpts.
//! - [`placement`]: placing a new thread on a line, a range, a file or a
//!   legacy diff position, with the thread's create validations.
//! - [`service`]: create (thread or reply), edit, delete, react.
//! - [`model`], [`error`]: stored rows and the closed error enum.
//! - [`ports`], [`memory`]: storage and git ports, in-memory adapters.
//!
//! Pull requests and reviews are `gitvault_pulls`' (`PullRequest`,
//! `Review`, `PullStore`); reaction emotions are `gitvault_timeline`'s.
//!
//! Not ported: repositioning threads when the pull request head moves
//! (`ensure_synced_with_pull`, outdated detection), the
//! `prx_comment_outside_the_diff` and `positioning` paths, suggested
//! changes, and resolving threads (GraphQL only in legacy).

pub mod diff;
pub mod error;
pub mod memory;
pub mod model;
pub mod placement;
pub mod ports;
pub mod service;

pub use error::ReviewCommentError;
