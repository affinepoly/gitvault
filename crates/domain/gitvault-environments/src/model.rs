//! Environments and gates (`environment.rb`, `gate.rb`): one environment
//! per (repository, name), each with at most one gate of each built-in
//! type and one custom gate per app.

use crate::Timestamp;

/// Reviewers per required-reviewers gate (`Gate::MAX_APPROVERS`).
pub const MAX_APPROVERS: usize = 6;
/// The longest wait timer in minutes, 30 days (`Gate::MAX_TIMEOUT_MINUTES`).
/// The gate's own validation is `less_than`, so this value itself is never
/// stored.
pub const MAX_TIMEOUT_MINUTES: i64 = 43_200;
/// Stored in front of a tag policy's pattern
/// (`GateBranchPolicy::PROTECTED_TAG_PREFIX`).
pub const PROTECTED_TAG_PREFIX: &str = "refs/tags/gh/";

/// What a reviewer is (`gate_approvers.approver_type`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ReviewerKind {
    /// A user with read access to the repository.
    User,
    /// A closed team with access to the repository.
    Team,
}

impl ReviewerKind {
    /// The API and column spelling.
    ///
    /// # Returns
    /// `"User"` or `"Team"`.
    pub fn as_str(self) -> &'static str {
        match self {
            ReviewerKind::User => "User",
            ReviewerKind::Team => "Team",
        }
    }

    /// Reads the API spelling (`deployment-reviewer-type.yaml`).
    ///
    /// # Parameters:
    /// - `s`: the request value.
    ///
    /// # Returns
    /// The kind, or `None` for anything but `"User"` and `"Team"`.
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "User" => Some(ReviewerKind::User),
            "Team" => Some(ReviewerKind::Team),
            _ => None,
        }
    }
}

/// One reviewer of a required-reviewers gate (a `gate_approvers` row).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Reviewer {
    pub kind: ReviewerKind,
    pub id: u64,
}

/// A deployment branch or tag policy (`gate_branch_policies`). Tag
/// policies are stored with [`PROTECTED_TAG_PREFIX`] in front.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BranchPolicy {
    /// 0 until the store assigns one.
    pub id: u64,
    /// The column value, prefix included.
    pub stored_name: String,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

impl BranchPolicy {
    /// `is_tag_policy?`.
    ///
    /// # Returns
    /// Whether the stored name carries the tag prefix.
    pub fn is_tag(&self) -> bool {
        self.stored_name.starts_with(PROTECTED_TAG_PREFIX)
    }

    /// The pattern as the API shows it (`name`, prefix removed).
    ///
    /// # Returns
    /// The pattern.
    pub fn name(&self) -> &str {
        self.stored_name.strip_prefix(PROTECTED_TAG_PREFIX).unwrap_or(&self.stored_name)
    }

    /// The API `type`.
    ///
    /// # Returns
    /// `"tag"` or `"branch"`.
    pub fn kind(&self) -> &'static str {
        if self.is_tag() {
            "tag"
        } else {
            "branch"
        }
    }
}

/// What a gate enforces (`gates.type` and its columns).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Rule {
    /// `timeout`: wait this many minutes before a job proceeds.
    WaitTimer { minutes: u32 },
    /// `manual_approval`: one of the reviewers must approve.
    RequiredReviewers { reviewers: Vec<Reviewer>, prevent_self_review: bool },
    /// `branch_policy`: only protected branches, or only the refs matching
    /// `policies`, may deploy.
    BranchPolicy { protected_branches: bool, policies: Vec<BranchPolicy> },
    /// `custom`: a GitVault App decides.
    Custom { integration_id: u64 },
}

impl Rule {
    /// The API `type` (`gate_hash`: `timeout` is `wait_timer`,
    /// `manual_approval` is `required_reviewers`).
    ///
    /// # Returns
    /// The type name.
    pub fn api_type(&self) -> &'static str {
        match self {
            Rule::WaitTimer { .. } => "wait_timer",
            Rule::RequiredReviewers { .. } => "required_reviewers",
            Rule::BranchPolicy { .. } => "branch_policy",
            Rule::Custom { .. } => "custom",
        }
    }
}

/// A protection rule of an environment (a `gates` row).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gate {
    /// 0 until the store assigns one; ids grow, so gates sort by age.
    pub id: u64,
    pub rule: Rule,
}

/// An environment (`environments`) with its gates in id order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Environment {
    pub id: u64,
    pub repository_id: u64,
    pub name: String,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    /// `gates_admin_enforced`: admins may not bypass the rules.
    pub gates_admin_enforced: bool,
    pub gates: Vec<Gate>,
}

impl Environment {
    /// A new environment with no gates.
    ///
    /// # Parameters:
    /// - `id`: the row id.
    /// - `repository_id`: the repository.
    /// - `name`: the normalized name ([`crate::EnvironmentName`]).
    /// - `now`: the creation time.
    ///
    /// # Returns
    /// The environment.
    pub fn new(id: u64, repository_id: u64, name: String, now: Timestamp) -> Self {
        Self { id, repository_id, name, created_at: now, updated_at: now, gates_admin_enforced: false, gates: Vec::new() }
    }

    /// `can_admins_bypass?`.
    ///
    /// # Returns
    /// Whether admins may bypass the protection rules.
    pub fn can_admins_bypass(&self) -> bool {
        !self.gates_admin_enforced
    }

    /// The gates `environment_hash_with_built_in_gates` shows: every gate
    /// but the custom ones, in id order.
    ///
    /// # Returns
    /// The built-in gates.
    pub fn built_in_gates(&self) -> impl Iterator<Item = &Gate> {
        self.gates.iter().filter(|g| !matches!(g.rule, Rule::Custom { .. }))
    }

    /// `custom_gates`, in id order.
    ///
    /// # Returns
    /// The custom gates.
    pub fn custom_gates(&self) -> impl Iterator<Item = &Gate> {
        self.gates.iter().filter(|g| matches!(g.rule, Rule::Custom { .. }))
    }

    /// `branch_policy_gate`: whether one exists and whether it allows
    /// protected branches only.
    ///
    /// # Returns
    /// `Some(protected_branches)`, or `None` without a branch policy gate.
    pub fn branch_policy_protected(&self) -> Option<bool> {
        self.gates.iter().find_map(|g| match &g.rule {
            Rule::BranchPolicy { protected_branches, .. } => Some(*protected_branches),
            _ => None,
        })
    }

    /// The custom branch and tag policies, when the environment has a
    /// branch policy gate that is not "protected branches only" (the
    /// condition every policy endpoint checks first).
    ///
    /// # Returns
    /// The policies, or `None` when the endpoints answer 404.
    pub fn custom_policies(&self) -> Option<&Vec<BranchPolicy>> {
        self.gates.iter().find_map(|g| match &g.rule {
            Rule::BranchPolicy { protected_branches: false, policies } => Some(policies),
            _ => None,
        })
    }

    /// [`Environment::custom_policies`], mutable.
    ///
    /// # Returns
    /// The policies, or `None`.
    pub fn custom_policies_mut(&mut self) -> Option<&mut Vec<BranchPolicy>> {
        self.gates.iter_mut().find_map(|g| match &mut g.rule {
            Rule::BranchPolicy { protected_branches: false, policies } => Some(policies),
            _ => None,
        })
    }

    /// The integration ids of the custom gates.
    ///
    /// # Returns
    /// The ids, in gate order.
    pub fn custom_integration_ids(&self) -> Vec<u64> {
        self.custom_gates()
            .filter_map(|g| match g.rule {
                Rule::Custom { integration_id } => Some(integration_id),
                _ => None,
            })
            .collect()
    }

    /// Adds a custom gate for an app, unless one exists
    /// (`create_or_update_custom_protection_rules` with one more id).
    ///
    /// # Parameters:
    /// - `integration_id`: the app.
    ///
    /// # Returns
    /// Whether a gate was added.
    pub fn add_custom_gate(&mut self, integration_id: u64) -> bool {
        if self.custom_integration_ids().contains(&integration_id) {
            return false;
        }
        self.gates.push(Gate { id: 0, rule: Rule::Custom { integration_id } });
        true
    }

    /// Removes a gate.
    ///
    /// # Parameters:
    /// - `gate_id`: the gate.
    ///
    /// # Returns
    /// Whether a gate was removed.
    pub fn remove_gate(&mut self, gate_id: u64) -> bool {
        let before = self.gates.len();
        self.gates.retain(|g| g.id != gate_id);
        self.gates.len() != before
    }

    /// The index of the first gate matching `pred`.
    pub(crate) fn gate_index(&self, pred: impl Fn(&Rule) -> bool) -> Option<usize> {
        self.gates.iter().position(|g| pred(&g.rule))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tag_policies_hide_their_prefix() {
        let p = BranchPolicy { id: 1, stored_name: "refs/tags/gh/v*".into(), created_at: 0, updated_at: 0 };
        assert!(p.is_tag());
        assert_eq!((p.name(), p.kind()), ("v*", "tag"));
        let b = BranchPolicy { stored_name: "release/*".into(), ..p };
        assert_eq!((b.name(), b.kind()), ("release/*", "branch"));
    }

    #[test]
    fn custom_gates_are_kept_apart() {
        let mut e = Environment::new(1, 1, "prod".into(), 0);
        e.gates.push(Gate { id: 3, rule: Rule::WaitTimer { minutes: 5 } });
        assert!(e.add_custom_gate(9));
        assert!(!e.add_custom_gate(9));
        assert_eq!(e.built_in_gates().count(), 1);
        assert_eq!(e.custom_integration_ids(), vec![9]);
        assert!(e.remove_gate(3));
        assert!(!e.remove_gate(3));
    }
}
