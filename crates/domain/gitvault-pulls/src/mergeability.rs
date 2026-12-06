//! `mergeable_state` (legacy `PullRequest::MergeState#status`,
//! packages/pull_requests/app/models/pull_request/merge_state.rb) as a pure
//! function over its inputs.
//!
//! Legacy never returns `draft` from `MergeState#status`: the value exists
//! only in the GraphQL enum, deprecated in favour of `isDraft`
//! (app/platform/enums/merge_state_status.rb:14-16). [`derive`] matches that;
//! [`derive_with_draft`] is offered for callers that want the deprecated value.

use crate::merge_method::MergeMethod;

/// Legacy merge state symbols (`:clean`, `:dirty`, ...). Serialized lower-case
/// in REST (`mergeable_state`) and upper-case in GraphQL.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MergeableState {
    Clean,
    Dirty,
    Unstable,
    Blocked,
    Behind,
    Draft,
    Unknown,
    HasHooks,
}

impl MergeableState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Clean => "clean",
            Self::Dirty => "dirty",
            Self::Unstable => "unstable",
            Self::Blocked => "blocked",
            Self::Behind => "behind",
            Self::Draft => "draft",
            Self::Unknown => "unknown",
            Self::HasHooks => "has_hooks",
        }
    }

    /// Legacy `ready_for_auto_merge_job?` (merge_state.rb:33-35).
    pub fn ready_for_auto_merge(self) -> bool {
        matches!(
            self,
            Self::Clean | Self::Unstable | Self::HasHooks | Self::Unknown
        )
    }
}

/// Legacy combined commit status of the head (`pull.combined_status`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CombinedStatus {
    /// No statuses or check runs at all (`!combined_status.any?`).
    None,
    Green,
    NotGreen,
}

/// The rule engine's verdict for the merge ref update, for the current viewer.
/// Rule types are the legacy strings (`"required_status_checks"`,
/// `"pull_request"`, ...). A review requirement that is not met appears as a
/// failed `"pull_request"` rule; see [`crate::reviews::evaluate_review_policy`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProtectionResult {
    pub failed_rule_types: Vec<String>,
    /// Legacy `RuleSuite#git_error?`.
    pub git_error: bool,
}

impl ProtectionResult {
    /// The core rule suite for the merge ref update (from
    /// `UpdateRefService::evaluate_rules` with the merge's write origin):
    /// every failed rule type, bypassable ones included, as legacy's
    /// `failed_rule_types`. The legacy messages stay in the suite.
    pub fn from_rule_suite(suite: &gitvault_core::rulesets::RuleSuite) -> Self {
        Self { failed_rule_types: suite.failed_rule_types(), git_error: false }
    }
}

/// Inputs to [`derive`]. Each field names the legacy method it replaces.
#[derive(Clone, Debug)]
pub struct MergeabilityInputs {
    /// `pull.base_ref_exist?`
    pub base_ref_exists: bool,
    /// `pull.mergeable` column: `Some(false)` means conflicts.
    pub mergeable: Option<bool>,
    /// Whether a viewer is present; legacy evaluates rules only for one.
    pub viewer_present: bool,
    /// `has_unverified_email?`: the viewer fails content authorization for merging.
    pub viewer_unverified_email: bool,
    /// `None` when the base branch has no rules (`base_branch_rule_evaluator` blank).
    pub protection: Option<ProtectionResult>,
    /// `rules_to_consider` for this repository, merge method and options
    /// ([`rules_to_consider`]).
    pub rules_to_consider: Vec<String>,
    /// `!loose_policy?`: strict required status checks.
    pub strict_status_checks: bool,
    /// `up_to_date?`: the head contains the base tip.
    pub up_to_date: bool,
    /// `blocked_by_base_branch_locked_for_merge_queue?`
    pub base_locked_for_merge_queue: bool,
    /// `blocked_by_invalid_merge_queue_config?`
    pub invalid_merge_queue_config: bool,
    /// `pull.action_required_check_suites(head_sha:).any?`
    pub action_required_check_suites: bool,
    pub combined_status: CombinedStatus,
    /// `pull.repository.has_pre_receive_hooks?`
    pub has_pre_receive_hooks: bool,
    pub merge_method: Option<MergeMethod>,
}

/// Legacy `COMMIT_METADATA_RULE_TYPES`
/// (packages/repositories/app/public/repositories/domain/rulesets.rb:12-16).
pub const COMMIT_METADATA_RULE_TYPES: &[&str] = &[
    "commit_message_pattern",
    "commit_author_email_pattern",
    "committer_email_pattern",
];

/// Legacy `PULL_REQUEST_MERGEABILITY_IGNORE_RULE_TYPES` and friends
/// (packages/pull_requests/app/models/merge_conditions/pull_request_rules.rb:9-13).
pub const IGNORE_RULE_TYPES: &[&str] =
    &["required_linear_history", "merge_queue", "non_fast_forward"];
pub const IGNORE_CHECKS: &[&str] = &["required_status_checks", "required_workflow_status_checks"];

/// Legacy `MergeConditions::PullRequestRules.get_rules_to_consider`
/// (pull_request_rules.rb:78-95). `registered` is the rule engine registry's
/// rule types. The `pulls_skip_checks_workflows_rule` flag is treated as off.
pub fn rules_to_consider(
    registered: &[&str],
    merge_method: Option<MergeMethod>,
    skip_checks: bool,
    merge_queue_deploy_then_merge: bool,
    prx_merge_improvements: bool,
) -> Vec<String> {
    let mut rules: Vec<String> = registered
        .iter()
        .filter(|r| !IGNORE_RULE_TYPES.contains(r))
        .map(|r| (*r).to_owned())
        .collect();
    if merge_method == Some(MergeMethod::Merge) {
        rules.push("required_linear_history".into());
    }
    if merge_method == Some(MergeMethod::Squash) && prx_merge_improvements {
        rules.retain(|r| !COMMIT_METADATA_RULE_TYPES.contains(&r.as_str()));
    }
    if skip_checks {
        rules.retain(|r| !IGNORE_CHECKS.contains(&r.as_str()));
    }
    if merge_queue_deploy_then_merge {
        rules.retain(|r| r != "required_deployments");
    }
    rules
}

/// Legacy `MergeState#async_status` (merge_state.rb:125-151) and
/// `#async_mergeable_rules_status` (merge_state.rb:573-645).
pub fn derive(i: &MergeabilityInputs) -> MergeableState {
    use MergeableState::*;
    if !i.base_ref_exists {
        return Dirty;
    }
    match i.mergeable {
        Some(false) => return Dirty,
        None => return Unknown,
        Some(true) => {}
    }
    if i.viewer_unverified_email {
        return Blocked;
    }
    let unfulfilled = match (&i.protection, i.viewer_present) {
        (Some(p), true) if !p.failed_rule_types.is_empty() || p.git_error => Some(p),
        _ => None,
    };
    let Some(result) = unfulfilled else {
        return if i.base_locked_for_merge_queue {
            Blocked
        } else {
            fulfilled_status(i)
        };
    };
    let failed = |t: &str| result.failed_rule_types.iter().any(|f| f == t);
    if failed("required_status_checks") {
        return if !i.strict_status_checks || i.up_to_date {
            Blocked
        } else {
            Behind
        };
    }
    if result
        .failed_rule_types
        .iter()
        .any(|f| i.rules_to_consider.contains(f))
    {
        return Blocked;
    }
    if result.git_error {
        return Unknown;
    }
    if failed("merge_queue") {
        return if i.invalid_merge_queue_config {
            Blocked
        } else {
            fulfilled_status(i)
        };
    }
    if failed("required_linear_history") || failed("non_fast_forward") {
        return fulfilled_status(i);
    }
    if i.merge_method == Some(MergeMethod::Squash)
        && result
            .failed_rule_types
            .iter()
            .any(|f| COMMIT_METADATA_RULE_TYPES.contains(&f.as_str()))
    {
        return fulfilled_status(i);
    }
    // Legacy reports an unexpected state to Failbot here.
    Blocked
}

/// [`derive`], but a draft pull request reports the deprecated `draft` state
/// once git mergeability is known (GraphQL `MergeStateStatus.DRAFT`).
pub fn derive_with_draft(i: &MergeabilityInputs, is_draft: bool) -> MergeableState {
    let state = derive(i);
    if is_draft && !matches!(state, MergeableState::Dirty | MergeableState::Unknown) {
        MergeableState::Draft
    } else {
        state
    }
}

/// Legacy `protected_branch_policy_fulfilled_status` (merge_state.rb:173-183).
/// Legacy returns `nil` when none of the branches match, which cannot happen
/// because `dirty_status?` is `!clean_status?`.
fn fulfilled_status(i: &MergeabilityInputs) -> MergeableState {
    let clean_status = i.combined_status != CombinedStatus::NotGreen;
    if i.action_required_check_suites || !clean_status {
        MergeableState::Unstable
    } else if i.has_pre_receive_hooks {
        MergeableState::HasHooks
    } else {
        MergeableState::Clean
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use MergeableState::*;

    fn base() -> MergeabilityInputs {
        MergeabilityInputs {
            base_ref_exists: true,
            mergeable: Some(true),
            viewer_present: true,
            viewer_unverified_email: false,
            protection: None,
            rules_to_consider: rules_to_consider(
                &[
                    "pull_request",
                    "required_status_checks",
                    "required_linear_history",
                    "merge_queue",
                    "non_fast_forward",
                ],
                Some(MergeMethod::Squash),
                false,
                false,
                false,
            ),
            strict_status_checks: false,
            up_to_date: true,
            base_locked_for_merge_queue: false,
            invalid_merge_queue_config: false,
            action_required_check_suites: false,
            combined_status: CombinedStatus::None,
            has_pre_receive_hooks: false,
            merge_method: Some(MergeMethod::Squash),
        }
    }

    fn failing(rules: &[&str]) -> Option<ProtectionResult> {
        Some(ProtectionResult {
            failed_rule_types: rules.iter().map(|s| s.to_string()).collect(),
            git_error: false,
        })
    }

    #[test]
    fn git_state_first() {
        let mut i = base();
        i.mergeable = Some(false);
        assert_eq!(derive(&i), Dirty);
        i.mergeable = None;
        assert_eq!(derive(&i), Unknown);
        i.base_ref_exists = false;
        assert_eq!(derive(&i), Dirty);
    }

    #[test]
    fn fulfilled_statuses() {
        let mut i = base();
        assert_eq!(derive(&i), Clean);
        i.has_pre_receive_hooks = true;
        assert_eq!(derive(&i), HasHooks);
        i.combined_status = CombinedStatus::NotGreen;
        assert_eq!(derive(&i), Unstable);
        i.combined_status = CombinedStatus::Green;
        i.action_required_check_suites = true;
        assert_eq!(derive(&i), Unstable);
    }

    #[test]
    fn status_checks_blocked_or_behind() {
        let mut i = base();
        i.protection = failing(&["required_status_checks"]);
        assert_eq!(derive(&i), Blocked);
        i.strict_status_checks = true;
        i.up_to_date = false;
        assert_eq!(derive(&i), Behind);
    }

    #[test]
    fn reviews_block_and_merge_time_rules_do_not() {
        let mut i = base();
        i.protection = failing(&["pull_request"]);
        assert_eq!(derive(&i), Blocked);
        i.protection = failing(&["required_linear_history"]);
        assert_eq!(
            derive(&i),
            Clean,
            "linear history is enforced at merge time for squash"
        );
        i.merge_method = Some(MergeMethod::Merge);
        i.rules_to_consider.push("required_linear_history".into());
        assert_eq!(derive(&i), Blocked);
        i.viewer_present = false;
        assert_eq!(derive(&i), Clean, "rules are evaluated only for a viewer");
    }

    #[test]
    fn email_lock_git_error_and_draft() {
        let mut i = base();
        i.base_locked_for_merge_queue = true;
        assert_eq!(derive(&i), Blocked);
        i.base_locked_for_merge_queue = false;
        i.protection = Some(ProtectionResult {
            failed_rule_types: vec![],
            git_error: true,
        });
        assert_eq!(derive(&i), Unknown);
        i.protection = None;
        i.viewer_unverified_email = true;
        assert_eq!(derive(&i), Blocked);
        i.viewer_unverified_email = false;
        assert_eq!(derive(&i), Clean);
        assert_eq!(derive_with_draft(&i, true), Draft);
    }
}
