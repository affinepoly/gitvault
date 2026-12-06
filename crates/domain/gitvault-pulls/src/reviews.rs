//! Pull request reviews (legacy `PullRequestReview`,
//! packages/pull_requests/app/models/pull_request_review.rb), dismissal
//! (packages/pull_requests/app/lib/pull_requests/dismiss_review.rb), stale
//! review dismissal on push (packages/pull_requests/app/models/pull_request/reviews_dependency.rb),
//! and the review policy (legacy `RuleEngine::PullRequestStrictReviewRule#check_reviews`,
//! packages/branch_protections/app/models/rule_engine/pull_request_strict_review_rule.rb:417-549).

use std::collections::HashMap;

use gitvault_core::refs::Oid;
use gitvault_issues::ids::{PullRequestId, TeamId, UserId};

use crate::error::{FieldError, PullError};
use crate::text::{pluralize, squish, to_sentence};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ReviewId(pub u64);

/// Legacy workflow states with their stored values (pull_request_review.rb:177-212).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ReviewState {
    Pending,
    Commented,
    ChangesRequested,
    Approved,
    Dismissed,
}

impl ReviewState {
    /// The `state` column value.
    pub fn db_value(self) -> u8 {
        match self {
            Self::Pending => 0,
            Self::Commented => 1,
            Self::ChangesRequested => 30,
            Self::Approved => 40,
            Self::Dismissed => 50,
        }
    }

    pub fn from_db(v: u8) -> Option<Self> {
        Some(match v {
            0 => Self::Pending,
            1 => Self::Commented,
            30 => Self::ChangesRequested,
            40 => Self::Approved,
            50 => Self::Dismissed,
            _ => return None,
        })
    }

    /// REST/GraphQL value.
    pub fn api_name(self) -> &'static str {
        match self {
            Self::Pending => "PENDING",
            Self::Commented => "COMMENTED",
            Self::ChangesRequested => "CHANGES_REQUESTED",
            Self::Approved => "APPROVED",
            Self::Dismissed => "DISMISSED",
        }
    }

    /// Legacy `PullRequestReview.state_name` (workflow state symbol).
    pub fn state_name(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Commented => "commented",
            Self::ChangesRequested => "changes_requested",
            Self::Approved => "approved",
            Self::Dismissed => "dismissed",
        }
    }

    /// Only changes-requested and approved reviews have a `dismiss` event.
    pub fn can_dismiss(self) -> bool {
        matches!(self, Self::ChangesRequested | Self::Approved)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Review {
    pub id: ReviewId,
    pub pull: PullRequestId,
    pub user: UserId,
    pub state: ReviewState,
    pub body: Option<String>,
    /// Head of the pull request when the review was started/submitted.
    pub head_sha: Oid,
    /// Legacy `merge_base_sha`; `None` on very old reviews.
    pub merge_base_sha: Option<Oid>,
    /// Number of review comments attached.
    pub comment_count: usize,
}

impl Review {
    pub fn is_approved(&self) -> bool {
        self.state == ReviewState::Approved
    }

    fn has_body(&self) -> bool {
        self.body.as_deref().is_some_and(|b| !b.trim().is_empty())
    }
}

/// Legacy `NEEDS_COMMENTS_WHEN_REQUESTING_CHANGES` (pull_request_review.rb:40).
pub const NEEDS_COMMENTS: &str = "You need to leave a comment indicating the requested changes.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SubmitEvent {
    Comment,
    Approve,
    RequestChanges,
}

/// Facts the submit guards read.
#[derive(Clone, Copy, Debug, Default)]
pub struct SubmitFacts {
    pub pull_author: Option<UserId>,
    /// Legacy `allows_approval_reviews_from?(reviewer:)`.
    pub reviewer_can_approve: bool,
    /// Legacy `allows_request_changes_reviews_from?(reviewer:)`.
    pub reviewer_can_request_changes: bool,
    /// Legacy `user_has_violated_push_rule?`.
    pub reviewer_pushed_after_opened: bool,
    /// Legacy `pull_request_with_dismiss_stale_reviews_has_changed?`: the head
    /// moved since the review started and the base branch dismisses stale reviews.
    pub stale_with_dismiss_rule: bool,
    /// Legacy `user_has_comments_since_last_review?`.
    pub comments_since_last_review: bool,
}

/// Legacy `approval_halt_reason` and `APPROVAL_HALT_MESSAGES` (pull_request_review.rb:1478-1495).
pub fn approval_halt(review: &Review, f: &SubmitFacts) -> Option<&'static str> {
    if f.pull_author == Some(review.user) {
        Some("Can not approve your own pull request")
    } else if !f.reviewer_can_approve {
        Some("Can not approve a pull request without explicit repository access")
    } else if f.reviewer_pushed_after_opened {
        Some("Can not approve a pull request you pushed to after it was opened")
    } else if f.stale_with_dismiss_rule {
        Some("This pull request has been updated since you started reviewing. Please review the latest changes and resubmit.")
    } else {
        None
    }
}

/// Submits a pending review: legacy `comment!`, `approve!`, `request_changes!`
/// and their guards (pull_request_review.rb:1499-1537). Only pending reviews
/// have these events.
pub fn submit(review: &mut Review, event: SubmitEvent, f: &SubmitFacts) -> Result<(), PullError> {
    if review.state != ReviewState::Pending {
        return Err(PullError::Halted(format!(
            "Cannot {} a {} review.",
            event_name(event),
            review.state.state_name()
        )));
    }
    let no_body_and_no_comments = !review.has_body() && review.comment_count == 0;
    let next = match event {
        SubmitEvent::Approve => {
            if let Some(m) = approval_halt(review, f) {
                return Err(PullError::Halted(m.into()));
            }
            ReviewState::Approved
        }
        SubmitEvent::Comment => {
            if no_body_and_no_comments {
                return Err(PullError::Halted(NEEDS_COMMENTS.into()));
            }
            ReviewState::Commented
        }
        SubmitEvent::RequestChanges => {
            if no_body_and_no_comments && !f.comments_since_last_review {
                return Err(PullError::Halted(NEEDS_COMMENTS.into()));
            }
            if f.pull_author == Some(review.user) {
                return Err(PullError::Halted(
                    "Can not request changes on your own pull request".into(),
                ));
            }
            if !f.reviewer_can_request_changes {
                return Err(PullError::Halted(
                    "Can not request changes on a pull request without explicit repository access"
                        .into(),
                ));
            }
            ReviewState::ChangesRequested
        }
    };
    review.state = next;
    Ok(())
}

fn event_name(e: SubmitEvent) -> &'static str {
    match e {
        SubmitEvent::Comment => "comment",
        SubmitEvent::Approve => "approve",
        SubmitEvent::RequestChanges => "request_changes",
    }
}

/// Legacy `one_pending_review_per_user_and_pull_request` (pull_request_review.rb:1832-1839).
pub fn validate_new_pending(existing: &[Review], user: UserId) -> Result<(), PullError> {
    if existing
        .iter()
        .any(|r| r.user == user && r.state == ReviewState::Pending)
    {
        return Err(PullError::Validation(vec![FieldError::new(
            "user_id",
            "can only have one pending review per pull request",
        )]));
    }
    Ok(())
}

/// The `review_dismissed` issue event legacy writes in `dismiss`
/// (pull_request_review.rb:1561-1568).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReviewDismissed {
    pub review: ReviewId,
    pub actor: UserId,
    pub state_was: ReviewState,
    pub after_commit_oid: Option<Oid>,
    pub message: Option<String>,
}

/// Why a review is dismissed: a message, or the commit that made it stale.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DismissReason {
    Message(String),
    ViaCommit(Oid),
}

/// The workflow `dismiss` guard (pull_request_review.rb:1547-1570).
pub fn dismiss(
    review: &mut Review,
    actor: UserId,
    reason: DismissReason,
    pull_open: bool,
) -> Result<ReviewDismissed, PullError> {
    if !review.state.can_dismiss() {
        return Err(PullError::Halted(format!(
            "Cannot dismiss a {} review.",
            review.state.state_name()
        )));
    }
    if !pull_open {
        return Err(PullError::Halted(
            "Can only dismiss reviews on open pull requests".into(),
        ));
    }
    let (message, after_commit_oid) = match reason {
        DismissReason::Message(m) if !m.trim().is_empty() => (Some(m), None),
        DismissReason::ViaCommit(oid) => (None, Some(oid)),
        DismissReason::Message(_) => {
            return Err(PullError::Halted(
                "A message or commit OID is required to dismiss a review".into(),
            ))
        }
    };
    let event = ReviewDismissed {
        review: review.id,
        actor,
        state_was: review.state,
        after_commit_oid,
        message,
    };
    review.state = ReviewState::Dismissed;
    Ok(event)
}

/// Why a user-initiated dismissal failed (legacy `DismissReview::Error`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DismissError {
    /// Rendered as 404 by legacy.
    NotPermitted(String),
    Validation(String),
}

/// Legacy `PullRequests::DismissReview.execute` (dismiss_review.rb:24-46).
/// `can_dismiss` is legacy `can_be_dismissed_by?` (pull_request_review.rb:1063-1071):
/// the restricted-dismissal allow list when the base branch has one, otherwise
/// push access.
pub fn dismiss_by_user(
    review: &mut Review,
    actor: UserId,
    can_dismiss: bool,
    message: Option<&str>,
    pull_open: bool,
) -> Result<ReviewDismissed, DismissError> {
    if !can_dismiss {
        return Err(DismissError::NotPermitted(
            "You are not allowed to dismiss this review.".into(),
        ));
    }
    if !review.state.can_dismiss() {
        return Err(DismissError::Validation(format!(
            "Cannot dismiss a {} review.",
            review.state.state_name()
        )));
    }
    let Some(message) = message.filter(|m| !m.trim().is_empty()) else {
        return Err(DismissError::Validation(
            "A message is required to dismiss a pull request review.".into(),
        ));
    };
    dismiss(
        review,
        actor,
        DismissReason::Message(message.to_owned()),
        pull_open,
    )
    .map_err(|_| DismissError::Validation("Could not dismiss pull request review.".into()))
}

/// Legacy `latest_enforced_reviews` (reviews_dependency.rb:184-207 and
/// app/platform/loaders/pull_request_enforced_reviews_candidate.rb): for each
/// user, the review with the highest id among approved, changes-requested and
/// dismissed reviews; then dismissed ones are dropped, so a dismissed latest
/// review hides that user's earlier approval. `is_writer` is the writers-only
/// filter. Newest first.
pub fn latest_enforced_reviews(
    reviews: &[Review],
    is_writer: impl Fn(UserId) -> bool,
) -> Vec<&Review> {
    let mut latest: HashMap<UserId, &Review> = HashMap::new();
    for r in reviews {
        if !matches!(
            r.state,
            ReviewState::Approved | ReviewState::ChangesRequested | ReviewState::Dismissed
        ) {
            continue;
        }
        let e = latest.entry(r.user).or_insert(r);
        if r.id > e.id {
            *e = r;
        }
    }
    let mut out: Vec<&Review> = latest
        .into_values()
        .filter(|r| r.state != ReviewState::Dismissed && is_writer(r.user))
        .collect();
    out.sort_by_key(|r| std::cmp::Reverse(r.id));
    out
}

/// Legacy review status (`compute_review_statuses`, reviews_dependency.rb:280-385).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReviewStatus {
    Current,
    StaleHeadChanged,
    StaleMergeChanged,
}

/// Git facts for [`review_statuses`].
pub trait TreeLookup {
    /// Tree oid of a commit in the head repository; `None` if missing.
    fn tree_of(&self, commit: &Oid) -> Option<Oid>;
}

impl<F: Fn(&Oid) -> Option<Oid>> TreeLookup for F {
    fn tree_of(&self, commit: &Oid) -> Option<Oid> {
        self(commit)
    }
}

/// Legacy `compute_review_statuses`. `head_repo_present` is false when the
/// head fork is gone; `best_merge_base` is `find_best_merge_base_sha`. Only
/// approvals can be stale. A missing object makes every review stale (legacy
/// rescue of `GitRPC::ObjectMissing`).
pub fn review_statuses(
    reviews: &[&Review],
    head_repo_present: bool,
    head_sha: &Oid,
    best_merge_base: Option<&Oid>,
    trees: &impl TreeLookup,
) -> Vec<(ReviewId, ReviewStatus)> {
    let all = |s: ReviewStatus| reviews.iter().map(|r| (r.id, s)).collect();
    if !reviews.iter().any(|r| r.is_approved()) {
        return all(ReviewStatus::Current);
    }
    if !head_repo_present {
        return all(ReviewStatus::StaleHeadChanged);
    }
    let Some(best) = best_merge_base else {
        return all(ReviewStatus::StaleMergeChanged);
    };
    let (Some(best_tree), Some(head_tree)) = (trees.tree_of(best), trees.tree_of(head_sha)) else {
        return all(ReviewStatus::StaleHeadChanged);
    };
    let mut out = Vec::with_capacity(reviews.len());
    for r in reviews {
        if !r.is_approved() {
            out.push((r.id, ReviewStatus::Current));
            continue;
        }
        let Some(review_head_tree) = trees.tree_of(&r.head_sha) else {
            return all(ReviewStatus::StaleHeadChanged);
        };
        let status = if review_head_tree != head_tree {
            ReviewStatus::StaleHeadChanged
        } else {
            match r.merge_base_sha.as_ref().and_then(|m| trees.tree_of(m)) {
                None => ReviewStatus::Current,
                Some(t) if t != best_tree => ReviewStatus::StaleMergeChanged,
                Some(_) => ReviewStatus::Current,
            }
        };
        out.push((r.id, status));
    }
    out
}

/// Legacy `dismiss_stale_reviews?` (reviews_dependency.rb:800-829), without
/// the stack exemption for automatic retargets (stacks are not ported).
pub fn should_dismiss_stale_reviews(
    pull_open: bool,
    dismiss_stale_on_push: bool,
    require_last_push_approval: bool,
    changing_base: bool,
    base_changed_manually: bool,
    statuses: &[(ReviewId, ReviewStatus)],
    approved: impl Fn(ReviewId) -> bool,
) -> bool {
    if !pull_open || !(dismiss_stale_on_push || require_last_push_approval) {
        return false;
    }
    if base_changed_manually || changing_base {
        return true;
    }
    statuses
        .iter()
        .any(|(id, s)| approved(*id) && *s != ReviewStatus::Current)
}

/// Legacy `dismiss_stale_reviews_strict` (reviews_dependency.rb:713-790):
/// which approvals to dismiss and why. Apply each with [`dismiss`].
pub fn stale_dismissals(
    reviews: &[&Review],
    statuses: &[(ReviewId, ReviewStatus)],
    changing_base: bool,
    dismiss_stale_on_push: bool,
    head_sha: &Oid,
) -> Vec<(ReviewId, DismissReason)> {
    let mut out = Vec::new();
    for (id, status) in statuses {
        let Some(r) = reviews.iter().find(|r| r.id == *id) else {
            continue;
        };
        if !r.is_approved() {
            continue;
        }
        let reason = if changing_base {
            Some(DismissReason::Message(
                "The base branch was changed.".into(),
            ))
        } else if !dismiss_stale_on_push {
            None
        } else {
            match status {
                ReviewStatus::Current => None,
                ReviewStatus::StaleHeadChanged => Some(DismissReason::ViaCommit(head_sha.clone())),
                ReviewStatus::StaleMergeChanged => Some(DismissReason::Message(
                    "The merge-base changed after approval.".into(),
                )),
            }
        };
        if let Some(reason) = reason {
            out.push((*id, reason));
        }
    }
    out
}

/// One pull request rule config (legacy `pull_request` rule parameters).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReviewPolicy {
    pub required_approving_review_count: usize,
    pub require_code_owner_review: bool,
    pub dismiss_stale_reviews_on_push: bool,
    pub require_last_push_approval: bool,
    pub required_review_thread_resolution: bool,
}

impl ReviewPolicy {
    /// Legacy `restrictive_policy_configuration` (pull_request_review_rule.rb):
    /// the highest count and the union of the boolean requirements.
    pub fn most_restrictive(policies: &[ReviewPolicy]) -> ReviewPolicy {
        ReviewPolicy {
            required_approving_review_count: policies
                .iter()
                .map(|p| p.required_approving_review_count)
                .max()
                .unwrap_or(0),
            require_code_owner_review: policies.iter().any(|p| p.require_code_owner_review),
            dismiss_stale_reviews_on_push: policies.iter().any(|p| p.dismiss_stale_reviews_on_push),
            require_last_push_approval: policies.iter().any(|p| p.require_last_push_approval),
            required_review_thread_resolution: policies
                .iter()
                .any(|p| p.required_review_thread_resolution),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum CodeOwner {
    User {
        id: UserId,
        login: String,
    },
    Team {
        id: TeamId,
        combined_slug: String,
    },
    /// An owner that did not resolve (an email address, for example).
    Other(String),
}

impl CodeOwner {
    fn display(&self) -> String {
        match self {
            Self::User { login, .. } => login.clone(),
            Self::Team { combined_slug, .. } => combined_slug.clone(),
            Self::Other(s) => s.clone(),
        }
    }
}

/// Inputs to [`evaluate_review_policy`].
pub struct PolicyInputs<'a> {
    /// Latest enforced reviews ([`latest_enforced_reviews`] with writers only).
    pub reviews: &'a [&'a Review],
    pub statuses: &'a [(ReviewId, ReviewStatus)],
    pub pull_author: Option<UserId>,
    /// CODEOWNERS owners for each matching rule over the changed files.
    /// `None` when code owners could not be determined.
    pub code_owners_by_rule: Option<&'a [Vec<CodeOwner>]>,
    /// Legacy `Team.members_of(teams, immediate_only: false)` membership.
    pub team_has_member: &'a dyn Fn(TeamId, UserId) -> bool,
    /// Legacy `thread_resolution_policy_met?`.
    pub threads_resolved: bool,
    /// The last reviewable push: pusher id and display login, if found.
    pub last_pusher: Option<(UserId, Option<String>)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecisionCode {
    ReviewApproved,
    ReviewPolicyNotRequired,
    ReviewPolicyNotSatisfied,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReviewDecision {
    pub fulfilled: bool,
    pub code: DecisionCode,
    pub summary: Option<String>,
    pub message: Option<String>,
}

impl ReviewDecision {
    /// When not fulfilled, the merge-state rule engine sees a failed
    /// `"pull_request"` rule (feed into [`crate::mergeability::ProtectionResult`]).
    pub fn failed_rule_type(&self) -> Option<&'static str> {
        (!self.fulfilled).then_some("pull_request")
    }
}

/// Legacy `build_message` (pull_request_strict_review_rule.rb:1648-1662).
fn build_message(reviews: &[&Review]) -> String {
    let rejected = reviews
        .iter()
        .filter(|r| r.state == ReviewState::ChangesRequested)
        .count();
    let approving = reviews.iter().filter(|r| r.is_approved()).count();
    let mut parts = Vec::new();
    if rejected > 0 {
        parts.push(format!(
            "{rejected} {} requesting changes",
            pluralize(rejected, "review", "reviews")
        ));
    }
    if approving > 0 {
        parts.push(format!(
            "{approving} {}",
            pluralize(approving, "approving review", "approving reviews")
        ));
    }
    parts.join(" and ")
}

/// Legacy `build_required_reviews_message` (pull_request_strict_review_rule.rb:1665-1675).
pub fn required_reviews_message(count: usize) -> String {
    squish(&format!(
        "At least {count} {} {} required by reviewers with write access.",
        pluralize(count, "approving review", "approving reviews"),
        pluralize(count, "is", "are"),
    ))
}

/// Legacy `decision_approved_no_policies_found` (pull_request_strict_review_rule.rb:602-631).
pub fn decision_without_policy(reviews: &[&Review]) -> ReviewDecision {
    let (summary, message) = if reviews
        .iter()
        .any(|r| r.state == ReviewState::ChangesRequested)
    {
        (
            Some("Changes requested".into()),
            Some(build_message(reviews)),
        )
    } else if reviews.iter().any(|r| r.is_approved()) {
        (
            Some("Changes approved".into()),
            Some(build_message(reviews)),
        )
    } else {
        (None, None)
    };
    ReviewDecision {
        fulfilled: true,
        code: DecisionCode::ReviewPolicyNotRequired,
        summary,
        message,
    }
}

/// Legacy `check_reviews` for one policy (pull_request_strict_review_rule.rb:417-549),
/// in its order: requested changes, code owners, thread resolution, zero
/// required approvals, last-push approval, approval count. Required
/// reviewers (rulesets), SOC2 teams, merge-method checks and Copilot-specific
/// rules are not ported.
pub fn evaluate_review_policy(policy: &ReviewPolicy, i: &PolicyInputs<'_>) -> ReviewDecision {
    let not_satisfied = |summary: &str, message: String| ReviewDecision {
        fulfilled: false,
        code: DecisionCode::ReviewPolicyNotSatisfied,
        summary: Some(summary.into()),
        message: Some(message),
    };
    let reviews = i.reviews;
    if reviews
        .iter()
        .any(|r| r.state == ReviewState::ChangesRequested)
    {
        return not_satisfied(
            "Changes requested",
            build_message(reviews) + " by reviewers with write access.",
        );
    }
    if policy.require_code_owner_review {
        let Some(rules) = i.code_owners_by_rule else {
            return not_satisfied(
                "Code owner review required",
                "Could not determine code owners from the current diff.".into(),
            );
        };
        let waiting = code_owners_awaiting(rules, reviews, i.pull_author, i.team_has_member);
        if !waiting.is_empty() {
            return not_satisfied(
                "Code owner review required",
                awaiting_code_owners_message(&waiting),
            );
        }
    }
    if policy.required_review_thread_resolution && !i.threads_resolved {
        return not_satisfied(
            "Conversation resolution required",
            "A conversation must be resolved before this pull request can be merged.".into(),
        );
    }
    let required = policy.required_approving_review_count;
    if required == 0 && !policy.require_last_push_approval {
        return ReviewDecision {
            fulfilled: true,
            code: DecisionCode::ReviewPolicyNotRequired,
            summary: Some("Approval not required".into()),
            message: Some("This pull request may be merged without approvals.".into()),
        };
    }
    if policy.require_last_push_approval {
        if let Some(message) = last_push_unmet_message(i, required) {
            return not_satisfied("Review required", message);
        }
    }
    let mut approvers: Vec<UserId> = reviews
        .iter()
        .filter(|r| r.is_approved())
        .map(|r| r.user)
        .collect();
    approvers.sort();
    approvers.dedup();
    if approvers.len() >= required {
        return ReviewDecision {
            fulfilled: true,
            code: DecisionCode::ReviewApproved,
            summary: Some("Changes approved".into()),
            message: Some(build_message(reviews) + " by reviewers with write access."),
        };
    }
    not_satisfied("Review required", required_reviews_message(required))
}

/// Legacy `find_code_owners_awaiting_review` (pull_request_strict_review_rule.rb:1596-1625).
fn code_owners_awaiting(
    rules: &[Vec<CodeOwner>],
    reviews: &[&Review],
    author: Option<UserId>,
    team_has_member: &dyn Fn(TeamId, UserId) -> bool,
) -> Vec<CodeOwner> {
    let reviewer_ids: Vec<UserId> = reviews.iter().map(|r| r.user).collect();
    let mut waiting: Vec<CodeOwner> = Vec::new();
    for owners in rules {
        let owners: Vec<&CodeOwner> = owners
            .iter()
            .filter(|o| !matches!(o, CodeOwner::User { id, .. } if Some(*id) == author))
            .collect();
        let reviewed = owners.iter().any(|o| match o {
            CodeOwner::User { id, .. } => reviewer_ids.contains(id),
            CodeOwner::Team { id, .. } => reviewer_ids.iter().any(|u| team_has_member(*id, *u)),
            CodeOwner::Other(_) => false,
        });
        if !reviewed {
            for o in owners {
                if !waiting.contains(o) {
                    waiting.push(o.clone());
                }
            }
        }
    }
    waiting
}

/// Legacy `awaiting_code_owners_message` (pull_request_strict_review_rule.rb:1627-1645).
fn awaiting_code_owners_message(waiting: &[CodeOwner]) -> String {
    let overflow = waiting.len() > 10;
    let mut names: Vec<String> = waiting.iter().take(10).map(CodeOwner::display).collect();
    names.sort();
    let last = if overflow { ", " } else { ", and/or " };
    let mut phrase = to_sentence(&names, ", ", " and/or ", last);
    if overflow {
        phrase.push_str(&format!(", and/or {} others", waiting.len() - 10));
    }
    format!("Waiting on code owner review from {phrase}.")
}

/// Legacy `last_pusher_policy_info` and `build_last_pusher_message`
/// (pull_request_strict_review_rule.rb:752-886, 1677-1797), without the
/// Copilot coding-agent branches. `None` means the policy is met.
fn last_push_unmet_message(i: &PolicyInputs<'_>, required: usize) -> Option<String> {
    let status_of = |id: ReviewId| i.statuses.iter().find(|(r, _)| *r == id).map(|(_, s)| *s);
    let current: Vec<&&Review> = i
        .reviews
        .iter()
        .filter(|r| r.is_approved() && status_of(r.id) == Some(ReviewStatus::Current))
        .collect();
    if current.len() > 1 {
        return None;
    }
    let pusher = i.last_pusher.as_ref();
    match (current.first(), pusher) {
        (Some(sole), Some((pusher_id, _))) if sole.user != *pusher_id => return None,
        _ => {}
    }
    let no_current = current.is_empty();
    // The pusher is reported only when the sole approval came from them.
    let pusher_login = if no_current {
        None
    } else {
        pusher.and_then(|(_, l)| l.clone())
    };
    let identifier = match &pusher_login {
        Some(l) => format!("{l} because they were the last pusher"),
        None => "the last pusher".to_owned(),
    };
    let mut message = format!("New changes require approval from someone other than {identifier}.");

    let mut current_reviewers = 0usize;
    let mut stale: Vec<(UserId, ReviewStatus)> = Vec::new();
    for r in i.reviews {
        if pusher_login.is_some() && pusher.is_some_and(|(p, _)| *p == r.user) {
            continue;
        }
        match (r.is_approved(), status_of(r.id)) {
            (true, Some(ReviewStatus::Current)) => current_reviewers += 1,
            (true, Some(s)) => stale.push((r.user, s)),
            _ => {}
        }
    }
    let stale_message = (!stale.is_empty()).then(|| {
        let head = stale
            .iter()
            .any(|(_, s)| *s == ReviewStatus::StaleHeadChanged);
        let merge = stale
            .iter()
            .any(|(_, s)| *s == ReviewStatus::StaleMergeChanged);
        let change = match (head, merge) {
            (true, false) => "most recent code changes.",
            (false, true) => "merge base changed.",
            _ => "merge base changed and there were new code changes.",
        };
        let n = stale.len();
        let body = format!(
            "{} stale because {} submitted before the {change}",
            if n == 1 { "is" } else { "are" },
            if n == 1 { "it was" } else { "they were" }
        );
        // Legacy names reviewers when fewer than three; logins are not
        // available here, so the count form is always used.
        format!(" {n} {} {body}", pluralize(n, "review", "reviews"))
    });
    let push_found = pusher.is_some();
    if push_found || no_current {
        if let Some(s) = stale_message {
            message = format!("Waiting on 1 reapproval from someone other than {identifier}.{s}");
        }
    } else if required > 1 {
        message = required_reviews_message(required) + stale_message.as_deref().unwrap_or("");
    } else {
        let remaining = 2usize.saturating_sub(current_reviewers);
        message = format!("Waiting on {remaining}");
        match remaining {
            1 => message.push_str(" more approval"),
            2 => message.push_str(if stale.is_empty() {
                " approvals"
            } else {
                " reapprovals"
            }),
            _ => message = "Requires at least 1 more approval".into(),
        }
        message.push_str(&format!(
            " from {} with write access because the last pusher could not be determined.",
            if remaining == 1 {
                "a reviewer"
            } else {
                "reviewers"
            }
        ));
        if let Some(s) = stale_message {
            message.push_str(&s);
        }
    }
    Some(message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::fixtures::oid;

    fn review(id: u64, user: u64, state: ReviewState) -> Review {
        Review {
            id: ReviewId(id),
            pull: PullRequestId(1),
            user: UserId(user),
            state,
            body: Some("lgtm".into()),
            head_sha: oid('b'),
            merge_base_sha: Some(oid('a')),
            comment_count: 0,
        }
    }

    fn inputs<'a>(
        reviews: &'a [&'a Review],
        statuses: &'a [(ReviewId, ReviewStatus)],
    ) -> PolicyInputs<'a> {
        PolicyInputs {
            reviews,
            statuses,
            pull_author: Some(UserId(7)),
            code_owners_by_rule: Some(&[]),
            team_has_member: &|_, _| false,
            threads_resolved: true,
            last_pusher: None,
        }
    }

    #[test]
    fn submit_guards() {
        let facts = SubmitFacts {
            pull_author: Some(UserId(7)),
            reviewer_can_approve: true,
            reviewer_can_request_changes: true,
            ..Default::default()
        };
        let mut own = review(1, 7, ReviewState::Pending);
        assert_eq!(
            submit(&mut own, SubmitEvent::Approve, &facts),
            Err(PullError::Halted(
                "Can not approve your own pull request".into()
            ))
        );
        let mut r = review(2, 8, ReviewState::Pending);
        r.body = None;
        assert_eq!(
            submit(&mut r, SubmitEvent::RequestChanges, &facts),
            Err(PullError::Halted(NEEDS_COMMENTS.into()))
        );
        submit(&mut r, SubmitEvent::Approve, &facts).unwrap();
        assert_eq!(r.state, ReviewState::Approved);
        assert!(submit(&mut r, SubmitEvent::Comment, &facts).is_err());
    }

    #[test]
    fn dismissal_rules() {
        let mut c = review(1, 8, ReviewState::Commented);
        assert_eq!(
            dismiss_by_user(&mut c, UserId(1), true, Some("x"), true),
            Err(DismissError::Validation(
                "Cannot dismiss a commented review.".into()
            ))
        );
        let mut a = review(2, 8, ReviewState::Approved);
        assert_eq!(
            dismiss_by_user(&mut a, UserId(1), true, Some(" "), true),
            Err(DismissError::Validation(
                "A message is required to dismiss a pull request review.".into()
            ))
        );
        assert!(matches!(
            dismiss_by_user(&mut a, UserId(1), false, Some("x"), true),
            Err(DismissError::NotPermitted(_))
        ));
        let ev = dismiss_by_user(&mut a, UserId(1), true, Some("outdated"), true).unwrap();
        assert_eq!(ev.state_was, ReviewState::Approved);
        assert_eq!(a.state, ReviewState::Dismissed);
    }

    #[test]
    fn latest_review_per_reviewer_wins() {
        let reviews = vec![
            review(1, 8, ReviewState::Approved),
            review(2, 8, ReviewState::ChangesRequested),
            review(3, 9, ReviewState::Approved),
            review(4, 9, ReviewState::Dismissed),
            review(5, 10, ReviewState::Approved),
            review(6, 10, ReviewState::Commented),
            review(7, 11, ReviewState::Approved),
        ];
        let latest = latest_enforced_reviews(&reviews, |u| u != UserId(11));
        let ids: Vec<u64> = latest.iter().map(|r| r.id.0).collect();
        assert_eq!(
            ids,
            vec![5, 2],
            "comments don't override; dismissal hides; non-writers dropped"
        );
    }

    #[test]
    fn required_approvals() {
        let a = review(1, 8, ReviewState::Approved);
        let b = review(2, 9, ReviewState::Approved);
        let policy = ReviewPolicy {
            required_approving_review_count: 2,
            ..Default::default()
        };
        let one = [&a];
        let d = evaluate_review_policy(&policy, &inputs(&one, &[]));
        assert!(!d.fulfilled);
        assert_eq!(
            d.message.as_deref(),
            Some("At least 2 approving reviews are required by reviewers with write access.")
        );
        assert_eq!(d.failed_rule_type(), Some("pull_request"));
        let two = [&a, &b];
        let d = evaluate_review_policy(&policy, &inputs(&two, &[]));
        assert!(d.fulfilled);
        assert_eq!(
            d.message.as_deref(),
            Some("2 approving reviews by reviewers with write access.")
        );
        let c = review(3, 10, ReviewState::ChangesRequested);
        let three = [&a, &b, &c];
        let d = evaluate_review_policy(&policy, &inputs(&three, &[]));
        assert_eq!(d.message.as_deref(), Some("1 review requesting changes and 2 approving reviews by reviewers with write access."));
        let zero = ReviewPolicy::default();
        assert_eq!(
            evaluate_review_policy(&zero, &inputs(&[], &[])).code,
            DecisionCode::ReviewPolicyNotRequired
        );
    }

    #[test]
    fn code_owners() {
        let a = review(1, 8, ReviewState::Approved);
        let policy = ReviewPolicy {
            required_approving_review_count: 1,
            require_code_owner_review: true,
            ..Default::default()
        };
        let rules = vec![
            vec![CodeOwner::User {
                id: UserId(7),
                login: "author".into(),
            }],
            vec![CodeOwner::Team {
                id: TeamId(3),
                combined_slug: "org/core".into(),
            }],
            vec![
                CodeOwner::User {
                    id: UserId(20),
                    login: "zed".into(),
                },
                CodeOwner::User {
                    id: UserId(21),
                    login: "amy".into(),
                },
            ],
        ];
        let revs = [&a];
        let mut i = inputs(&revs, &[]);
        i.code_owners_by_rule = Some(&rules);
        let member = |t: TeamId, u: UserId| t == TeamId(3) && u == UserId(8);
        i.team_has_member = &member;
        let d = evaluate_review_policy(&policy, &i);
        assert_eq!(
            d.message.as_deref(),
            Some("Waiting on code owner review from amy and/or zed.")
        );
        i.code_owners_by_rule = None;
        assert_eq!(
            evaluate_review_policy(&policy, &i).message.as_deref(),
            Some("Could not determine code owners from the current diff.")
        );
    }

    #[test]
    fn stale_statuses_and_dismissals() {
        let mut stale = review(1, 8, ReviewState::Approved);
        stale.head_sha = oid('1');
        let current = review(2, 9, ReviewState::Approved);
        let mut merge_moved = review(3, 10, ReviewState::Approved);
        merge_moved.merge_base_sha = Some(oid('2'));
        let changes = review(4, 11, ReviewState::ChangesRequested);
        let reviews = [&stale, &current, &merge_moved, &changes];
        let trees = |c: &Oid| -> Option<Oid> {
            Some(match c.as_str().chars().next()? {
                '1' => oid('e'),
                '2' => oid('f'),
                'a' => oid('d'),
                _ => oid('9'),
            })
        };
        let statuses = review_statuses(&reviews, true, &oid('b'), Some(&oid('a')), &trees);
        assert_eq!(
            statuses,
            vec![
                (ReviewId(1), ReviewStatus::StaleHeadChanged),
                (ReviewId(2), ReviewStatus::Current),
                (ReviewId(3), ReviewStatus::StaleMergeChanged),
                (ReviewId(4), ReviewStatus::Current),
            ]
        );
        assert!(should_dismiss_stale_reviews(
            true,
            true,
            false,
            false,
            false,
            &statuses,
            |id| id != ReviewId(4)
        ));
        let d = stale_dismissals(&reviews, &statuses, false, true, &oid('b'));
        assert_eq!(
            d,
            vec![
                (ReviewId(1), DismissReason::ViaCommit(oid('b'))),
                (
                    ReviewId(3),
                    DismissReason::Message("The merge-base changed after approval.".into())
                ),
            ]
        );
        let d = stale_dismissals(&reviews, &statuses, true, false, &oid('b'));
        assert_eq!(d.len(), 3, "a base change dismisses every approval");
    }

    #[test]
    fn last_push_approval() {
        let a = review(1, 8, ReviewState::Approved);
        let policy = ReviewPolicy {
            required_approving_review_count: 1,
            require_last_push_approval: true,
            ..Default::default()
        };
        let revs = [&a];
        let statuses = [(ReviewId(1), ReviewStatus::Current)];
        let mut i = inputs(&revs, &statuses);
        i.last_pusher = Some((UserId(8), Some("pat".into())));
        assert_eq!(
            evaluate_review_policy(&policy, &i).message.as_deref(),
            Some("New changes require approval from someone other than pat because they were the last pusher.")
        );
        i.last_pusher = Some((UserId(99), None));
        assert!(evaluate_review_policy(&policy, &i).fulfilled);
    }
}
