//! Identifiers shared by issues, timeline, pull requests and notifications.
//!
//! In legacy every pull request is backed by an `issues` row (the PR's
//! number is the issue's number), so these ids are shared across crates.
//! Owned by the coordinator: do not change existing items without agreement;
//! adding new ones is fine.

pub use gitvault_core::ids::RepoId;

macro_rules! id {
    ($(#[$m:meta])* $name:ident) => {
        $(#[$m])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub struct $name(pub u64);
    };
}

id!(/// Database id of a user (or bot) account.
    UserId);
id!(/// Database id of an `issues` row (also backs every pull request).
    IssueId);
id!(/// Per-repository number shared by issues and pull requests (`#123`).
    IssueNumber);
id!(/// Database id of a `pull_requests` row.
    PullRequestId);
id!(LabelId);
id!(MilestoneId);
id!(/// Database id of an issue or PR comment.
    CommentId);
id!(TeamId);
