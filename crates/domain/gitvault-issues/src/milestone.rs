//! Milestones (legacy packages/issues/app/models/milestone.rb).
//!
//! Milestone numbers come from their own per-repository sequence
//! (`RepositoryMilestonesSequence`, milestone.rb:321-331, 590-595), not the
//! issue/PR sequence.

use crate::error::{Errors, IssueError};
use crate::ids::{MilestoneId, RepoId, UserId};
use crate::validation::{bytesize_message, is_blank, length_message, MYSQL_UNICODE_BLOB_LIMIT};

/// `validates_length_of :title, maximum: 255` (milestone.rb:63).
pub const TITLE_MAX_LENGTH: usize = 255;
/// `DUE_ON_MIN`/`DUE_ON_MAX` years (milestone.rb:24-25).
pub const DUE_ON_MIN_YEAR: i32 = 1900;
pub const DUE_ON_MAX_YEAR: i32 = 2999;

/// `States = %w(open closed)` (milestone.rb:20); default open on create (:71).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MilestoneState {
    Open,
    Closed,
}

impl MilestoneState {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "open" => Some(Self::Open),
            "closed" => Some(Self::Closed),
            _ => None,
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Closed => "closed",
        }
    }
}

/// A calendar date. Legacy stores `due_on` as midnight UTC of the date
/// (`due_on=`, milestone.rb:250-256), so only the date matters.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DueOn {
    pub year: i32,
    pub month: u8,
    pub day: u8,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Milestone {
    pub id: MilestoneId,
    pub repo: RepoId,
    /// Per-repository milestone number.
    pub number: u64,
    pub title: String,
    pub description: Option<String>,
    pub state: MilestoneState,
    pub due_on: Option<DueOn>,
    pub created_by: UserId,
    /// Counts of issues and PRs assigned to the milestone. Legacy denormalizes
    /// these on every issue save (`update_milestone!`, issue.rb:2319-2327);
    /// the in-memory store derives them on read.
    pub open_issues: u64,
    pub closed_issues: u64,
}

impl Milestone {
    /// `progress_percentage` (milestone.rb:187-194).
    pub fn progress_percentage(&self) -> f64 {
        let total = (self.open_issues + self.closed_issues) as f64;
        if total == 0.0 {
            0.0
        } else {
            self.closed_issues as f64 / total * 100.0
        }
    }
}

/// Create/update input.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MilestoneSpec {
    pub title: String,
    pub description: Option<String>,
    pub state: Option<MilestoneState>,
    pub due_on: Option<DueOn>,
}

impl MilestoneSpec {
    pub fn new(title: impl Into<String>) -> Self {
        Self { title: title.into(), description: None, state: None, due_on: None }
    }

    /// Validations at milestone.rb:58-69, except case-sensitive title
    /// uniqueness (:58), which the store checks.
    pub fn validate(&self) -> Result<(), IssueError> {
        let mut e = Errors::default();
        if is_blank(&self.title) {
            e.add("title", "can't be blank");
        }
        if self.title.chars().count() > TITLE_MAX_LENGTH {
            e.add("title", length_message(TITLE_MAX_LENGTH));
        }
        if self.title.len() > MYSQL_UNICODE_BLOB_LIMIT {
            e.add("title", bytesize_message(MYSQL_UNICODE_BLOB_LIMIT));
        }
        if let Some(d) = &self.description {
            if d.len() > MYSQL_UNICODE_BLOB_LIMIT {
                e.add("description", bytesize_message(MYSQL_UNICODE_BLOB_LIMIT));
            }
        }
        if let Some(d) = self.due_on {
            if !(DUE_ON_MIN_YEAR..=DUE_ON_MAX_YEAR).contains(&d.year) {
                e.add("due_date", "must be between year 1900 and 2999");
            }
        }
        e.finish()
    }
}
