//! Issue events: the closed set of event types and their payloads.
//!
//! Legacy: packages/issues/app/models/issue_event.rb (type lists),
//! packages/issues/app/models/issue_event_detail.rb (payload columns) and
//! app/api/serializer/issues_dependency.rb:366-480 (`issue_event_meta_data`,
//! the per-type REST fields).

use crate::error::FieldError;
use crate::ids::{
    DeploymentId, DeploymentStatusId, IssueEventId, IssueId, IssueTypeId, LabelId, MilestoneId, ProjectCardId,
    ProjectId, PullRequestReviewId, RepoId, TeamId, Timestamp, UserId,
};

macro_rules! event_types {
    ($($v:ident => $s:literal,)*) => {
        /// `IssueEvent::VALID_EVENTS` (issue_event.rb:297-378), in legacy order.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum EventType { $($v,)* }

        impl EventType {
            pub const ALL: &'static [EventType] = &[$(EventType::$v,)*];

            /// The `issue_events.event` column value.
            pub fn as_str(self) -> &'static str {
                match self { $(EventType::$v => $s,)* }
            }

            /// Inverse of [`as_str`](Self::as_str); `None` for anything not in
            /// `VALID_EVENTS` (legacy `validates_inclusion_of :event`, issue_event.rb:531).
            pub fn parse(s: &str) -> Option<Self> {
                match s { $($s => Some(EventType::$v),)* _ => None }
            }
        }
    };
}

event_types! {
    AddedToStack => "added_to_stack",
    Closed => "closed",
    Reopened => "reopened",
    Merged => "merged",
    Mentioned => "mentioned",
    Subscribed => "subscribed",
    Unsubscribed => "unsubscribed",
    Referenced => "referenced",
    Labeled => "labeled",
    Unlabeled => "unlabeled",
    Assigned => "assigned",
    Unassigned => "unassigned",
    Milestoned => "milestoned",
    Demilestoned => "demilestoned",
    Locked => "locked",
    Unlocked => "unlocked",
    Renamed => "renamed",
    Deployed => "deployed",
    DeploymentEnvironmentChanged => "deployment_environment_changed",
    HeadRefDeleted => "head_ref_deleted",
    HeadRefRestored => "head_ref_restored",
    BaseRefForcePushed => "base_ref_force_pushed",
    HeadRefForcePushed => "head_ref_force_pushed",
    BaseRefChanged => "base_ref_changed",
    BaseRefDeleted => "base_ref_deleted",
    AutomaticBaseChangeSucceeded => "automatic_base_change_succeeded",
    AutomaticBaseChangeFailed => "automatic_base_change_failed",
    AddedToMergeQueue => "added_to_merge_queue",
    RemovedFromMergeQueue => "removed_from_merge_queue",
    ReadyForReview => "ready_for_review",
    ReviewDismissed => "review_dismissed",
    ReviewRequested => "review_requested",
    ReviewRequestRemoved => "review_request_removed",
    ConvertToDraft => "convert_to_draft",
    AddedToProject => "added_to_project",
    MovedColumnsInProject => "moved_columns_in_project",
    RemovedFromProject => "removed_from_project",
    ConvertedNoteToIssue => "converted_note_to_issue",
    CommentDeleted => "comment_deleted",
    MarkedAsDuplicate => "marked_as_duplicate",
    UnmarkedAsDuplicate => "unmarked_as_duplicate",
    Transferred => "transferred",
    Pinned => "pinned",
    Unpinned => "unpinned",
    UserBlocked => "user_blocked",
    Connected => "connected",
    Disconnected => "disconnected",
    AutoMergeEnabled => "auto_merge_enabled",
    AutoRebaseEnabled => "auto_rebase_enabled",
    AutoSquashEnabled => "auto_squash_enabled",
    AutoMergeDisabled => "auto_merge_disabled",
    ConvertedToDiscussion => "converted_to_discussion",
    AddedToProjectV2 => "added_to_project_v2",
    ConvertedFromDraft => "converted_from_draft",
    RemovedFromProjectV2 => "removed_from_project_v2",
    ProjectV2ItemStatusChanged => "project_v2_item_status_changed",
    BlockedByAdded => "blocked_by_added",
    BlockedByRemoved => "blocked_by_removed",
    BlockingAdded => "blocking_added",
    BlockingRemoved => "blocking_removed",
    RelatesToAdded => "relates_to_added",
    RelatesToRemoved => "relates_to_removed",
    IssueTypeAdded => "issue_type_added",
    IssueTypeRemoved => "issue_type_removed",
    IssueTypeChanged => "issue_type_changed",
    IssueFieldAdded => "issue_field_added",
    IssueFieldRemoved => "issue_field_removed",
    IssueFieldChanged => "issue_field_changed",
    SubIssueAdded => "sub_issue_added",
    SubIssueRemoved => "sub_issue_removed",
    ParentIssueAdded => "parent_issue_added",
    ParentIssueRemoved => "parent_issue_removed",
    CopilotWorkStarted => "copilot_work_started",
    CopilotWorkFinished => "copilot_work_finished",
    CopilotWorkFinishedFailure => "copilot_work_finished_failure",
    IssueCommentPinned => "issue_comment_pinned",
    IssueCommentUnpinned => "issue_comment_unpinned",
    Archived => "archived",
    Unarchived => "unarchived",
    RemovedFromStack => "removed_from_stack",
}

use EventType as E;

impl EventType {
    /// GraphQL type name: `"#{column.camelize}Event"`, except `renamed` →
    /// `RenamedTitleEvent` (issue_event.rb:839-845).
    pub fn platform_type_name(self) -> String {
        if self == E::Renamed {
            return "RenamedTitleEvent".to_owned();
        }
        let mut out = String::new();
        for part in self.as_str().split('_') {
            let mut cs = part.chars();
            if let Some(c) = cs.next() {
                out.extend(c.to_uppercase());
                out.extend(cs);
            }
        }
        out.push_str("Event");
        out
    }

    /// `INVISIBLE_EVENTS` (issue_event.rb:444).
    pub fn is_invisible(self) -> bool {
        matches!(self, E::Mentioned | E::Subscribed | E::Unsubscribed)
    }

    /// `LABEL_EVENTS` (issue_event.rb:424).
    pub fn is_label(self) -> bool {
        matches!(self, E::Labeled | E::Unlabeled)
    }

    /// `FORCE_PUSH_EVENTS` (issue_event.rb:244).
    pub fn is_force_push(self) -> bool {
        matches!(self, E::BaseRefForcePushed | E::HeadRefForcePushed)
    }

    /// `PULL_REQUEST_EVENTS` (issue_event.rb:249).
    pub fn is_pull_request(self) -> bool {
        matches!(
            self,
            E::AddedToStack
                | E::Merged
                | E::HeadRefDeleted
                | E::HeadRefRestored
                | E::BaseRefChanged
                | E::BaseRefDeleted
                | E::AutomaticBaseChangeSucceeded
                | E::AutomaticBaseChangeFailed
                | E::ReadyForReview
                | E::ConvertToDraft
                | E::ReviewDismissed
                | E::ReviewRequested
                | E::ReviewRequestRemoved
                | E::AddedToMergeQueue
                | E::RemovedFromMergeQueue
                | E::AutoMergeEnabled
                | E::AutoRebaseEnabled
                | E::AutoSquashEnabled
                | E::AutoMergeDisabled
                | E::CopilotWorkFinished
                | E::CopilotWorkStarted
                | E::CopilotWorkFinishedFailure
                | E::Archived
                | E::Unarchived
                | E::RemovedFromStack
        )
    }

    /// `PROJECT_EVENTS`, classic projects (issue_event.rb:277).
    pub fn is_project_classic(self) -> bool {
        matches!(self, E::AddedToProject | E::MovedColumnsInProject | E::RemovedFromProject | E::ConvertedNoteToIssue)
    }

    /// `PROJECT_V2_EVENTS` (issue_event.rb:284).
    pub fn is_project_v2(self) -> bool {
        matches!(
            self,
            E::AddedToProjectV2 | E::ConvertedFromDraft | E::RemovedFromProjectV2 | E::ProjectV2ItemStatusChanged
        )
    }

    /// `PROTECTED_EVENTS` (issue_event.rb:291).
    pub fn is_protected(self) -> bool {
        matches!(self, E::CommentDeleted | E::Locked | E::Unlocked)
    }

    /// `SUB_ISSUE_EVENTS` (issue_event.rb:380).
    pub fn is_sub_issue(self) -> bool {
        matches!(self, E::SubIssueAdded | E::SubIssueRemoved | E::ParentIssueAdded | E::ParentIssueRemoved)
    }

    /// `ISSUE_COMMENT_PIN_EVENTS` (issue_event.rb:387).
    pub fn is_comment_pin(self) -> bool {
        matches!(self, E::IssueCommentPinned | E::IssueCommentUnpinned)
    }

    /// `ISSUE_DEPENDENCY_EVENTS` (issue_event.rb:392).
    pub fn is_dependency(self) -> bool {
        matches!(self, E::BlockedByAdded | E::BlockedByRemoved | E::BlockingAdded | E::BlockingRemoved)
    }

    /// `RELATES_TO_EVENTS` (issue_event.rb:399).
    pub fn is_relates_to(self) -> bool {
        matches!(self, E::RelatesToAdded | E::RelatesToRemoved)
    }

    /// `ISSUE_TYPE_EVENTS` (issue_event.rb:404).
    pub fn is_issue_type(self) -> bool {
        matches!(self, E::IssueTypeAdded | E::IssueTypeRemoved | E::IssueTypeChanged)
    }

    /// `ISSUE_FIELD_EVENTS` (issue_event.rb:410).
    pub fn is_issue_field(self) -> bool {
        matches!(self, E::IssueFieldAdded | E::IssueFieldRemoved | E::IssueFieldChanged)
    }

    /// `COPILOT_AGENT_EVENTS` (issue_event.rb:416).
    pub fn is_copilot_agent(self) -> bool {
        matches!(self, E::CopilotWorkStarted | E::CopilotWorkFinished | E::CopilotWorkFinishedFailure)
    }

    /// `CROSS_ISSUE_SUBJECT_EVENTS`: the viewer must be able to see the
    /// subject issue (issue_event.rb:427).
    pub fn is_cross_issue_subject(self) -> bool {
        matches!(self, E::MarkedAsDuplicate | E::UnmarkedAsDuplicate | E::Connected | E::Disconnected)
            || self.is_sub_issue()
            || self.is_dependency()
            || self.is_relates_to()
    }

    /// `PARTICIPATORY_EVENTS` (issue_event.rb:448).
    pub fn is_participatory(self) -> bool {
        matches!(
            self,
            E::Closed
                | E::Reopened
                | E::Merged
                | E::Referenced
                | E::Assigned
                | E::Unassigned
                | E::Labeled
                | E::Unlabeled
                | E::Milestoned
                | E::Demilestoned
                | E::Deployed
                | E::DeploymentEnvironmentChanged
        )
    }

    /// `ALLOWLISTED_SPAMMY_TIMELINE_EVENTS`: shown even when the actor is
    /// spammy (issue_event.rb:463).
    pub fn shown_for_spammy_actor(self) -> bool {
        self == E::Merged
    }

    /// `SIMPLE_EVENTS` (issue_event.rb:472-480).
    pub fn is_simple(self) -> bool {
        !(self.is_pull_request()
            || self.is_force_push()
            || self.is_project_classic()
            || self.is_label()
            || self.is_cross_issue_subject()
            || matches!(self, E::Referenced | E::Deployed | E::DeploymentEnvironmentChanged))
    }
}

/// Requested reviewer of a review-request event: a user or a team
/// (issues_dependency.rb:403-407).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reviewer {
    User(UserId),
    Team(TeamId),
}

/// An issue type reference as stored on the event detail.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IssueTypeRef {
    pub id: IssueTypeId,
    pub name: String,
    pub color: String,
}

/// Per-type payload. Each variant names the `issue_event_details` columns that
/// type uses; the REST field names are given per variant.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EventPayload {
    /// Types with no detail fields.
    None,
    /// `labeled`/`unlabeled` → `label: {name, color}` (issues_dependency.rb:368-374).
    /// The name/colors are snapshotted on the event (issue_event_detail.rb:42-48).
    Label { label_id: Option<LabelId>, name: String, color: String, text_color: Option<String> },
    /// `closed`/`reopened` → `state_reason` (:375-378). The closing commit is
    /// the event's `commit_id`.
    State { state_reason: Option<String> },
    /// `assigned`/`unassigned` → `assignee`, `assigner` (:379-385). Legacy
    /// stores these flipped: `actor_id` holds the assignee and
    /// `subject_id` the assigner (issue_event_detail.rb:52-54). Here they are
    /// named for what they are; adapters flip on read/write.
    Assignment { assignee: UserId, assigner: Option<UserId> },
    /// `milestoned`/`demilestoned` → `milestone: {title}` (:386-391).
    Milestone { milestone_id: Option<MilestoneId>, title: String },
    /// `renamed` → `rename: {from, to}` (:392-398).
    Rename { from: String, to: String },
    /// `review_requested`/`review_request_removed` → `review_requester` (the
    /// actor) and `requested_reviewer` or `requested_team` (:399-410).
    ReviewRequest { reviewer: Reviewer },
    /// `review_dismissed` → `dismissed_review: {state, review_id,
    /// dismissal_message, dismissal_commit_id?}` (:411-424).
    ReviewDismissed {
        review_id: PullRequestReviewId,
        state_was: String,
        message: Option<String>,
        dismissal_commit_id: Option<String>,
    },
    /// Classic project events → `project_card` (:425-442).
    ProjectCard {
        card_id: ProjectCardId,
        project_id: ProjectId,
        column_name: String,
        previous_column_name: Option<String>,
    },
    /// `issue_type_*` → `issue_type`, `prev_issue_type` (:443-472).
    IssueType { issue_type: Option<IssueTypeRef>, prev_issue_type: Option<IssueTypeRef> },
    /// Sub-issue, dependency, relates-to, duplicate and connect events: the
    /// other issue is the event subject (:473-500).
    SubjectIssue { issue: IssueId },
    /// `locked` → `lock_reason` (:501-502).
    Locked { lock_reason: Option<String> },
    /// Ref events (`head_ref_*`, `base_ref_*`, force pushes, automatic base
    /// changes): `ref`, `before_commit_oid`, `after_commit_oid`
    /// (issue_event.rb:703-722 delegations).
    Ref { ref_name: Option<String>, before_commit_oid: Option<String>, after_commit_oid: Option<String> },
    /// `deployed`/`deployment_environment_changed`.
    Deployment { deployment_id: DeploymentId, deployment_status_id: Option<DeploymentStatusId>, ref_name: Option<String> },
}

impl EventPayload {
    /// Whether this payload shape belongs to `ty`. Types not listed accept
    /// only [`EventPayload::None`].
    pub fn fits(&self, ty: EventType) -> bool {
        use EventPayload as P;
        match self {
            P::None => !matches!(
                ty,
                E::Labeled
                    | E::Unlabeled
                    | E::Assigned
                    | E::Unassigned
                    | E::Milestoned
                    | E::Demilestoned
                    | E::Renamed
                    | E::ReviewRequested
                    | E::ReviewRequestRemoved
                    | E::ReviewDismissed
            ) && !ty.is_sub_issue()
                && !ty.is_dependency()
                && !ty.is_relates_to(),
            P::Label { .. } => ty.is_label(),
            P::State { .. } => matches!(ty, E::Closed | E::Reopened),
            P::Assignment { .. } => matches!(ty, E::Assigned | E::Unassigned),
            P::Milestone { .. } => matches!(ty, E::Milestoned | E::Demilestoned),
            P::Rename { .. } => ty == E::Renamed,
            P::ReviewRequest { .. } => matches!(ty, E::ReviewRequested | E::ReviewRequestRemoved),
            P::ReviewDismissed { .. } => ty == E::ReviewDismissed,
            P::ProjectCard { .. } => ty.is_project_classic(),
            P::IssueType { .. } => ty.is_issue_type(),
            P::SubjectIssue { .. } => ty.is_cross_issue_subject(),
            P::Locked { .. } => ty == E::Locked,
            P::Ref { .. } => {
                ty.is_force_push()
                    || matches!(
                        ty,
                        E::HeadRefDeleted
                            | E::HeadRefRestored
                            | E::BaseRefChanged
                            | E::BaseRefDeleted
                            | E::AutomaticBaseChangeSucceeded
                            | E::AutomaticBaseChangeFailed
                    )
            }
            P::Deployment { .. } => matches!(ty, E::Deployed | E::DeploymentEnvironmentChanged),
        }
    }
}

/// `IssueEventDetail::UTF8_BYTESIZE_LIMIT` (issue_event_detail.rb:28).
pub const DETAIL_BYTES_MAX: usize = 1024;
/// `validates :message, length: { maximum: 1000 }` (issue_event_detail.rb:33).
pub const MESSAGE_CHARS_MAX: usize = 1000;

/// Validates detail columns (issue_event_detail.rb:30-33).
pub fn validate_payload(ty: EventType, payload: &EventPayload) -> Result<(), Vec<FieldError>> {
    let mut errs = Vec::new();
    if !payload.fits(ty) {
        errs.push(FieldError::new("event", "payload does not match event type"));
    }
    let too_long = |attr: &'static str, v: &str, errs: &mut Vec<FieldError>| {
        if v.len() > DETAIL_BYTES_MAX {
            errs.push(FieldError::new(attr, format!("is too long (maximum is {} characters)", DETAIL_BYTES_MAX / 4)));
        }
    };
    match payload {
        EventPayload::Milestone { title, .. } => too_long("milestone_title", title, &mut errs),
        EventPayload::Rename { from, to } => {
            too_long("title_was", from, &mut errs);
            too_long("title_is", to, &mut errs);
        }
        EventPayload::ReviewDismissed { message: Some(m), .. } if m.chars().count() > MESSAGE_CHARS_MAX => {
            errs.push(FieldError::new("message", format!("is too long (maximum is {MESSAGE_CHARS_MAX} characters)")));
        }
        _ => {}
    }
    if errs.is_empty() {
        Ok(())
    } else {
        Err(errs)
    }
}

/// `truncate_ref_utf8` (issue_event_detail.rb:90-96), ported bug for bug:
/// keep at most 255 chars, cutting just before the first 4-byte character.
/// If the very first character is 4-byte, Ruby computes `ref[0..-1]` and
/// keeps the whole string.
pub fn truncate_ref(r: &str) -> String {
    let chars: Vec<char> = r.chars().collect();
    let posn = chars.iter().position(|c| c.len_utf8() >= 4);
    let truncate_to: isize = match posn {
        Some(p) => (p as isize - 1).min(254),
        None => 254,
    };
    if truncate_to < 0 {
        return r.to_owned();
    }
    chars.into_iter().take(truncate_to as usize + 1).collect()
}

/// An `issue_events` row with its detail.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IssueEvent {
    pub id: IssueEventId,
    pub issue_id: IssueId,
    pub repo_id: RepoId,
    /// The user who did it. For (un)assigned, see [`EventPayload::Assignment`].
    pub actor_id: Option<UserId>,
    pub event: EventType,
    /// Commit for `referenced`/`closed`/`merged` (REST `commit_id`).
    pub commit_id: Option<String>,
    /// Repository of `commit_id` when it is in another repo (visibility check).
    pub commit_repo_id: Option<RepoId>,
    pub created_at: Timestamp,
    pub payload: EventPayload,
}

/// What a caller supplies to record an event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewEvent {
    pub issue_id: IssueId,
    pub repo_id: RepoId,
    pub actor_id: Option<UserId>,
    pub event: EventType,
    pub commit_id: Option<String>,
    pub commit_repo_id: Option<RepoId>,
    pub at: Timestamp,
    pub payload: EventPayload,
}
