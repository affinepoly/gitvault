//! Issues, labels, milestones and sub-issues (legacy `packages/issues`,
//! `packages/hierarchy`). Domain only: validation, state rules, permission
//! predicates and the `IssueStore` port with an in-memory adapter.
//!
//! Pull requests share the per-repository number sequence with issues
//! (legacy `Issue#set_number`, packages/issues/app/models/issue.rb:3167-3176);
//! other crates allocate from it with [`IssueStore::allocate_number`].

pub mod error;
pub mod ids;
pub mod issue;
pub mod label;
pub mod memory;
pub mod milestone;
pub mod permissions;
pub mod references;
pub mod store;
pub mod sub_issue;
pub mod validation;

pub use error::{IssueError, ValidationError};
pub use issue::{
    Issue, IssueKind, IssueState, LockReason, NewIssue, StateReason, ASSIGNEE_LIMIT,
    BODY_BYTESIZE_LIMIT, BODY_CHAR_LIMIT, LABEL_LIMIT, PINNED_ISSUES_LIMIT, TITLE_BYTESIZE_LIMIT,
};
pub use label::{default_labels, Label, LabelSpec};
pub use memory::MemIssueStore;
pub use milestone::{Milestone, MilestoneSpec, MilestoneState};
pub use permissions::{Access, IssueAction};
pub use store::IssueStore;
pub use sub_issue::{SubIssueGraph, MAXIMUM_BREADTH, MAXIMUM_HEIGHT};

#[cfg(test)]
mod tests;
