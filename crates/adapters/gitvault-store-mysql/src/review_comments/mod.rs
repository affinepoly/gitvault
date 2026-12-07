//! MySQL adapter for the review comment port of `gitvault-review-comments`,
//! over the legacy `issues_pull_requests` tables:
//!
//! - [`store::MysqlCommentStore`]: `CommentStore` over
//!   `pull_request_review_threads`, `pull_request_review_comments` and
//!   `pull_request_review_comment_reactions`.
//! - [`positioning::Positioning`]: the `original_positioning` /
//!   `latest_positioning` JSON columns.
//!
//! # Storage mapping
//!
//! | Model | Legacy storage |
//! |---|---|
//! | `Thread.pull_number` | the backing `issues.number` |
//! | `Thread.subject_type` | `subject_type` (`SUBJECT_TYPES = %i[line file]`, 0 and 1) |
//! | `Thread.diff_hunk` | zstd in `compressed_diff_hunk` (`CompressedBinary`) |
//! | `Thread.original_base_commit_id` | `original_base_commit_id` and `original_start_commit_id`; `original_end_commit_id` is `original_commit_id` (positioner `Columns::Immutable`, written at creation) |
//! | `Thread.line`, `.start_line`, `.start_side` | `latest_positioning` (`line` or `end_line`, `start_line`, `start_commit_oid` = base for the left side); `blob_position + 1` when there is no position; `None` when `outdated` |
//! | `Thread.original_line`, `.original_start_line` | `original_positioning`, with the same fallback |
//! | `Thread.resolved` | `resolved_at` non-NULL |
//! | blob columns | `blob_position` (0-based), `blob_path`, `blob_commit_oid` of the position, as `Columns::BlobLine`/`BlobFile` |
//! | `Comment.state` | `state` (pending 0, submitted 1, pull_request_review_comment.rb:75-78) |
//! | `Comment.body` | `body` (plain; `formatter` left NULL) |
//! | `Reaction.emotion` | `content` = `Emotion::content()` |
//!
//! Review ids come from [`crate::pulls::MysqlPullStore::reserve_review_id`],
//! so the review `PullStore::save_review` writes next claims the row.
//! `create` and `delete_comment` are one transaction each.

pub mod positioning;
pub mod store;

pub use positioning::Positioning;
pub use store::MysqlCommentStore;
