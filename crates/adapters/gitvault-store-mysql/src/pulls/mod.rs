//! MySQL adapters for the pull request ports of `gitvault-pulls`, reading and
//! writing the legacy `issues_pull_requests` tables in place:
//!
//! - [`store::MysqlPullStore`]: `PullStore` over `pull_requests`, `issues`,
//!   `pull_request_reviews`, `pull_request_review_comments` (counts only),
//!   `review_requests`, `pull_request_reviews_review_requests`, `issue_events`
//!   and `issue_event_details`.
//! - [`queries`]: what the endpoints need beyond `PullStore` (listing,
//!   updating, timestamps, review deletion, author counts, id reservations).
//! - [`backing::MysqlIssueBacking`]: `IssueBacking` over `issues` and
//!   `issue_events`, with numbers from [`sequence`] (`repository_sequences`,
//!   `repositories` keyspace).
//!
//! Every legacy integer enum and string discriminator is in [`legacy`], with
//! its definition cited; the pure row mappings are in [`rows`].
//!
//! # Storage mapping
//!
//! | Model | Legacy storage |
//! |---|---|
//! | `PullRequest.id`, base/head repo, ref, sha | `pull_requests` |
//! | `.issue_id`, `.number`, `.title`, `.body`, `.issue_open` | backing `issues` row (`issues.pull_request_id = pull_requests.id`); body is zstd in `compressed_body` |
//! | `.author` | `pull_requests.user_id` (falls back to `issues.user_id`) |
//! | `.reviewable_state` | `reviewable_state`; `work_in_progress` written as `draft?` (alias `draft`, pull_request.rb:1087) |
//! | `.merged` | `merged_at` non-NULL; `by` = actor of the last `merged` event (or the `closed` event carrying the merge sha, for `merged_indirectly`); `base_sha` = `base_sha_on_merge` |
//! | `.base/.head.owner_login` | not stored (legacy derives it from `base_user_id`/`head_user_id` -> `users`); always `None` on read |
//! | `Review` | `pull_request_reviews`; `comment_count` = `COUNT(pull_request_review_comments)` for the review |
//! | `ReviewDismissed` | `issue_events` (`review_dismissed`) + `issue_event_details` |
//! | `ReviewRequest` | `review_requests` (`dismissed` = `dismissed_at` non-NULL); `fulfilled_by` from `pull_request_reviews_review_requests` |
//!
//! # Atomicity
//!
//! All tables except `repository_sequences` are in one keyspace, so each
//! multi-statement write is one transaction on the `issues_pull_requests`
//! pool. See each method for what it covers. The number allocation is a
//! single atomic `UPDATE` in the `repositories` keyspace.

pub mod backing;
pub mod legacy;
pub mod queries;
pub mod store;
pub mod rows;
pub mod sequence;

pub use backing::MysqlIssueBacking;
pub use queries::PullTimes;
pub use store::MysqlPullStore;

pub use crate::map_error;

use gitvault_core::StorageError;

/// Shorthand for a `StorageError::Other` describing bad legacy data.
pub(crate) fn bad_data(msg: impl Into<String>) -> StorageError {
    StorageError::Other(msg.into())
}

/// `map_err` adapter for a fixed table.
pub(crate) fn se(table: &'static str) -> impl Fn(sqlx::Error) -> StorageError {
    move |e| map_error(&e, table)
}
