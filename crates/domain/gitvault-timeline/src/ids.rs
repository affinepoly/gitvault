//! Ids and value types not (yet) in `gitvault_issues::ids`. Defined locally;
//! reported to the coordinator for possible promotion.

pub use gitvault_issues::ids::{CommentId, IssueId, LabelId, MilestoneId, RepoId, TeamId, UserId};

macro_rules! id {
    ($(#[$m:meta])* $name:ident) => {
        $(#[$m])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub struct $name(pub u64);
    };
}

id!(/// Database id of an `issue_events` row.
    IssueEventId);
id!(/// Database id of a reaction row (`issue_reactions`, `issue_comment_reactions`).
    ReactionId);
id!(/// Database id of an `issue_comment_edits` row.
    CommentEditId);
id!(/// Database id of a `cross_references` row.
    CrossReferenceId);
id!(/// Database id of a `pull_request_reviews` row.
    PullRequestReviewId);
id!(/// Database id of a classic project card.
    ProjectCardId);
id!(/// Database id of a classic project (`issue_event_details.subject_id` for project events).
    ProjectId);
id!(/// Database id of an issue type.
    IssueTypeId);
id!(/// Database id of a deployment.
    DeploymentId);
id!(/// Database id of a deployment status.
    DeploymentStatusId);

/// A point in time, microseconds since the Unix epoch (legacy DATETIME(6)).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Timestamp(pub i64);

impl Timestamp {
    /// `(time.to_f * 1000).to_i`, as the timeline cursor key computes it
    /// (packages/pull_requests/app/models/timeline/placeholder.rb:89).
    /// Truncates toward zero like Ruby's `Float#to_i`.
    pub fn millis(self) -> i64 {
        self.0 / 1000
    }
}
