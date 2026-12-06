//! Identifiers. Users, repositories and numbers are shared with issues
//! (`gitvault_issues::ids`): a discussion number is an [`IssueNumber`]
//! because both come from one sequence.

pub use gitvault_issues::ids::{IssueId, IssueNumber, RepoId, UserId};

macro_rules! id {
    ($(#[$m:meta])* $name:ident) => {
        $(#[$m])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub struct $name(pub u64);
    };
}

id!(/// `discussions.id`.
    DiscussionId);
id!(/// `discussion_comments.id`.
    CommentId);
id!(/// `discussion_categories.id`.
    CategoryId);
id!(/// `discussion_polls.id`.
    PollId);
id!(/// `discussion_poll_options.id`.
    PollOptionId);
id!(/// Organization account id.
    OrgId);
