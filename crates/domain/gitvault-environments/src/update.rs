//! `Environment.create_or_update_environment` (`environment.rb`): the
//! steps of a create-or-update request, in legacy order.
//!
//! Each step changes the environment only when it succeeds, and the steps
//! before a failing one stay applied (legacy commits each step on its own),
//! so callers save the environment whatever [`EnvironmentUpdate::apply`]
//! returns.

use crate::model::{Environment, Gate, Reviewer, Rule, MAX_APPROVERS, MAX_TIMEOUT_MINUTES};
use crate::{EnvironmentError, Timestamp};

/// A requested reviewer that exists, and whether it may approve on this
/// repository (`GateApprover#can_approve?`: a user with read access, or a
/// closed team of the repository's organization with access to it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CandidateReviewer {
    pub reviewer: Reviewer,
    pub can_approve: bool,
}

/// The `reviewers` key of a request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReviewersChange {
    /// `null` or `[]`: remove the required-reviewers gate.
    Remove,
    /// A non-empty list: the entries that resolved to a user or team, in
    /// request order (`resolve_reviewers`). May be empty when none did.
    Set(Vec<CandidateReviewer>),
}

/// The keys of a create-or-update request (`None`: the key was absent).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EnvironmentUpdate {
    pub reviewers: Option<ReviewersChange>,
    pub prevent_self_review: Option<bool>,
    pub wait_timer: Option<i64>,
    pub can_admins_bypass: Option<bool>,
    /// `Some(None)` is `null`: remove the branch policy gate.
    /// `Some(Some((protected_branches, custom_branch_policies)))` sets it.
    pub deployment_branch_policy: Option<Option<(bool, bool)>>,
}

impl EnvironmentUpdate {
    /// Applies the request to `env`, step by step.
    ///
    /// # Parameters:
    /// - `env`: the environment, created or found by name.
    /// - `now`: the time of the request (`updated_at` when the bypass flag
    ///   is written).
    ///
    /// # Returns
    /// Nothing; `env` holds the result.
    ///
    /// # Errors
    /// The first step that refused, with the legacy message. `env` then
    /// holds the steps before it.
    pub fn apply(&self, env: &mut Environment, now: Timestamp) -> Result<(), EnvironmentError> {
        match &self.reviewers {
            Some(ReviewersChange::Set(candidates)) => {
                let set = ApprovalChange { approvers: Some(candidates), prevent_self_review: self.prevent_self_review, changed: false };
                set.apply(env)?;
            }
            Some(ReviewersChange::Remove) => {
                env.gates.retain(|g| !matches!(g.rule, Rule::RequiredReviewers { .. }));
            }
            None => {}
        }
        if let Some(timeout) = self.wait_timer {
            Self::wait_timer(env, timeout)?;
        }
        if let Some(bypass) = self.can_admins_bypass {
            env.gates_admin_enforced = !bypass;
            env.updated_at = now;
        }
        match self.deployment_branch_policy {
            Some(Some((protected, custom))) => {
                if protected == custom {
                    return Err(EnvironmentError::new(
                        "\"custom_branch_policies\" and \"protected_branches\" cannot have the same value",
                    ));
                }
                Self::branch_policy_gate(env, protected);
            }
            Some(None) => env.gates.retain(|g| !matches!(g.rule, Rule::BranchPolicy { .. })),
            None => {}
        }
        if let (Some(psr), None) = (self.prevent_self_review, &self.reviewers) {
            ApprovalChange { approvers: None, prevent_self_review: Some(psr), changed: true }.apply(env)?;
        }
        Ok(())
    }

    /// `create_or_update_wait_gate` / `remove_wait_gate`. A positive
    /// timeout over the maximum is refused; the maximum itself fails the
    /// gate's `less_than` validation, which legacy ignores (no gate, or the
    /// old timeout).
    fn wait_timer(env: &mut Environment, timeout: i64) -> Result<(), EnvironmentError> {
        let existing = env.gate_index(|r| matches!(r, Rule::WaitTimer { .. }));
        if timeout <= 0 {
            if let Some(i) = existing {
                env.gates.remove(i);
            }
            return Ok(());
        }
        if timeout > MAX_TIMEOUT_MINUTES {
            return Err(EnvironmentError::new(format!(
                "Failed to create the environment protection rule. The wait timer cannot be greater than {MAX_TIMEOUT_MINUTES} minutes."
            )));
        }
        if timeout == MAX_TIMEOUT_MINUTES {
            return Ok(());
        }
        let minutes = timeout as u32;
        match existing {
            Some(i) => env.gates[i].rule = Rule::WaitTimer { minutes },
            None => env.gates.push(Gate { id: 0, rule: Rule::WaitTimer { minutes } }),
        }
        Ok(())
    }

    /// `create_branch_policy_gate`: unchanged when the kind matches, else a
    /// new gate (its policies start empty).
    fn branch_policy_gate(env: &mut Environment, protected: bool) {
        if env.branch_policy_protected() == Some(protected) {
            return;
        }
        env.gates.retain(|g| !matches!(g.rule, Rule::BranchPolicy { .. }));
        env.gates.push(Gate { id: 0, rule: Rule::BranchPolicy { protected_branches: protected, policies: Vec::new() } });
    }
}

/// `create_or_update_approval_gate(approvers, prevent_self_review:,
/// prevent_self_review_changed:)`, in one transaction.
struct ApprovalChange<'a> {
    approvers: Option<&'a [CandidateReviewer]>,
    prevent_self_review: Option<bool>,
    changed: bool,
}

impl ApprovalChange<'_> {
    fn apply(&self, env: &mut Environment) -> Result<(), EnvironmentError> {
        if let Some(a) = self.approvers {
            if a.len() > MAX_APPROVERS {
                return Err(EnvironmentError::new(format!(
                    "Failed to create the environment protection rule. Required reviewers can have at most {MAX_APPROVERS} reviewers."
                )));
            }
            if a.is_empty() {
                return Err(EnvironmentError::new(
                    "Failed to create the environment protection rule. Required reviewers must have at least one reviewer.",
                ));
            }
        }
        // The transaction: work on a copy, keep it on success.
        let mut gates = env.gates.clone();
        let i = match gates.iter().position(|g| matches!(g.rule, Rule::RequiredReviewers { .. })) {
            Some(i) => i,
            None => {
                gates.push(Gate { id: 0, rule: Rule::RequiredReviewers { reviewers: Vec::new(), prevent_self_review: false } });
                gates.len() - 1
            }
        };
        let Rule::RequiredReviewers { reviewers, prevent_self_review } = &mut gates[i].rule else {
            unreachable!("found by kind")
        };
        if let Some(a) = self.approvers {
            // Legacy compares the approver ids only.
            let mut have: Vec<u64> = reviewers.iter().map(|r| r.id).collect();
            let mut want: Vec<u64> = a.iter().map(|c| c.reviewer.id).collect();
            have.sort_unstable();
            want.sort_unstable();
            if have != want {
                // `set_approvers`: replace; invalid or repeated approvers
                // are skipped without an error.
                reviewers.clear();
                for c in a.iter().filter(|c| c.can_approve) {
                    if !reviewers.contains(&c.reviewer) {
                        reviewers.push(c.reviewer);
                    }
                }
            }
        }
        const NEED_ONE: &str = "Failed to create or update the environment protection rule. Required reviewers must have at least one reviewer to set prevent_self_review.";
        if let Some(psr) = self.prevent_self_review {
            if reviewers.is_empty() && !psr && self.changed {
                return Err(EnvironmentError::new(NEED_ONE));
            }
            if *prevent_self_review != psr {
                if reviewers.is_empty() {
                    return Err(EnvironmentError::new(NEED_ONE));
                }
                *prevent_self_review = psr;
            }
        }
        env.gates = gates;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ReviewerKind;

    fn user(id: u64, can_approve: bool) -> CandidateReviewer {
        CandidateReviewer { reviewer: Reviewer { kind: ReviewerKind::User, id }, can_approve }
    }

    fn env() -> Environment {
        Environment::new(1, 1, "prod".into(), 100)
    }

    fn reviewers(e: &Environment) -> Option<(Vec<u64>, bool)> {
        e.gates.iter().find_map(|g| match &g.rule {
            Rule::RequiredReviewers { reviewers, prevent_self_review } => {
                Some((reviewers.iter().map(|r| r.id).collect(), *prevent_self_review))
            }
            _ => None,
        })
    }

    #[test]
    fn reviewers_are_set_and_removed() {
        let mut e = env();
        let up = EnvironmentUpdate {
            reviewers: Some(ReviewersChange::Set(vec![user(2, true), user(3, false), user(2, true)])),
            prevent_self_review: Some(true),
            ..Default::default()
        };
        up.apply(&mut e, 200).unwrap();
        assert_eq!(reviewers(&e), Some((vec![2], true)));
        assert_eq!(e.updated_at, 100);
        let rm = EnvironmentUpdate { reviewers: Some(ReviewersChange::Remove), ..Default::default() };
        rm.apply(&mut e, 200).unwrap();
        assert_eq!(reviewers(&e), None);
    }

    #[test]
    fn reviewer_limits() {
        let mut e = env();
        let seven = (1..=7).map(|i| user(i, true)).collect();
        let err = EnvironmentUpdate { reviewers: Some(ReviewersChange::Set(seven)), ..Default::default() }.apply(&mut e, 0);
        assert!(err.unwrap_err().message().contains("at most 6 reviewers"));
        let none = EnvironmentUpdate { reviewers: Some(ReviewersChange::Set(vec![])), ..Default::default() }.apply(&mut e, 0);
        assert!(none.unwrap_err().message().contains("at least one reviewer."));
        assert!(e.gates.is_empty());
    }

    #[test]
    fn prevent_self_review_alone_needs_reviewers() {
        let mut e = env();
        for psr in [true, false] {
            let up = EnvironmentUpdate { prevent_self_review: Some(psr), ..Default::default() };
            assert!(up.apply(&mut e, 0).unwrap_err().message().ends_with("to set prevent_self_review."));
            assert!(e.gates.is_empty(), "rolled back");
        }
        EnvironmentUpdate { reviewers: Some(ReviewersChange::Set(vec![user(2, true)])), ..Default::default() }
            .apply(&mut e, 0)
            .unwrap();
        EnvironmentUpdate { prevent_self_review: Some(true), ..Default::default() }.apply(&mut e, 0).unwrap();
        assert_eq!(reviewers(&e), Some((vec![2], true)));
    }

    #[test]
    fn wait_timer_bounds() {
        let mut e = env();
        let set = |t| EnvironmentUpdate { wait_timer: Some(t), ..Default::default() };
        set(30).apply(&mut e, 0).unwrap();
        assert_eq!(e.gates[0].rule, Rule::WaitTimer { minutes: 30 });
        set(43_200).apply(&mut e, 0).unwrap();
        assert_eq!(e.gates[0].rule, Rule::WaitTimer { minutes: 30 }, "the maximum is silently not stored");
        assert!(set(43_201).apply(&mut e, 0).unwrap_err().message().contains("cannot be greater than 43200 minutes"));
        set(0).apply(&mut e, 0).unwrap();
        assert!(e.gates.is_empty());
    }

    #[test]
    fn earlier_steps_stay_applied() {
        let mut e = env();
        let up = EnvironmentUpdate {
            wait_timer: Some(5),
            can_admins_bypass: Some(false),
            deployment_branch_policy: Some(Some((true, true))),
            ..Default::default()
        };
        assert!(up.apply(&mut e, 300).unwrap_err().message().contains("cannot have the same value"));
        assert_eq!(e.gates.len(), 1);
        assert!(!e.can_admins_bypass());
        assert_eq!(e.updated_at, 300);
    }

    #[test]
    fn branch_policy_gate_is_replaced_on_kind_change() {
        let mut e = env();
        let set = |p| EnvironmentUpdate { deployment_branch_policy: Some(p), ..Default::default() };
        set(Some((false, true))).apply(&mut e, 0).unwrap();
        e.gates[0].id = 7;
        e.custom_policies_mut().unwrap().push(crate::BranchPolicy { id: 1, stored_name: "main".into(), created_at: 0, updated_at: 0 });
        set(Some((false, true))).apply(&mut e, 0).unwrap();
        assert_eq!(e.gates[0].id, 7, "same kind keeps the gate and its policies");
        set(Some((true, false))).apply(&mut e, 0).unwrap();
        assert_eq!((e.gates[0].id, e.branch_policy_protected()), (0, Some(true)));
        set(None).apply(&mut e, 0).unwrap();
        assert!(e.gates.is_empty());
    }
}
