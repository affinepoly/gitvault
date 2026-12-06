//! Issue to discussion conversion rules
//! (packages/discussions/app/models/issue_to_discussion_converter.rb and
//! issue/discussions_dependency.rb:68-106).
//!
//! The pure parts: who may convert, and the discussion built from the issue
//! (`Discussion.from_issue`, discussion.rb:765-774). Copying comments,
//! reactions, edits and subscriptions and closing the issue are done by the
//! service with the issue/timeline ports of the caller.

use gitvault_issues::permissions::{can as can_issue, Access as IssueAccess, IssueAction};
use gitvault_issues::Issue;

use crate::discussion::{Discussion, DiscussionState};
use crate::ids::{CategoryId, CommentId, DiscussionId, IssueNumber};
use crate::permissions::{can_category, Access, CategoryAction};

/// `can_be_converted_by?`: not a pull request, the actor holds
/// `convert_issues_to_discussions`, and may close the issue. The "author
/// blocked the actor" and `can_be_converted_to_discussion?` checks are the
/// caller's.
pub fn can_convert(access: &Access, issue: &Issue) -> bool {
    !issue.is_pull_request()
        && can_category(access, CategoryAction::ConvertIssues)
        && can_issue(&IssueAccess::new(access.user, access.role), IssueAction::Close, issue)
}

/// `Discussion.from_issue` with the conversion finished (`state = :open`,
/// `converted_at`, do_finish_conversion :81-120). `from_issue` sets no
/// number, so `set_number!` takes a fresh one from the shared sequence: the
/// caller passes it in.
/// A locked issue gives a locked discussion (`lock_discussion`, :304-307).
pub fn discussion_from_issue(issue: &Issue, number: IssueNumber, category: CategoryId, comment_count: u64, now: i64) -> Discussion {
    Discussion {
        id: DiscussionId(0),
        repo: issue.repo,
        number,
        category,
        author: Some(issue.author),
        title: issue.title.clone(),
        body: issue.body.clone().unwrap_or_default(),
        state: DiscussionState::Open,
        state_reason: None,
        closed_by: None,
        locked_at: issue.locked.then_some(now),
        allow_reactions: false,
        chosen_comment: None::<CommentId>,
        chosen_by: None,
        chosen_at: None,
        issue: Some(issue.id),
        comment_count,
        upvote_count: 0,
        created_at: now,
        updated_at: now,
    }
}
