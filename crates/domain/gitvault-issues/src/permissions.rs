//! Who may do what, as pure functions over the actor's repository role and
//! authorship.
//!
//! Role grants come from config/system_roles.yml (read :3, write :12-68,
//! admin :69-157, triage :159-189, triage_plus :190-233, maintain :234-...).
//! Author rules come from config/access_control/issues_access.rb. Roles rank
//! read < triage < triage_plus < write < maintain < admin (`RepoRole` `Ord`).
//!
//! Not modelled: blocked users (`actor_blocked_by_repo_owner?`), GitVault Apps
//! and installation tokens (`can_have_granular_permissions?`), custom roles,
//! feature-flagged FGP paths, archived/migrating repositories, and
//! `IssueCreationConfig` (who may open issues). Callers gate those first.

use gitvault_authz::RepoRole;

use crate::ids::UserId;
use crate::issue::{Issue, IssueState};

/// The actor as seen by one repository.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Access {
    /// Explicit role, `None` for an outside user who can only read (public repo).
    pub role: Option<RepoRole>,
    pub user: UserId,
}

impl Access {
    pub fn new(user: UserId, role: Option<RepoRole>) -> Self {
        Self { user, role }
    }

    fn at_least(&self, r: RepoRole) -> bool {
        self.role.is_some_and(|have| have >= r)
    }

    fn is_author(&self, issue: &Issue) -> bool {
        issue.author == self.user
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum IssueAction {
    Close,
    Reopen,
    EditTitleBody,
    AddLabel,
    RemoveLabel,
    Assign,
    SetMilestone,
    SetIssueType,
    MarkAsDuplicate,
    /// Labels, assignees and milestone supplied at creation.
    SetCollabOnlyAttributesOnCreate,
    Lock,
    Unlock,
    CommentWhenLocked,
    Transfer,
    Delete,
    Pin,
    AddSubIssue,
}

/// Whether `access` may perform `action` on `issue`.
pub fn can(access: &Access, action: IssueAction, issue: &Issue) -> bool {
    use IssueAction::*;
    use RepoRole::*;
    let author = access.is_author(issue);
    match action {
        // close_issue: author or anyone with close_issue (triage+) while the
        // issue is open or they closed it; write+ always (issues_access.rb:136-158,
        // system_roles.yml:21,78,167).
        Close => {
            let open_or_own_close = issue.state == IssueState::Open || issue.closed_by == Some(access.user);
            access.at_least(Write) || ((author || access.at_least(Triage)) && open_or_own_close)
        }
        // reopen_issue: author, triage (repo_triagger), writers (issues_access.rb:160-175).
        Reopen => author || access.at_least(Triage),
        // edit_issue: author or edit_issue grant (triage_plus+) (issues_access.rb:264-271,
        // system_roles.yml:58,147,221,294).
        EditTitleBody => author || access.at_least(TriagePlus),
        // add/remove_label, add/remove_assignee, set_milestone, set_issue_type,
        // mark_as_duplicate: triage+ (system_roles.yml:165-177).
        AddLabel | RemoveLabel | Assign | SetMilestone | SetIssueType | MarkAsDuplicate => access.at_least(Triage),
        // set_collab_only_attributes_on_new_issue: writer or triager (issues_access.rb:126-133).
        SetCollabOnlyAttributesOnCreate => access.at_least(Triage),
        // lock_issue / comment_on_locked_issue: triage_plus+ (system_roles.yml:62-63,
        // 225-226); legacy non-FGP path is `repository.writable_by?` (issue.rb:1745-1758).
        Lock | Unlock | CommentWhenLocked => access.at_least(TriagePlus),
        // transfer_issue: contents writer (permissions_dependency.rb:58-69).
        Transfer => access.at_least(Write),
        // delete_issue: admin only (system_roles.yml:85); never a PR (permissions_dependency.rb:83-88).
        Delete => !issue.is_pull_request() && access.at_least(Admin),
        // can_pin_issues?: issues writer (pinned_issues_dependency.rb:37-39); not PRs
        // (pin_dependency.rb:12-13).
        Pin => !issue.is_pull_request() && access.at_least(Write),
        // can_add_sub_issue?: pushable on both repositories (permissions_dependency.rb:300-308).
        AddSubIssue => access.at_least(Write),
    }
}

/// Whether a locked issue blocks `access` from commenting (`locked_for?`,
/// issue.rb:1888-1910): locked and the actor lacks the locked-comment grant.
pub fn locked_for(access: &Access, issue: &Issue) -> bool {
    issue.locked && !can(access, IssueAction::CommentWhenLocked, issue)
}

/// create_repo_label / update_repo_label: triage_plus+ (system_roles.yml:65-66, 228-229).
pub fn can_manage_labels(role: Option<RepoRole>) -> bool {
    role.is_some_and(|r| r >= RepoRole::TriagePlus)
}

/// delete_repo_label / delete_milestone: issue writers (issues_access.rb:296-307).
pub fn can_delete_label_or_milestone(role: Option<RepoRole>) -> bool {
    role.is_some_and(|r| r >= RepoRole::Write)
}

/// create_milestone / update_milestone: triage_plus+ (system_roles.yml:67-68, 230-231).
/// Closing/reopening a milestone is `repo.writable_by?` (milestone.rb:296-307).
pub fn can_manage_milestones(role: Option<RepoRole>) -> bool {
    role.is_some_and(|r| r >= RepoRole::TriagePlus)
}

pub fn can_close_milestone(role: Option<RepoRole>) -> bool {
    role.is_some_and(|r| r >= RepoRole::Write)
}
