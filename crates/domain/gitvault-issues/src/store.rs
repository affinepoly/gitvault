//! The `IssueStore` port. Adapters must make every method atomic; in
//! particular number allocation must never hand out the same number twice.

use std::future::Future;

use crate::error::IssueError;
use crate::ids::{IssueId, IssueNumber, LabelId, MilestoneId, RepoId, UserId};
use crate::issue::{Issue, NewIssue};
use crate::label::{Label, LabelSpec};
use crate::milestone::{Milestone, MilestoneSpec};
use crate::sub_issue::SubIssueGraph;


pub trait IssueStore: Send + Sync {
    // ---- numbering -------------------------------------------------------

    /// Takes the next number of the repository's issue/PR sequence
    /// (`Sequence.next(repository)`, packages/substrate/app/models/sequence.rb:149-171,
    /// an `UPDATE ... number = LAST_INSERT_ID(number + 1)`). Pull requests use
    /// this when they create their backing issue through another path. The
    /// sequence is created on first use (legacy raises if it is missing).
    ///
    /// Not gap-free: like legacy, a number taken by a create that later fails
    /// is not returned to the sequence.
    fn allocate_number<'a>(&'a self, repo: RepoId) -> impl Future<Output = Result<IssueNumber, IssueError>> + Send + 'a;

    /// Current value of the sequence (0 if none) (`Sequence.get`, sequence.rb:73-87).
    fn current_number<'a>(&'a self, repo: RepoId) -> impl Future<Output = Result<u64, IssueError>> + Send + 'a;

    // ---- issues ----------------------------------------------------------

    /// Validates and inserts. The number is `new.number` when non-zero and
    /// unused in the repository, raising the sequence to it if higher;
    /// otherwise the next sequence number (`set_number`, issue.rb:3167-3176).
    fn create_issue<'a>(&'a self, new: NewIssue, assignee_limit: usize) -> impl Future<Output = Result<Issue, IssueError>> + Send + 'a;

    fn issue<'a>(&'a self, repo: RepoId, number: IssueNumber) -> impl Future<Output = Result<Option<Issue>, IssueError>> + Send + 'a;

    fn issue_by_id<'a>(&'a self, id: IssueId) -> impl Future<Output = Result<Option<Issue>, IssueError>> + Send + 'a;

    /// Replaces the stored row (matched by id). Labels and milestone must
    /// belong to the issue's repository. The store owns the timestamps and
    /// the comment counter: `created_at` and `comments` keep their stored
    /// values, `closed_at` is set on the first close and cleared on reopen,
    /// and `updated_at` is bumped (the in-memory store bumps it only when
    /// the row changed, as ActiveRecord does).
    fn save_issue<'a>(&'a self, issue: &'a Issue) -> impl Future<Output = Result<(), IssueError>> + Send + 'a;

    /// Sets `issue_comments_count` (`update_issue_comments_count`,
    /// issue.rb:2884-2886: `update_attribute`, so `updated_at` is bumped
    /// when the count changes and left alone when it does not).
    fn update_comment_count<'a>(&'a self, id: IssueId, count: u64) -> impl Future<Output = Result<(), IssueError>> + Send + 'a;

    /// Issues and PR-backing issues of a repository, by number.
    fn list_issues<'a>(&'a self, repo: RepoId) -> impl Future<Output = Result<Vec<Issue>, IssueError>> + Send + 'a;
    /// Open issues and pull requests of a repository: legacy
    /// `open_issues_count`, which counts both.
    ///
    /// # Parameters:
    /// - `repo`: the repository.
    ///
    /// # Note
    /// The default counts [`IssueStore::list_issues`]; stores with a query
    /// language override it with a count.
    ///
    /// # Returns
    /// The number of open issues and pull requests.
    ///
    /// # Errors
    /// When the store cannot be read.
    fn open_issue_count<'a>(&'a self, repo: RepoId) -> impl Future<Output = Result<u64, IssueError>> + Send + 'a {
        async move {
            let issues = self.list_issues(repo).await?;
            Ok(issues.iter().filter(|i| i.state == crate::issue::IssueState::Open).count() as u64)
        }
    }

    /// Deletes an issue (never a PR's backing issue) and its pin and sub-issue edges.
    fn delete_issue<'a>(&'a self, id: IssueId) -> impl Future<Output = Result<(), IssueError>> + Send + 'a;

    // ---- labels ----------------------------------------------------------

    /// Normalizes, validates and inserts; names are unique case-insensitively
    /// ("has already been taken", labelable.rb:189-196).
    fn create_label<'a>(&'a self, repo: RepoId, spec: LabelSpec) -> impl Future<Output = Result<Label, IssueError>> + Send + 'a;

    fn update_label<'a>(&'a self, id: LabelId, spec: LabelSpec) -> impl Future<Output = Result<Label, IssueError>> + Send + 'a;

    /// Deletes a label and removes it from every issue.
    fn delete_label<'a>(&'a self, id: LabelId) -> impl Future<Output = Result<(), IssueError>> + Send + 'a;

    /// Case-insensitive lookup (`Label.find_by_name`, label.rb:100-102).
    fn label_by_name<'a>(&'a self, repo: RepoId, name: &'a str) -> impl Future<Output = Result<Option<Label>, IssueError>> + Send + 'a;

    fn list_labels<'a>(&'a self, repo: RepoId) -> impl Future<Output = Result<Vec<Label>, IssueError>> + Send + 'a;

    /// Inserts `default_labels()` for a new repository, skipping names that exist.
    fn create_default_labels<'a>(&'a self, repo: RepoId) -> impl Future<Output = Result<Vec<Label>, IssueError>> + Send + 'a;

    // ---- milestones ------------------------------------------------------

    /// Validates and inserts, numbering from the milestone sequence; titles
    /// are unique case-sensitively (milestone.rb:58).
    fn create_milestone<'a>(&'a self, repo: RepoId, spec: MilestoneSpec, by: UserId) -> impl Future<Output = Result<Milestone, IssueError>> + Send + 'a;

    fn update_milestone<'a>(&'a self, id: MilestoneId, spec: MilestoneSpec) -> impl Future<Output = Result<Milestone, IssueError>> + Send + 'a;

    /// Deletes and clears it from issues (`NullifyMilestoneIdReferencesJob`).
    fn delete_milestone<'a>(&'a self, id: MilestoneId) -> impl Future<Output = Result<(), IssueError>> + Send + 'a;

    /// With live open/closed counts over issues and PRs.
    fn milestone<'a>(&'a self, repo: RepoId, number: u64) -> impl Future<Output = Result<Option<Milestone>, IssueError>> + Send + 'a;

    fn list_milestones<'a>(&'a self, repo: RepoId) -> impl Future<Output = Result<Vec<Milestone>, IssueError>> + Send + 'a;

    // ---- pins ------------------------------------------------------------

    /// Pins an issue. `Ok(false)` when it is already pinned or the repository
    /// has `PINNED_ISSUES_LIMIT` pins; `Invalid` for a PR (pin_dependency.rb:9-16).
    fn pin<'a>(&'a self, issue: IssueId) -> impl Future<Output = Result<bool, IssueError>> + Send + 'a;

    fn unpin<'a>(&'a self, issue: IssueId) -> impl Future<Output = Result<bool, IssueError>> + Send + 'a;

    /// Pinned issue ids in pin order.
    fn pinned<'a>(&'a self, repo: RepoId) -> impl Future<Output = Result<Vec<IssueId>, IssueError>> + Send + 'a;

    // ---- sub-issues ------------------------------------------------------

    /// Adds `child` under `parent` after `SubIssueGraph::check_add`.
    fn add_sub_issue<'a>(&'a self, parent: IssueId, child: IssueId) -> impl Future<Output = Result<(), IssueError>> + Send + 'a;

    fn remove_sub_issue<'a>(&'a self, parent: IssueId, child: IssueId) -> impl Future<Output = Result<bool, IssueError>> + Send + 'a;

    fn sub_issue_graph<'a>(&'a self) -> impl Future<Output = Result<SubIssueGraph, IssueError>> + Send + 'a;
}

