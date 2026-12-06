//! Discussions (legacy `packages/discussions`). Domain only: models,
//! validation with the legacy messages, permission predicates, the
//! [`DiscussionStore`] port with an in-memory adapter, the
//! [`DiscussionService`] that applies the rules, and webhook event data.
//!
//! Numbering: repository discussions take their numbers from the same
//! per-repository sequence as issues and pull requests (`Discussion#set_number!`,
//! packages/discussions/app/models/discussion.rb:1807-1811, `Sequence.next(repository)`).
//! The [`NumberSequence`] port is implemented over any
//! [`gitvault_issues::IssueStore`] by [`IssueSequence`], so a deployment that
//! shares one `IssueStore` between issues and discussions shares the sequence.
//!
//! Organization discussions are discussions in the repository the
//! organization designates (`OrganizationDiscussionConfig`,
//! packages/discussions/app/models/organization_discussion_config.rb:15-16).

pub mod category;
pub mod comment;
pub mod convert;
pub mod discussion;
pub mod error;
pub mod events;
pub mod ids;
pub mod memory;
pub mod permissions;
pub mod poll;
pub mod sequence;
pub mod service;
pub mod store;
mod validation;

pub use category::{initial_categories, slug_for_name, Category, CategorySpec, DiscussionFormat, MAX_CATEGORIES_PER_REPO};
pub use comment::{AnswerDisallowReason, Comment, NewComment};
pub use discussion::{CloseReason, Discussion, DiscussionState, NewDiscussion, StateReason, TITLE_BYTESIZE_LIMIT};
pub use error::{DiscussionError, ValidationError};
pub use events::{CommentEvent, CommentEventAction, DiscussionEvent, DiscussionEventAction, EditChanges, Event};
pub use ids::{CategoryId, CommentId, DiscussionId, OrgId, PollId, PollOptionId};
pub use memory::MemDiscussionStore;
pub use permissions::{can, can_category, Access, CategoryAction, DiscussionAction};
pub use poll::{Poll, PollOption, PollSpec};
pub use sequence::{IssueSequence, MemSequence, NumberSequence};
pub use service::{DiscussionEdit, DiscussionService, SPOTLIGHT_LIMIT_PER_REPOSITORY};
pub use store::DiscussionStore;

#[cfg(test)]
mod tests;
