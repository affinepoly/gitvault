//! Who may do what, as pure functions over the actor's repository role and
//! authorship.
//!
//! Role grants come from config/system_roles.yml: write :37-52, admin
//! :111-134, triage :178-187, triage_plus :209-233, maintain :268-284.
//! Summary:
//! - create/edit discussion category: triage_plus, write, maintain, admin;
//! - delete category, create announcement: maintain, admin;
//! - delete discussion, toggle answer, close/reopen, edit category on a
//!   discussion, edit/delete comments, convert issues: triage and up;
//! - spotlights (repository pins): write and up.
//!
//! The authzd policies behind `toggle_discussion_lock`,
//! `create_discussion_comment` and the author rules are not in the legacy
//! tree (only their policy versions, packages/app_security/app/models/permissions/policy_version.rb).
//! Assumed here: lock needs triage (announcement categories need
//! `create_discussion_announcement`, locking_dependency.rb:62-84);
//! anyone who can read may create discussions, comment, upvote and vote;
//! the discussion author may edit, close, reopen and choose the answer;
//! comment authors may edit and delete their comments.
//!
//! Not modelled (callers gate first): blocked users, interaction limits,
//! unverified emails, spammy accounts, GitVault App permissions.

use gitvault_authz::RepoRole;

use crate::category::Category;
use crate::discussion::Discussion;
use crate::ids::UserId;

/// The actor as seen by one repository.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Access {
    pub user: UserId,
    /// Explicit role; `None` for an outside user on a readable repository.
    pub role: Option<RepoRole>,
}

impl Access {
    pub fn new(user: UserId, role: Option<RepoRole>) -> Self {
        Self { user, role }
    }

    pub fn at_least(&self, r: RepoRole) -> bool {
        self.role.is_some_and(|have| have >= r)
    }

    /// `repo.writable_by?` (used by `locked_for?`, locking_dependency.rb:19-35).
    pub fn writer(&self) -> bool {
        self.at_least(RepoRole::Write)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DiscussionAction {
    Comment,
    EditTitleBody,
    ChangeCategory,
    Delete,
    ToggleAnswer,
    Lock,
    Close,
    Reopen,
    Upvote,
    PollVote,
    PinToCategory,
    Spotlight,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CategoryAction {
    Create,
    Edit,
    Delete,
    /// `create_discussion_announcement` (repository_discussions_dependency.rb:306-325).
    CreateAnnouncement,
    ConvertIssues,
}

/// Repository-level actions.
pub fn can_category(access: &Access, action: CategoryAction) -> bool {
    use RepoRole::*;
    match action {
        CategoryAction::Create | CategoryAction::Edit => access.at_least(TriagePlus),
        CategoryAction::Delete | CategoryAction::CreateAnnouncement => access.at_least(Maintain),
        CategoryAction::ConvertIssues => access.at_least(Triage),
    }
}

/// Whether `access` may perform `action` on `d` (in category `cat`).
pub fn can(access: &Access, action: DiscussionAction, d: &Discussion, cat: &Category) -> bool {
    use DiscussionAction::*;
    use RepoRole::*;
    let author = d.author == Some(access.user);
    // locked_for?: locked and not a writer (locking_dependency.rb:19-35).
    let locked_for = d.locked() && !access.writer();
    match action {
        // can_comment? (discussion.rb:1179-1189)
        Comment => !d.publishable() && !locked_for,
        EditTitleBody => (author && !locked_for) || access.at_least(Write),
        ChangeCategory => author || access.at_least(Triage),
        Delete => access.at_least(Triage),
        ToggleAnswer => author || access.at_least(Triage),
        Lock => {
            if cat.supports_announcements {
                can_category(access, CategoryAction::CreateAnnouncement)
            } else {
                access.at_least(Triage)
            }
        }
        Close | Reopen => author || access.at_least(Triage),
        // reactions_locked_for? (locking_dependency.rb:42-55)
        Upvote => !(d.locked() && !d.allow_reactions && !access.writer()),
        PollVote => true,
        PinToCategory | Spotlight => access.at_least(Write),
    }
}
