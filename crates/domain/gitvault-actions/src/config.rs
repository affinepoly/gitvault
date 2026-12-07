//! Actions configuration of organizations and repositories: the values an
//! owner stores, and how a repository's effective settings follow from its
//! own values and its organization's.
//!
//! Legacy keeps these as `Configurable` entries that cascade from the
//! enterprise to the organization to the repository (`config.set` /
//! `config.set!` with `final`, `packages/substrate/app/models/configuration.rb`)
//! plus one allowlist row per entity (`actions_allowlists`,
//! `packages/actions/app/models/actions_policy/`). Enterprise-level Actions
//! policies are not served by this build, so the cascade here has two
//! levels: an organization's values are the owner's values of its
//! repositories; a user-owned repository has no owner values.
//!
//! The rules ported, by legacy module:
//! - `Configurable::ActionsAccess` / `ActionsAllowedByOwner`: whether
//!   Actions runs, and which repositories an organization allows;
//! - `ActionsPolicy::AccessPolicyDependency`: the most restrictive allowlist
//!   wins, SHA pinning required anywhere is required everywhere below;
//! - `Configurable::DefaultWorkflowPermissions`: an organization's `read`
//!   and "cannot approve pull requests" are final;
//! - `Configurable::ForkPrWorkflowsPolicy`, `ActionsForkPrApprovals`,
//!   `ActionsPrivateForkPrApprovals`: fork pull request workflows;
//! - `Configurable::ActionsRepoSelfHostedRunners`: repository-level runners;
//! - `Configurable::ActionsRepositorySharePolicy`: workflow access to a
//!   private repository;
//! - `Configurable::ActionsRetentionLimit`: artifact and log retention.

use crate::error::ActionsError;
use crate::policy::{
    ActionPattern, ActionsAccess, AllowedActions, Allowlist, DefaultWorkflowPermissions, ForkPrApprovalPolicy, PolicySource,
    PrivateForkPrApprovalPolicy, WorkflowPermissionSettings,
};
use crate::storage::{effective_retention, max_allowed_retention, RetentionContext, RETENTION_MAX};

/// The fork pull request workflow policy of a private repository or an
/// organization: a set of bits (`Configurable::ForkPrWorkflowsPolicy`,
/// fork_pr_workflows_policy.rb:12-25).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ForkPrWorkflows(u8);

impl ForkPrWorkflows {
    /// `DISABLED`.
    pub const DISABLED: Self = Self(0b000);
    /// `RUN_WORKFLOWS`, the policy of every public repository.
    pub const RUN_WORKFLOWS: Self = Self(0b001);
    const WRITE_TOKENS: u8 = 0b010;
    const SEND_SECRETS: u8 = 0b100;
    /// `POLICIES`: the valid combinations.
    const POLICIES: [u8; 5] = [0b000, 0b001, 0b011, 0b101, 0b111];

    /// A stored policy.
    ///
    /// # Parameters:
    /// - `bits`: the stored integer.
    ///
    /// # Returns
    /// The policy, or `None` when the bits are not one of `POLICIES`.
    pub fn from_bits(bits: u8) -> Option<Self> {
        Self::POLICIES.contains(&bits).then_some(Self(bits))
    }

    /// The stored integer.
    ///
    /// # Returns
    /// The bits.
    pub fn bits(self) -> u8 {
        self.0
    }

    /// `can_run_fork_pr_workflows?`.
    ///
    /// # Returns
    /// Whether workflows run for fork pull requests.
    pub fn runs(self) -> bool {
        self.0 & 0b001 == 0b001
    }

    /// `can_run_fork_pr_workflows_with_write_tokens?`.
    ///
    /// # Returns
    /// Whether those workflows get write tokens.
    pub fn write_tokens(self) -> bool {
        self.0 & 0b011 == 0b011
    }

    /// `can_run_fork_pr_workflows_with_secrets?`.
    ///
    /// # Returns
    /// Whether those workflows get secrets and variables.
    pub fn secrets(self) -> bool {
        self.0 & 0b101 == 0b101
    }

    /// The bits both policies set.
    fn and(self, other: Self) -> Self {
        Self(self.0 & other.0)
    }
}

/// `PUT .../fork-pr-workflows-private-repos` (`map_fork_pr_workflows_params`,
/// actions_fork_pr_workflow_helper.rb:9-16). Absent values keep the current
/// setting.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ForkPrWorkflowsRequest {
    pub run_workflows: Option<bool>,
    pub write_tokens: Option<bool>,
    pub send_secrets: Option<bool>,
    pub require_approval: Option<bool>,
}

impl ForkPrWorkflowsRequest {
    /// `set_fork_pr_workflows_policy` (actions_fork_pr_workflow_helper.rb:18-70):
    /// the new bits and approval policy from the current ones.
    ///
    /// # Parameters:
    /// - `current`: the entity's current policy (absent: disabled).
    /// - `current_approvals`: the entity's current approval policy.
    ///
    /// # Returns
    /// The policy and approval policy to validate and store.
    pub fn apply(self, current: ForkPrWorkflows, current_approvals: PrivateForkPrApprovalPolicy) -> (ForkPrWorkflows, PrivateForkPrApprovalPolicy) {
        if self.run_workflows != Some(true) {
            return (ForkPrWorkflows::DISABLED, PrivateForkPrApprovalPolicy::None);
        }
        let mut bits = ForkPrWorkflows::RUN_WORKFLOWS.0;
        let keep = |requested: Option<bool>, bit: u8| requested.unwrap_or(current.0 & bit > 0);
        if keep(self.write_tokens, ForkPrWorkflows::WRITE_TOKENS) {
            bits |= ForkPrWorkflows::WRITE_TOKENS;
        }
        if keep(self.send_secrets, ForkPrWorkflows::SEND_SECRETS) {
            bits |= ForkPrWorkflows::SEND_SECRETS;
        }
        let approvals = match self.require_approval {
            None => current_approvals,
            Some(true) => PrivateForkPrApprovalPolicy::ReadOnlyUsers,
            Some(false) => PrivateForkPrApprovalPolicy::None,
        };
        (ForkPrWorkflows(bits), approvals)
    }
}

/// `Configurable::ActionsRepositorySharePolicy` (actions_repository_share_policy.rb:6-16):
/// which workflows outside a private repository may use its actions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SharePolicy {
    /// `NONE` (`none`), the default.
    #[default]
    None,
    /// `ACCESSIBLE_SAME_ORGANIZATION` (`organization`).
    Organization,
    /// `ACCESSIBLE_SAME_BUSINESS` (`enterprise`).
    Enterprise,
    /// `ACCESSIBLE_SAME_USER` (`user`).
    User,
}

impl SharePolicy {
    /// The API value (repository_actions_permissions.rb:18-22).
    ///
    /// # Returns
    /// `none`, `organization`, `enterprise` or `user`.
    pub fn as_api(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Organization => "organization",
            Self::Enterprise => "enterprise",
            Self::User => "user",
        }
    }

    /// Parses the API value.
    ///
    /// # Parameters:
    /// - `s`: the request's `access_level`.
    ///
    /// # Returns
    /// The policy, or `None` for an unknown value.
    pub fn from_api(s: &str) -> Option<Self> {
        [Self::None, Self::Organization, Self::Enterprise, Self::User].into_iter().find(|p| p.as_api() == s)
    }

    /// The options a repository may choose (`ENTERPRISE_ORG_OPTIONS`,
    /// `NON_ENTERPRISE_ORG_OPTIONS`, `OUTSIDE_ORG_OPTIONS`) and the legacy
    /// message when the choice is not one of them
    /// (repository_actions_permissions.rb:225-231).
    ///
    /// # Parameters:
    /// - `owner_is_org`: the repository belongs to an organization.
    /// - `in_enterprise`: that organization belongs to an enterprise.
    ///
    /// # Returns
    /// The allowed options and the refusal message.
    pub fn options(owner_is_org: bool, in_enterprise: bool) -> (&'static [SharePolicy], &'static str) {
        if owner_is_org && in_enterprise {
            (
                &[Self::None, Self::Organization, Self::Enterprise],
                "Only 'none', 'organization', and 'enterprise' access levels are allowed for this repository.",
            )
        } else if owner_is_org {
            (&[Self::None, Self::Organization], "Only 'none' and 'organization' access levels are allowed for this repository.")
        } else {
            (&[Self::None, Self::User], "Only 'none' and 'user' access levels are allowed for this repository.")
        }
    }
}

/// An organization's stored Actions values. `Default` is an organization
/// that never changed anything.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OrgActionsConfig {
    /// `actions_access`: which repositories may run Actions.
    pub access: ActionsAccess,
    /// The organization's allowlist row, if it has one.
    pub allowlist: Option<Allowlist>,
    /// `actions_default_workflow_permissions` is `read` (set final).
    pub workflow_permissions_read: bool,
    /// `actions_workflow_permission_pr_approval_counts` is disabled (final).
    pub pr_approval_disabled: bool,
    /// `actions_fork_pr_approvals`, if set.
    pub fork_pr_approval: Option<ForkPrApprovalPolicy>,
    /// `fork_pull_request_workflows`, if set.
    pub fork_pr_workflows: Option<ForkPrWorkflows>,
    /// `actions_private_fork_pr_approvals`, if set.
    pub private_fork_pr_approvals: Option<PrivateForkPrApprovalPolicy>,
    /// `repo_self_hosted_runners_enabled`.
    pub self_hosted_runners: ActionsAccess,
    /// `actions_retention_limit`, if set.
    pub retention_days: Option<u32>,
    /// The OIDC subject claim template (`OrganizationOIDCSubClaimTemplate`),
    /// if one was saved.
    pub oidc_sub_template: Option<Vec<String>>,
}

/// A repository's stored OIDC subject customization
/// (`RepositoryActionsOIDCConfig`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RepoOidcConfig {
    /// `use_default` as last saved; `None` when never saved.
    pub use_default: Option<bool>,
    /// The repository's own claim keys (empty: none).
    pub include_claim_keys: Vec<String>,
}

/// A repository's stored Actions values. `Default` is a repository that
/// never changed anything.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RepoActionsConfig {
    /// The repository's own `actions_access` (`true`: all, `false`: none).
    pub enabled: Option<bool>,
    /// `actions_allowed_by_owner`, set by the organization.
    pub allowed_by_owner: Option<bool>,
    /// The repository's allowlist row, if it has one.
    pub allowlist: Option<Allowlist>,
    /// `actions_default_workflow_permissions` is `read`.
    pub workflow_permissions_read: bool,
    /// `actions_workflow_permission_pr_approval_counts` is disabled.
    pub pr_approval_disabled: bool,
    /// `actions_fork_pr_approvals`, if set.
    pub fork_pr_approval: Option<ForkPrApprovalPolicy>,
    /// `fork_pull_request_workflows`, if set.
    pub fork_pr_workflows: Option<ForkPrWorkflows>,
    /// `actions_private_fork_pr_approvals`, if set.
    pub private_fork_pr_approvals: Option<PrivateForkPrApprovalPolicy>,
    /// `repo_self_hosted_runners_allowed_by_owner`, set by the organization.
    pub runners_allowed_by_owner: Option<bool>,
    /// `actions_internal_repository_share_policy`, if set.
    pub share_policy: Option<SharePolicy>,
    /// `actions_retention_limit`, if set.
    pub retention_days: Option<u32>,
    /// The OIDC subject customization.
    pub oidc: RepoOidcConfig,
}

/// Allowlist comparisons (`Allowlist.to_rank`, allowlist.rb:37-41).
struct Ranking;

impl Ranking {
    /// The rank of an allowlist: all allowed 0, selected 1, local only 2.
    fn rank(a: Option<&Allowlist>) -> u8 {
        AllowedActions::rank(Allowlist::policy(a))
    }

    /// `max_by` over the candidates in order: the first of the highest rank.
    fn most_restrictive<'a>(candidates: &[Option<&'a Allowlist>]) -> Option<&'a Allowlist> {
        let mut best: Option<&Allowlist> = None;
        for c in candidates.iter().flatten() {
            if best.is_none() || Self::rank(Some(c)) > Self::rank(best) {
                best = Some(c);
            }
        }
        best
    }

    /// An allowlist that restricts something (`allowlist = nil if
    /// allowlist&.all_allowed?`).
    fn restrictive(a: Option<&Allowlist>) -> Option<&Allowlist> {
        a.filter(|a| !a.all_allowed)
    }
}

/// An organization's effective Actions settings.
#[derive(Clone, Copy, Debug)]
pub struct OrgSettings<'a> {
    config: &'a OrgActionsConfig,
}

impl<'a> OrgSettings<'a> {
    /// The view of a stored configuration.
    ///
    /// # Parameters:
    /// - `config`: the organization's values.
    ///
    /// # Returns
    /// The view.
    pub fn new(config: &'a OrgActionsConfig) -> Self {
        Self { config }
    }

    /// `actions_access`.
    ///
    /// # Returns
    /// Which repositories may run Actions.
    pub fn access(&self) -> ActionsAccess {
        self.config.access
    }

    /// `actions_disabled?`.
    ///
    /// # Returns
    /// Whether no repository may run Actions.
    pub fn disabled(&self) -> bool {
        self.access() == ActionsAccess::None
    }

    fn list(&self) -> Option<&'a Allowlist> {
        if self.disabled() {
            None
        } else {
            self.config.allowlist.as_ref()
        }
    }

    /// The allowed actions policy (`allows_all_actions?`,
    /// `allows_specified_actions?`, else local only).
    ///
    /// # Returns
    /// The policy; `All` when Actions is disabled (callers check first).
    pub fn allowed_actions(&self) -> AllowedActions {
        Allowlist::policy(self.list())
    }

    /// `allows_gitvault_owned_actions?`.
    ///
    /// # Returns
    /// Whether GitVault-owned actions are allowed.
    pub fn gitvault_owned_allowed(&self) -> bool {
        self.list().is_some_and(|l| l.gitvault_owned_allowed)
    }

    /// `allows_verified_actions?`.
    ///
    /// # Returns
    /// Whether verified creators' actions are allowed.
    pub fn verified_allowed(&self) -> bool {
        self.list().is_some_and(|l| l.verified_allowed)
    }

    /// The allowlist patterns, when `allows_specific_actions_patterns?`.
    ///
    /// # Returns
    /// The patterns in insertion order.
    pub fn patterns(&self) -> Vec<String> {
        self.list().map(|l| l.patterns.iter().map(|p| p.value().to_owned()).collect()).unwrap_or_default()
    }

    /// `requires_sha_pinning?`.
    ///
    /// # Returns
    /// Whether actions must be pinned to a full commit SHA.
    pub fn sha_pinning_required(&self) -> bool {
        self.list().is_some_and(|l| l.sha_pinning_required)
    }

    /// The default `GITVAULT_TOKEN` permissions and the pull request
    /// approval switch; nothing is inherited at this level.
    ///
    /// # Returns
    /// The settings.
    pub fn workflow_permissions(&self) -> WorkflowPermissionSettings {
        WorkflowPermissionSettings {
            default_permissions: if self.config.workflow_permissions_read {
                DefaultWorkflowPermissions::Read
            } else {
                DefaultWorkflowPermissions::Write
            },
            permissions_inherited_from: None,
            can_approve_pull_request_reviews: !self.config.pr_approval_disabled,
            can_approve_inherited_from: None,
        }
    }

    /// `actions_fork_pr_approvals_policy`.
    ///
    /// # Returns
    /// The stored policy or the default.
    pub fn fork_pr_approval(&self) -> ForkPrApprovalPolicy {
        self.config.fork_pr_approval.unwrap_or(ForkPrApprovalPolicy::DEFAULT)
    }

    /// `fork_pr_workflows_policy` (an organization has no owner policy).
    ///
    /// # Returns
    /// The stored policy, or disabled.
    pub fn fork_pr_workflows(&self) -> ForkPrWorkflows {
        self.config.fork_pr_workflows.unwrap_or_default()
    }

    /// `actions_private_fork_pr_approvals_policy`.
    ///
    /// # Returns
    /// The stored policy, or `NONE`.
    pub fn private_fork_pr_approvals(&self) -> PrivateForkPrApprovalPolicy {
        self.config.private_fork_pr_approvals.unwrap_or(PrivateForkPrApprovalPolicy::None)
    }

    /// `repo_self_hosted_runners_access`.
    ///
    /// # Returns
    /// Which repositories may use repository-level self-hosted runners.
    pub fn self_hosted_runners(&self) -> ActionsAccess {
        self.config.self_hosted_runners
    }

    fn retention_ctx(&self) -> RetentionContext {
        RetentionContext { is_repository: false, repository_public: false, enterprise: false, owner_limit: None }
    }

    /// `actions_retention_limit`.
    ///
    /// # Returns
    /// The effective retention in days.
    pub fn retention_days(&self) -> u32 {
        effective_retention(self.config.retention_days, self.retention_ctx())
    }

    /// `max_allowed_actions_retention_limit`.
    ///
    /// # Returns
    /// The largest retention the organization may set.
    pub fn max_retention_days(&self) -> u32 {
        max_allowed_retention(self.retention_ctx())
    }
}

/// What a repository is, for its effective settings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RepoKind {
    /// `repo.public?`.
    pub public: bool,
    /// The repository belongs to an organization.
    pub owner_is_org: bool,
    /// That organization belongs to an enterprise.
    pub in_enterprise: bool,
}

/// A repository's effective Actions settings: its own values under its
/// organization's.
#[derive(Clone, Copy, Debug)]
pub struct RepoSettings<'a> {
    config: &'a RepoActionsConfig,
    owner: Option<&'a OrgActionsConfig>,
    kind: RepoKind,
}

impl<'a> RepoSettings<'a> {
    /// The view of a repository's values.
    ///
    /// # Parameters:
    /// - `config`: the repository's values.
    /// - `owner`: its organization's values (`None` for a user-owned
    ///   repository).
    /// - `kind`: visibility and ownership.
    ///
    /// # Returns
    /// The view.
    pub fn new(config: &'a RepoActionsConfig, owner: Option<&'a OrgActionsConfig>, kind: RepoKind) -> Self {
        Self { config, owner, kind }
    }

    /// `actions_disabled_by_owner?` (actions_access.rb:58-70): the
    /// organization disables Actions, or allows only selected repositories
    /// and this is not one of them.
    ///
    /// # Returns
    /// Whether the organization keeps Actions off here.
    pub fn disabled_by_owner(&self) -> bool {
        self.owner.is_some_and(|o| match o.access {
            ActionsAccess::None => true,
            ActionsAccess::Selected => self.config.allowed_by_owner != Some(true),
            ActionsAccess::All => false,
        })
    }

    /// `actions_disabled?`: by the organization, or by the repository's own
    /// value.
    ///
    /// # Returns
    /// Whether Actions is off for the repository.
    pub fn disabled(&self) -> bool {
        self.disabled_by_owner() || self.config.enabled == Some(false)
    }

    fn owner_list(&self) -> Option<&'a Allowlist> {
        self.owner.and_then(|o| o.allowlist.as_ref())
    }

    fn own_list(&self) -> Option<&'a Allowlist> {
        self.config.allowlist.as_ref()
    }

    /// `higvest_level_allowlist`: the organization's restrictive list, else
    /// the repository's.
    fn highest_list(&self) -> Option<&'a Allowlist> {
        Ranking::restrictive(self.owner_list()).or(Ranking::restrictive(self.own_list()))
    }

    /// `most_restrictive_allowlist`.
    fn effective_list(&self) -> Option<&'a Allowlist> {
        if self.disabled() {
            return None;
        }
        Ranking::most_restrictive(&[self.highest_list(), self.owner_list(), self.own_list().or(self.owner_list())])
    }

    /// The allowed actions policy.
    ///
    /// # Returns
    /// `All`, `Selected` or `LocalOnly`.
    pub fn allowed_actions(&self) -> AllowedActions {
        Allowlist::policy(self.effective_list())
    }

    /// `allows_gitvault_owned_actions?`.
    ///
    /// # Returns
    /// Whether GitVault-owned actions are allowed.
    pub fn gitvault_owned_allowed(&self) -> bool {
        self.effective_list().is_some_and(|l| l.gitvault_owned_allowed)
    }

    /// `allows_verified_actions?`.
    ///
    /// # Returns
    /// Whether verified creators' actions are allowed.
    pub fn verified_allowed(&self) -> bool {
        self.effective_list().is_some_and(|l| l.verified_allowed)
    }

    /// `resolved_allowlist_patterns` (repository_actions_permissions.rb:531-533):
    /// the highest-level list's patterns.
    ///
    /// # Returns
    /// The patterns in insertion order.
    pub fn patterns(&self) -> Vec<String> {
        self.highest_list().map(|l| l.patterns.iter().map(|p| p.value().to_owned()).collect()).unwrap_or_default()
    }

    /// `requires_sha_pinning?`: either level requires it.
    ///
    /// # Returns
    /// Whether actions must be pinned.
    pub fn sha_pinning_required(&self) -> bool {
        self.owner_list().is_some_and(|l| l.sha_pinning_required) || self.own_list().is_some_and(|l| l.sha_pinning_required)
    }

    /// `owner_requires_sha_pinning?`.
    ///
    /// # Returns
    /// Whether the organization requires pinning.
    pub fn owner_requires_sha_pinning(&self) -> bool {
        self.owner_list().is_some_and(|l| l.sha_pinning_required)
    }

    /// `owner_actions_permissions` (repository_actions_permissions.rb:536-542).
    ///
    /// # Returns
    /// The organization's allowed actions policy (`All` for a user-owned
    /// repository).
    pub fn owner_allowed_actions(&self) -> AllowedActions {
        Allowlist::policy(self.owner_list())
    }

    /// `owner_restricts_allowed_actions?`.
    ///
    /// # Returns
    /// Whether the organization limits the allowed actions.
    pub fn owner_restricts_allowed_actions(&self) -> bool {
        Ranking::restrictive(self.owner_list()).is_some()
    }

    /// The default `GITVAULT_TOKEN` permissions: an organization's `read`
    /// and "cannot approve" are final.
    ///
    /// # Returns
    /// The settings, with where a locked value comes from.
    pub fn workflow_permissions(&self) -> WorkflowPermissionSettings {
        let owner_read = self.owner.is_some_and(|o| o.workflow_permissions_read);
        let owner_no_approval = self.owner.is_some_and(|o| o.pr_approval_disabled);
        WorkflowPermissionSettings {
            default_permissions: if owner_read || self.config.workflow_permissions_read {
                DefaultWorkflowPermissions::Read
            } else {
                DefaultWorkflowPermissions::Write
            },
            permissions_inherited_from: owner_read.then_some(PolicySource::Organization),
            can_approve_pull_request_reviews: !(owner_no_approval || self.config.pr_approval_disabled),
            can_approve_inherited_from: owner_no_approval.then_some(PolicySource::Organization),
        }
    }

    /// `actions_fork_pr_approvals_policy`: the repository's value, else the
    /// organization's, else the default.
    ///
    /// # Returns
    /// The policy.
    pub fn fork_pr_approval(&self) -> ForkPrApprovalPolicy {
        self.config
            .fork_pr_approval
            .or(self.owner.and_then(|o| o.fork_pr_approval))
            .unwrap_or(ForkPrApprovalPolicy::DEFAULT)
    }

    /// The organization's fork pull request workflow policy
    /// (`configuration_owner_policy`).
    fn owner_fork_pr_workflows(&self) -> Option<ForkPrWorkflows> {
        self.owner.map(|o| OrgSettings::new(o).fork_pr_workflows())
    }

    /// `fork_pr_workflows_policy` (fork_pr_workflows_policy.rb:118-128).
    ///
    /// # Returns
    /// `RUN_WORKFLOWS` on a public repository; else the repository's (or
    /// inherited) value within the organization's.
    pub fn fork_pr_workflows(&self) -> ForkPrWorkflows {
        if self.kind.public {
            return ForkPrWorkflows::RUN_WORKFLOWS;
        }
        let own = self.config.fork_pr_workflows.or(self.owner.and_then(|o| o.fork_pr_workflows)).unwrap_or_default();
        match self.owner_fork_pr_workflows() {
            Some(owner) => owner.and(own),
            None => own,
        }
    }

    /// The organization's private fork approval policy.
    fn owner_private_approvals(&self) -> PrivateForkPrApprovalPolicy {
        self.owner.map(|o| OrgSettings::new(o).private_fork_pr_approvals()).unwrap_or(PrivateForkPrApprovalPolicy::None)
    }

    /// `actions_private_fork_pr_approvals_policy`.
    ///
    /// # Returns
    /// The policy: the organization's `READ_ONLY_USERS` wins.
    pub fn private_fork_pr_approvals(&self) -> PrivateForkPrApprovalPolicy {
        if self.owner_private_approvals() == PrivateForkPrApprovalPolicy::ReadOnlyUsers {
            return PrivateForkPrApprovalPolicy::ReadOnlyUsers;
        }
        self.config
            .private_fork_pr_approvals
            .or(self.owner.and_then(|o| o.private_fork_pr_approvals))
            .unwrap_or(PrivateForkPrApprovalPolicy::None)
    }

    /// Validates a new fork pull request workflow policy and approval
    /// policy (`validate_policy!`, fork_pr_workflows_policy.rb:136-152;
    /// `validate_actions_private_fork_pr_approvals_policy!`,
    /// actions_private_fork_pr_approvals.rb:58-72).
    ///
    /// # Parameters:
    /// - `policy`: the new bits.
    /// - `approvals`: the new approval policy.
    ///
    /// # Errors
    /// `Invalid` with the legacy message.
    pub fn validate_fork_pr_workflows(&self, policy: ForkPrWorkflows, approvals: PrivateForkPrApprovalPolicy) -> Result<(), ActionsError> {
        if self.kind.public {
            return Err(ActionsError::invalid("Fork PR workflow policy not configurable"));
        }
        if let Some(owner) = self.owner_fork_pr_workflows() {
            if owner.0 | policy.0 != owner.0 {
                return Err(ActionsError::invalid("Policy is forbidden by entity owner"));
            }
        }
        PrivateForkPrApprovalPolicy::validate_set(approvals.stored(), false, self.owner_private_approvals()).map(|_| ())
    }

    /// `repo_self_hosted_runners_disabled_by_owner?`.
    ///
    /// # Returns
    /// Whether the organization keeps repository-level runners off here.
    pub fn runners_disabled_by_owner(&self) -> bool {
        self.owner.is_some_and(|o| match o.self_hosted_runners {
            ActionsAccess::None => true,
            ActionsAccess::Selected => self.config.runners_allowed_by_owner != Some(true),
            ActionsAccess::All => false,
        })
    }

    /// `is_actions_repository_sharing_applicable?`: private repositories.
    ///
    /// # Returns
    /// Whether the access policy applies.
    pub fn sharing_applicable(&self) -> bool {
        !self.kind.public
    }

    /// `actions_repository_share_policy`: the stored value when it is one
    /// of the repository's options, else `none`.
    ///
    /// # Returns
    /// The policy.
    pub fn share_policy(&self) -> SharePolicy {
        let (options, _) = SharePolicy::options(self.kind.owner_is_org, self.kind.in_enterprise);
        self.config.share_policy.filter(|p| options.contains(p)).unwrap_or_default()
    }

    fn retention_ctx(&self) -> RetentionContext {
        RetentionContext {
            is_repository: true,
            repository_public: self.kind.public,
            enterprise: false,
            owner_limit: Some(self.owner.map(|o| OrgSettings::new(o).retention_days()).unwrap_or(RETENTION_MAX)),
        }
    }

    /// `actions_retention_limit`: the repository's value, else the
    /// organization's, within the maximum.
    ///
    /// # Returns
    /// The effective retention in days.
    pub fn retention_days(&self) -> u32 {
        effective_retention(self.config.retention_days.or(self.owner.and_then(|o| o.retention_days)), self.retention_ctx())
    }

    /// `max_allowed_actions_retention_limit`: the organization's effective
    /// retention and the public repository maximum bound it.
    ///
    /// # Returns
    /// The largest retention the repository may set.
    pub fn max_retention_days(&self) -> u32 {
        max_allowed_retention(self.retention_ctx())
    }
}

/// Changes to an entity's allowlist row (`Actions::AllowedTypesUpdater`,
/// `enable_specified_actions_only`).
pub struct AllowedTypes;

impl AllowedTypes {
    /// `AllowedTypesUpdater.perform`: `all` allows everything (the row
    /// stays only to carry SHA pinning), `local_only` clears every
    /// allowance, `selected` allows GitVault-owned actions and keeps the
    /// rest; no policy only changes SHA pinning.
    ///
    /// # Parameters:
    /// - `list`: the current row.
    /// - `policy`: the requested policy.
    /// - `sha_pinning`: the requested SHA pinning, if any.
    ///
    /// # Returns
    /// The new row.
    pub fn apply(list: Option<Allowlist>, policy: Option<AllowedActions>, sha_pinning: Option<bool>) -> Option<Allowlist> {
        let current = list.unwrap_or(Allowlist { all_allowed: true, ..Allowlist::default() });
        let sha = sha_pinning.unwrap_or(current.sha_pinning_required);
        let next = match policy {
            None => Allowlist { sha_pinning_required: sha, ..current },
            Some(AllowedActions::All) => Allowlist { all_allowed: true, sha_pinning_required: sha, ..Allowlist::default() },
            Some(AllowedActions::LocalOnly) => Allowlist { all_allowed: false, sha_pinning_required: sha, ..Allowlist::default() },
            Some(AllowedActions::Selected) => {
                Allowlist { all_allowed: false, gitvault_owned_allowed: true, sha_pinning_required: sha, ..current }
            }
        };
        (!(next.all_allowed && !next.sha_pinning_required)).then_some(next)
    }

    /// `update_or_create_with_patterns` and
    /// `enable_specified_actions_only`.
    ///
    /// # Parameters:
    /// - `list`: the current row.
    /// - `gitvault_owned`: allow GitVault-owned actions.
    /// - `verified`: allow verified creators' actions.
    /// - `patterns`: new patterns, when given.
    ///
    /// # Returns
    /// The new row.
    pub fn specify(list: Option<Allowlist>, gitvault_owned: bool, verified: bool, patterns: Option<Vec<ActionPattern>>) -> Allowlist {
        let current = list.unwrap_or_default();
        Allowlist {
            all_allowed: false,
            gitvault_owned_allowed: gitvault_owned,
            verified_allowed: verified,
            sha_pinning_required: current.sha_pinning_required,
            patterns: patterns.unwrap_or(current.patterns),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;


    #[test]
    fn allowed_types_updates() {
        let sel = AllowedTypes::apply(None, Some(AllowedActions::Selected), None).unwrap();
        assert!(sel.gitvault_owned_allowed && !sel.all_allowed);
        assert_eq!(AllowedTypes::apply(Some(sel.clone()), Some(AllowedActions::All), None), None);
        let pinned = AllowedTypes::apply(Some(sel), Some(AllowedActions::All), Some(true)).unwrap();
        assert!(pinned.all_allowed && pinned.sha_pinning_required);
        let local = AllowedTypes::apply(Some(pinned), Some(AllowedActions::LocalOnly), None).unwrap();
        assert_eq!(Allowlist::policy(Some(&local)), AllowedActions::LocalOnly);
        assert!(local.sha_pinning_required);
        let spec = AllowedTypes::specify(Some(local), false, true, Some(vec![ActionPattern::new("octo/*").unwrap()]));
        assert_eq!(Allowlist::policy(Some(&spec)), AllowedActions::Selected);
    }

    fn list(all: bool, owned: bool, patterns: &[&str], sha: bool) -> Allowlist {
        Allowlist {
            all_allowed: all,
            gitvault_owned_allowed: owned,
            verified_allowed: false,
            sha_pinning_required: sha,
            patterns: patterns.iter().map(|p| ActionPattern::new(p).unwrap()).collect(),
        }
    }

    const PRIVATE_ORG_REPO: RepoKind = RepoKind { public: false, owner_is_org: true, in_enterprise: false };

    #[test]
    fn organization_access_cascades() {
        let repo = RepoActionsConfig::default();
        let mut org = OrgActionsConfig::default();
        assert!(!RepoSettings::new(&repo, Some(&org), PRIVATE_ORG_REPO).disabled());
        org.access = ActionsAccess::Selected;
        assert!(RepoSettings::new(&repo, Some(&org), PRIVATE_ORG_REPO).disabled_by_owner());
        let allowed = RepoActionsConfig { allowed_by_owner: Some(true), ..Default::default() };
        assert!(!RepoSettings::new(&allowed, Some(&org), PRIVATE_ORG_REPO).disabled());
        org.access = ActionsAccess::None;
        assert!(RepoSettings::new(&allowed, Some(&org), PRIVATE_ORG_REPO).disabled());
        let off = RepoActionsConfig { enabled: Some(false), ..Default::default() };
        assert!(RepoSettings::new(&off, None, RepoKind::default()).disabled());
    }

    #[test]
    fn the_most_restrictive_allowlist_wins() {
        let org = OrgActionsConfig { allowlist: Some(list(false, true, &["octo/*"], false)), ..Default::default() };
        let repo = RepoActionsConfig { allowlist: Some(list(false, false, &[], true)), ..Default::default() };
        let s = RepoSettings::new(&repo, Some(&org), PRIVATE_ORG_REPO);
        // The repository's local-only list is stricter than the org's selection.
        assert_eq!(s.allowed_actions(), AllowedActions::LocalOnly);
        assert_eq!(s.patterns(), ["octo/*"]);
        assert!(s.sha_pinning_required());
        assert!(!s.owner_requires_sha_pinning());
        assert!(s.owner_restricts_allowed_actions());
        assert_eq!(s.owner_allowed_actions(), AllowedActions::Selected);
        let free = RepoActionsConfig::default();
        let s = RepoSettings::new(&free, Some(&org), PRIVATE_ORG_REPO);
        assert_eq!(s.allowed_actions(), AllowedActions::Selected);
        assert!(s.gitvault_owned_allowed());
        let s = RepoSettings::new(&free, None, RepoKind::default());
        assert_eq!(s.allowed_actions(), AllowedActions::All);
    }

    #[test]
    fn organization_read_permissions_are_final() {
        let org = OrgActionsConfig { workflow_permissions_read: true, pr_approval_disabled: true, ..Default::default() };
        let repo = RepoActionsConfig::default();
        let w = RepoSettings::new(&repo, Some(&org), PRIVATE_ORG_REPO).workflow_permissions();
        assert_eq!(w.default_permissions, DefaultWorkflowPermissions::Read);
        assert_eq!(w.permissions_inherited_from, Some(PolicySource::Organization));
        assert!(!w.can_approve_pull_request_reviews);
        let w = RepoSettings::new(&repo, None, RepoKind::default()).workflow_permissions();
        assert_eq!((w.default_permissions, w.can_approve_pull_request_reviews), (DefaultWorkflowPermissions::Write, true));
    }

    #[test]
    fn fork_pr_workflows_stay_within_the_organization() {
        let org = OrgActionsConfig { fork_pr_workflows: ForkPrWorkflows::from_bits(0b011), ..Default::default() };
        let repo = RepoActionsConfig { fork_pr_workflows: ForkPrWorkflows::from_bits(0b111), ..Default::default() };
        let s = RepoSettings::new(&repo, Some(&org), PRIVATE_ORG_REPO);
        assert_eq!(s.fork_pr_workflows().bits(), 0b011);
        let req = ForkPrWorkflowsRequest { run_workflows: Some(true), send_secrets: Some(true), ..Default::default() };
        let (p, a) = req.apply(s.fork_pr_workflows(), s.private_fork_pr_approvals());
        assert_eq!((p.bits(), a), (0b111, PrivateForkPrApprovalPolicy::None));
        assert_eq!(s.validate_fork_pr_workflows(p, a).unwrap_err().message(), "Policy is forbidden by entity owner");
        let public = RepoKind { public: true, ..PRIVATE_ORG_REPO };
        assert_eq!(RepoSettings::new(&repo, Some(&org), public).fork_pr_workflows(), ForkPrWorkflows::RUN_WORKFLOWS);
        let off = ForkPrWorkflowsRequest { run_workflows: Some(false), require_approval: Some(true), ..Default::default() };
        assert_eq!(off.apply(p, PrivateForkPrApprovalPolicy::ReadOnlyUsers), (ForkPrWorkflows::DISABLED, PrivateForkPrApprovalPolicy::None));
        assert_eq!(ForkPrWorkflows::from_bits(0b110), None);
    }

    #[test]
    fn retention_follows_the_organization() {
        let org = OrgActionsConfig { retention_days: Some(30), ..Default::default() };
        let repo = RepoActionsConfig::default();
        let s = RepoSettings::new(&repo, Some(&org), PRIVATE_ORG_REPO);
        assert_eq!((s.retention_days(), s.max_retention_days()), (30, 30));
        let s = RepoSettings::new(&repo, None, RepoKind { public: true, ..Default::default() });
        assert_eq!((s.retention_days(), s.max_retention_days()), (90, 90));
        let s = RepoSettings::new(&repo, None, RepoKind::default());
        assert_eq!((s.retention_days(), s.max_retention_days()), (90, 400));
        // An organization with no setting caps its repositories at the default.
        let plain = OrgActionsConfig::default();
        assert_eq!(RepoSettings::new(&repo, Some(&plain), PRIVATE_ORG_REPO).max_retention_days(), 90);
    }

    #[test]
    fn runners_and_sharing() {
        let org = OrgActionsConfig { self_hosted_runners: ActionsAccess::Selected, ..Default::default() };
        let repo = RepoActionsConfig { share_policy: Some(SharePolicy::User), ..Default::default() };
        let s = RepoSettings::new(&repo, Some(&org), PRIVATE_ORG_REPO);
        assert!(s.runners_disabled_by_owner());
        // `user` is not an option for an organization repository.
        assert_eq!(s.share_policy(), SharePolicy::None);
        assert_eq!(RepoSettings::new(&repo, None, RepoKind::default()).share_policy(), SharePolicy::User);
    }
}
