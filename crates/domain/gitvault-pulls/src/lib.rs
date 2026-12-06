//! Pull requests and reviews (legacy `packages/pull_requests`). Domain only:
//! no HTTP.
//!
//! - [`model`]: the pull request record, its state, and create validations.
//! - [`mergeability`]: the `mergeable_state` enum and its pure derivation.
//! - [`merge_method`]: merge/squash/rebase, which are allowed, and the
//!   default commit title and message per repository settings.
//! - [`reviews`]: review states and transitions, dismissal, stale-review
//!   dismissal on push, and the required-review evaluation.
//! - [`review_requests`], [`review_comments`]: data models.
//! - [`ports`], [`memory`]: storage and git ports with in-memory adapters.
//! - [`service`]: opening a pull request and merging it through
//!   `gitvault_core::UpdateRefService`, so protections and hooks apply.
//!
//! In legacy every pull request is backed by an `issues` row and shares its
//! number. This crate depends only on `gitvault_issues::ids`; the
//! [`ports::IssueBacking`] port is bound to the issues store by the caller.

pub mod error;
pub mod memory;
pub mod merge_method;
pub mod mergeability;
pub mod model;
pub mod ports;
pub mod review_comments;
pub mod review_requests;
pub mod reviews;
pub mod service;
mod text;

pub use error::{FieldError, MergeFailCode, MergeFailure, PullError};
pub use merge_method::{MergeMethod, MergeMethodStatus};
pub use mergeability::{MergeabilityInputs, MergeableState};
pub use model::{BranchSide, NewPullRequest, PullRequest, PullState, ReviewableState};
pub use reviews::{Review, ReviewState};
