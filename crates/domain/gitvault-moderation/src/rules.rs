//! What a blocked user may not do. One function per legacy enforcement
//! site, with its citation and the exact outcome.
//!
//! Inputs are block facts the caller resolves with [`crate::blocks`]
//! (`is_blocked_by`, `owner_blocking`), so a caller that already has them
//! (batch loads) pays nothing extra. Legacy paths are under `packages/`
//! unless they start with `app/` or `config/`.
//!
//! Not every interaction is gated by blocks in legacy. Notably:
//! - REST reaction creation has no block check of its own; only the
//!   interaction-limit validation and, for the UI and GraphQL, [`can_react`].
//! - Starring a repository goes through authzd (`:star_repo`); the block
//!   rule here is the legacy fallback used for non-repository starrables.
//! - Following: blocked pairs simply fail to follow, and the REST endpoint
//!   still answers 204 (app/api/user_followers.rb:113-114).

/// How a denial surfaces.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Denial {
    /// `ensure_not_blocked!` (app/api/app/users_dependency.rb:14-19): 403,
    /// message "Blocked".
    ApiBlocked,
    /// `errors.add(:user, "is blocked")`: full message "User is blocked"; in a
    /// REST 422 `{resource, code: "custom", field: "user", message: "user is blocked"}`
    /// (`Api::Serializer.validation_errors`, app/api/serializer.rb:278-282).
    UserIsBlocked,
    /// `ContentAuthorizationError::ActorBlockedByTargetOwner`
    /// (stars/app/models/content_authorization_error/actor_blocked_by_target_owner.rb):
    /// 403 "You can't perform that action at this time.".
    ActorBlockedByTargetOwner,
    /// Collaborator invitation, `errors.add(:base, "User is blocked")`
    /// (repositories/app/models/repository/membership_dependency.rb:548-555).
    CollaboratorBlocked,
    /// `errors.add(:base, "User has blocked you")` (membership_dependency.rb:557-560).
    CollaboratorHasBlockedYou,
    /// `errors.add(:invitee, "is blocking inviter")`
    /// (orgs/app/models/organization_invitation.rb:822).
    InviteeBlockingInviter,
    /// `AddMemberStatus::BLOCKED` (orgs/app/models/team.rb:1533-1536).
    TeamMemberBlocked,
    /// GraphQL `removeReaction` (app/platform/mutations/remove_reaction.rb:50-52).
    ReactionBlocked,
    /// `"Failed to create comment: User is blocked"`
    /// (pull_requests/app/models/create_new_pull_request_review_comment_orchestration.rb:87-92).
    ReviewCommentBlocked,
}

impl Denial {
    /// The user-facing message (full message for validations).
    pub fn message(self) -> &'static str {
        match self {
            Self::ApiBlocked => "Blocked",
            Self::UserIsBlocked | Self::CollaboratorBlocked => "User is blocked",
            Self::ActorBlockedByTargetOwner => "You can't perform that action at this time.",
            Self::CollaboratorHasBlockedYou => "User has blocked you",
            Self::InviteeBlockingInviter => "Invitee is blocking inviter",
            Self::TeamMemberBlocked => "blocked",
            Self::ReactionBlocked => "User is blocked from reacting to this subject.",
            Self::ReviewCommentBlocked => "Failed to create comment: User is blocked",
        }
    }

    /// The REST status where the denial is rendered directly.
    pub fn status(self) -> u16 {
        match self {
            Self::ApiBlocked | Self::ActorBlockedByTargetOwner | Self::ReactionBlocked => 403,
            _ => 422,
        }
    }

    /// For [`Denial::UserIsBlocked`] in a 422: the error entry's `field` and
    /// `message` (the resource is the model name, such as `Issue`).
    pub fn validation_entry(self) -> Option<(&'static str, &'static str)> {
        match self {
            Self::UserIsBlocked => Some(("user", "user is blocked")),
            Self::InviteeBlockingInviter => Some(("invitee", "invitee is blocking inviter")),
            _ => None,
        }
    }
}

type Rule = Result<(), Denial>;

fn deny_if(cond: bool, d: Denial) -> Rule {
    if cond {
        Err(d)
    } else {
        Ok(())
    }
}

/// `ensure_not_blocked!(user, owner_id)` (app/api/app/users_dependency.rb:14-19):
/// the caller is blocked by `owner`. Anonymous and the owner pass. REST
/// call sites: issue update (app/api/issues.rb:1253), issue comment create
/// (app/api/issue_comments.rb:163), organization membership set, with the
/// target user as owner (app/api/organization_members.rb:256), issue import
/// (app/api/import_issues.rb:10), gist comment create (app/api/gist_comments.rb:38).
pub fn ensure_not_blocked(actor_is_owner: bool, blocked_by_owner: bool) -> Rule {
    deny_if(!actor_is_owner && blocked_by_owner, Denial::ApiBlocked)
}

/// Issue (and pull request issue) creation:
/// `validate :ensure_creator_is_not_blocked, on: :create, unless: :importing?`
/// (issues/app/models/issue.rb:138, 2346-2350): the repository owner blocks
/// the author, unless the issue is being transferred.
pub fn issue_create(owner_blocking: bool, transfer: bool, importing: bool) -> Rule {
    deny_if(!importing && !transfer && owner_blocking, Denial::UserIsBlocked)
}

/// Issue comment save (issues/app/models/issue_comment.rb:130, 942-950): on
/// every save except hiding/unhiding and transfers; push access passes;
/// otherwise blocked by the repository owner or the issue author.
pub fn issue_comment(hidden_change_or_transfer: bool, user_can_push: bool, blocked_by_owner_or_issue_author: bool) -> Rule {
    deny_if(!hidden_change_or_transfer && !user_can_push && blocked_by_owner_or_issue_author, Denial::UserIsBlocked)
}

/// Commit comment create (pull_requests/app/models/commit_comment.rb:55,
/// 622-626): blocked by the repository owner, the committer or the commit
/// author. No push-access exemption.
pub fn commit_comment(blocked_by_owner_committer_or_author: bool) -> Rule {
    deny_if(blocked_by_owner_committer_or_author, Denial::UserIsBlocked)
}

/// `PullRequest#blocked_from_reviewing?` (pull_requests/app/models/pull_request.rb:5279-5289):
/// blocked by the pull request author without push access, or blocked by
/// the repository owner.
pub fn blocked_from_reviewing(blocked_by_pr_author: bool, reviewer_can_push: bool, owner_blocking: bool) -> bool {
    (blocked_by_pr_author && !reviewer_can_push) || owner_blocking
}

/// Review save (pull_request_review.rb:67, 1895-1902; unless only the hidden
/// flag changes) and review comment save (pull_request_review_comment.rb:1333-1339,
/// create_reply_pull_request_review_comment_orchestration.rb:270-271):
/// `errors.add(:user, "is blocked")`.
pub fn review(blocked_from_reviewing: bool) -> Rule {
    deny_if(blocked_from_reviewing, Denial::UserIsBlocked)
}

/// New review comment orchestration (create_new_pull_request_review_comment_orchestration.rb:87-92).
pub fn new_review_comment(blocked_from_reviewing: bool) -> Rule {
    deny_if(blocked_from_reviewing, Denial::ReviewCommentBlocked)
}

/// Milestone create (issues/app/models/milestone.rb:64, 573-577): the
/// repository owner blocks the creator.
pub fn milestone_create(owner_blocking: bool) -> Rule {
    deny_if(owner_blocking, Denial::UserIsBlocked)
}

/// `async_user_can_react_to?` (issues/app/models/reaction/common.rb:266-280),
/// the block part: blocked by the subject's author or by its reaction admin
/// (the repository owner).
pub fn can_react(blocked_by_subject_author: bool, blocked_by_reaction_admin: bool) -> bool {
    !blocked_by_subject_author && !blocked_by_reaction_admin
}

/// GraphQL `removeReaction` (app/platform/mutations/remove_reaction.rb:50-52).
pub fn remove_reaction(blocked_by_reaction_admin: bool) -> Rule {
    deny_if(blocked_by_reaction_admin, Denial::ReactionBlocked)
}

/// Review requests (pull_requests/app/models/pull_request/review_requests_dependency.rb:339-340):
/// user reviewers who block the requesting actor are dropped silently.
pub fn keep_reviewer(reviewer_blocks_actor: bool) -> bool {
    !reviewer_blocks_actor
}

/// Assignees (issues/app/models/issue/assignment_dependency.rb:276-306):
/// a candidate who blocks the modifying user is not assignable. After save,
/// only assignments the blocked user made count, so a blocker stays
/// assigned unless the blocked user assigned them.
pub fn assignable(candidate_blocks_modifier: bool, after_save: bool, assigned_by_modifier: bool) -> bool {
    !(candidate_blocks_modifier && (!after_save || assigned_by_modifier))
}

/// `can_fork?` (repositories/app/models/user/repository_forking_dependency.rb:38-41):
/// the repository owner blocks the user ("we don't want forks from blocked
/// users to show in the fork queue or network graphs").
pub fn can_fork(owner_blocking: bool) -> bool {
    !owner_blocking
}

/// Starring (stars/app/models/content_authorizer/star_authorizer.rb:17-31, 54-56):
/// the starrable's owner blocks the actor.
pub fn star(blocked_by_owner: bool) -> Rule {
    deny_if(blocked_by_owner, Denial::ActorBlockedByTargetOwner)
}

/// Following (profiles/app/models/user/follow_dependency.rb:87-105, 152-163):
/// `follow` first unblocks a user the follower blocks, then fails if a
/// block remains in either direction.
pub fn can_follow(follower_blocks_target_after_unblock: bool, target_blocks_follower: bool) -> bool {
    !follower_blocks_target_after_unblock && !target_blocks_follower
}

/// Collaborator invitation (repositories/app/models/repository/membership_dependency.rb:548-560):
/// the invitee is blocked by the owner (or, for an organization, by one of
/// its admins), or the invitee blocks one of the inviters.
pub fn collaborator_add(addee_blocked_by_owner: bool, addee_blocked_by_org_admin: bool, addee_blocks_adder: bool) -> Rule {
    if addee_blocked_by_owner || addee_blocked_by_org_admin {
        return Err(Denial::CollaboratorBlocked);
    }
    deny_if(addee_blocks_adder, Denial::CollaboratorHasBlockedYou)
}

/// Team membership (orgs/app/models/team.rb:1533-1536, 3148): the user blocks
/// the organization, or the adder is blocked by the user.
pub fn team_add(user_blocks_org: bool, adder_blocked_by_user: bool) -> Rule {
    deny_if(user_blocks_org || adder_blocked_by_user, Denial::TeamMemberBlocked)
}

/// Organization invitation (orgs/app/models/organization_invitation.rb:822):
/// the invitee blocks the inviter.
pub fn org_invitation(inviter_blocked_by_invitee: bool) -> Rule {
    deny_if(inviter_blocked_by_invitee, Denial::InviteeBlockingInviter)
}

/// The `issue_author` allowance in config/access_control/issues_access.rb
/// (`reopen_issue` :164, `set_milestone` :181, `triage_issue` :235,
/// `edit_issue` :268, and the `custom_role_update_issue` context check
/// :198-204): an author blocked by the repository owner loses the author
/// rights (other roles still apply).
pub fn issue_author_rights(author_blocked_by_owner: bool) -> bool {
    !author_blocked_by_owner
}

/// `Repository#blocked_from_commenting?` (community_and_safety/app/models/repository/ignore_dependency.rb:33-41):
/// public repositories only; push access passes; blocked by the owner or
/// by the commentable's author.
pub fn blocked_from_commenting(repo_private: bool, user_can_push: bool, owner_blocking: bool, blocked_by_author: bool) -> bool {
    !repo_private && !user_can_push && (owner_blocking || blocked_by_author)
}

/// Mentions (issues/app/models/issue.rb:1526): no mention notification when
/// the mentionee blocks the author.
pub fn mention_notifies(author_blocked_by_mentionee: bool) -> bool {
    !author_blocked_by_mentionee
}

/// Closing references (issues/app/models/close_issue_reference.rb:373-377):
/// a reference is dropped when the issue or pull request author blocks the
/// creator, or the creator blocks either author.
pub fn close_reference_allowed(any_author_blocks_creator: bool, creator_blocks_any_author: bool) -> bool {
    !any_author_blocks_creator && !creator_blocks_any_author
}

/// Timeline events (issues/app/models/issue_event.rb:1208): events whose
/// actor the viewer blocks are hidden from that viewer.
pub fn event_visible(viewer_blocks_actor: bool) -> bool {
    !viewer_blocks_actor
}

/// `avoidable_reason_for(*users)` (ignore_dependency.rb:117-122): why a user
/// should avoid others, used to suppress notifications.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AvoidReason {
    BadActor,
    Ignore,
    IgnoredBy,
}

pub fn avoidable_reason(any_bad_actor: bool, blocking_any: bool, blocked_by_any: bool) -> Option<AvoidReason> {
    if any_bad_actor {
        Some(AvoidReason::BadActor)
    } else if blocking_any {
        Some(AvoidReason::Ignore)
    } else if blocked_by_any {
        Some(AvoidReason::IgnoredBy)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decisions() {
        assert_eq!(ensure_not_blocked(false, true), Err(Denial::ApiBlocked));
        assert_eq!(ensure_not_blocked(true, true), Ok(()));
        assert_eq!(issue_create(true, true, false), Ok(()));
        assert_eq!(issue_comment(false, true, true), Ok(()));
        assert_eq!(issue_comment(false, false, true).unwrap_err().validation_entry(), Some(("user", "user is blocked")));
        assert!(blocked_from_reviewing(false, true, true));
        assert!(!blocked_from_reviewing(true, true, false));
        assert_eq!(star(true).unwrap_err().message(), "You can't perform that action at this time.");
        assert_eq!(collaborator_add(false, false, true).unwrap_err().message(), "User has blocked you");
        assert!(assignable(true, true, false));
        assert!(!assignable(true, false, false));
        assert!(!blocked_from_commenting(true, false, true, true));
        assert_eq!(avoidable_reason(false, false, true), Some(AvoidReason::IgnoredBy));
    }
}
