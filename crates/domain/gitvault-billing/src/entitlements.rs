//! The `Entitlements` port: "is this allowed for this account?".

use std::future::Future;

use crate::messages;
use crate::plan::{Feature, Limit, Plan, Visibility, FREE};
use crate::trade::TradeRestriction;

pub type AccountId = u64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccountKind {
    User,
    Organization,
    /// Enterprise account (legacy `Business`).
    Business,
}

/// What the entitlement checks need to know about an account.
#[derive(Clone, Copy, Debug)]
pub struct Account {
    pub id: AccountId,
    pub kind: AccountKind,
    pub plan: &'static Plan,
    /// Disabled for billing reasons (legacy `disabled?`).
    pub disabled: bool,
    pub trade: TradeRestriction,
}

impl Account {
    /// `feature_gated_plan(fallback_to_free: true)`
    /// (packages/billing/app/models/user/billing_dependency.rb:1484-1492):
    /// repository checks use the free plan when the plan owner is disabled
    /// (repository/plan_dependency.rb:14-24).
    pub fn gated_plan(&self, fallback_to_free: bool) -> &'static Plan {
        if fallback_to_free && self.disabled && self.plan.name != FREE.name {
            &FREE
        } else {
            self.plan
        }
    }

    /// `org:` argument: users/orgs pass `organization?`
    /// (billing_dependency.rb:1426), businesses always `false`
    /// (business/billing_dependency.rb:62-64).
    pub fn org_scope(&self) -> bool {
        self.kind == AccountKind::Organization
    }
}

/// A gated feature, optionally scoped to a repository visibility.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FeatureCheck {
    pub feature: Feature,
    pub visibility: Option<Visibility>,
    /// Repository-level check: falls back to free for disabled owners.
    pub for_repository: bool,
}

impl FeatureCheck {
    pub fn account(feature: Feature) -> Self {
        Self { feature, visibility: None, for_repository: false }
    }

    pub fn repo(feature: Feature, visibility: Visibility) -> Self {
        Self { feature, visibility: Some(visibility), for_repository: true }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Quota {
    Plan(Limit, Option<Visibility>),
    ActionsPrivateMinutes,
    PackageBandwidthGb,
    SharedStorageMb,
    CodespacesComputeMinutes,
    CodespacesStorageGbHours,
    /// Purchased seats (per-seat plans).
    Seats,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DenyReason {
    /// The plan does not include the feature.
    PlanDoesNotInclude,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Decision {
    Allowed,
    Denied(DenyReason),
}

impl Decision {
    pub fn is_allowed(&self) -> bool {
        matches!(self, Self::Allowed)
    }
}

/// Port. Adapters answer from plan data, a billing service, or nothing.
pub trait Entitlements: Send + Sync {
    fn allows<'a>(&'a self, account: &'a Account, check: FeatureCheck) -> impl Future<Output = Decision> + Send + 'a;

    /// `None` = unlimited.
    fn limit<'a>(&'a self, account: &'a Account, quota: Quota) -> impl Future<Output = Option<u64>> + Send + 'a;

    /// Current consumption, when the adapter tracks it.
    fn usage<'a>(&'a self, account: &'a Account, quota: Quota) -> impl Future<Output = Option<u64>> + Send + 'a;
}

/// Pure plan-table answer used by adapters.
pub fn plan_allows(account: &Account, check: FeatureCheck) -> Decision {
    let plan = account.gated_plan(check.for_repository);
    if plan.supports(check.feature, check.visibility, account.org_scope()) {
        Decision::Allowed
    } else {
        Decision::Denied(DenyReason::PlanDoesNotInclude)
    }
}

/// Pure plan-table limit. Plan values are returned as legacy stores them
/// (999999999999 means unlimited there); no value is mapped to `None`.
/// `Seats` is not a plan property and yields `None` here.
pub fn plan_limit(account: &Account, quota: Quota, for_repository: bool) -> Option<u64> {
    let plan = account.gated_plan(for_repository);
    let inc = plan.included;
    match quota {
        Quota::Plan(l, v) => Some(plan.limit(l, v, account.org_scope())),
        Quota::ActionsPrivateMinutes => Some(inc.actions_private_minutes.unwrap_or(0)),
        Quota::PackageBandwidthGb => Some(inc.package_bandwidth_gb.unwrap_or(0)),
        Quota::SharedStorageMb => Some(inc.shared_storage_mb.unwrap_or(0)),
        Quota::CodespacesComputeMinutes => Some(inc.codespaces_compute_minutes.unwrap_or(0)),
        Quota::CodespacesStorageGbHours => Some(inc.codespaces_storage_gb_hours.unwrap_or(0)),
        Quota::Seats => None,
    }
}

/// Which upgrade message the API shows for a denied gate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpgradeGate {
    /// Repo-level `protected_branches`/`wikis` (rulesets, branch protection,
    /// actions policies, wiki content).
    RepoProtectedBranches,
    /// Org-level `protected_branches, visibility: :private` (org rulesets/policies).
    OrgPrivateProtectedBranches,
    /// `enterprise_rulesets` (org+enterprise rules, enterprise policies).
    EnterpriseRulesets,
}

impl UpgradeGate {
    /// The check behind the gate. Repository gates use the repository's
    /// visibility (legacy default `visibility: self.visibility`).
    pub fn check(self, repo_visibility: Visibility) -> FeatureCheck {
        match self {
            Self::RepoProtectedBranches => FeatureCheck::repo(Feature::ProtectedBranches, repo_visibility),
            Self::OrgPrivateProtectedBranches => FeatureCheck {
                feature: Feature::ProtectedBranches,
                visibility: Some(Visibility::Private),
                for_repository: false,
            },
            Self::EnterpriseRulesets => FeatureCheck::account(Feature::EnterpriseRulesets),
        }
    }

    /// 403 message (see `messages`).
    pub fn message(self) -> &'static str {
        match self {
            Self::RepoProtectedBranches => messages::UPGRADE_TO_PRO_OR_PUBLIC,
            Self::OrgPrivateProtectedBranches => messages::UPGRADE_TO_TEAM,
            Self::EnterpriseRulesets => messages::UPGRADE_TO_ENTERPRISE,
        }
    }
}
