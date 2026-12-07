//! Actions policies: GITVAULT_TOKEN default permissions, allowed actions, and
//! fork pull request approval requirements.
//!
//! Legacy stores these as `Configurable` keys that cascade enterprise ->
//! organization -> repository (`lib/configurable/default_workflow_permissions.rb`,
//! `actions_fork_pr_approvals.rb`, `actions_private_fork_pr_approvals.rb`,
//! `actions_access.rb`) plus the allowlist table
//! (`packages/actions/app/models/actions_policy/allowlist.rb`). Whether a given
//! fork PR run actually needs approval (first-time contributor checks) is
//! decided by Launch when it creates the run; Rails owns the policy values.

use crate::error::ActionsError;

// ---- GITVAULT_TOKEN default permissions ---------------------------------------------------

/// `default_workflow_permissions` (app/api/repository_actions_permissions.rb:309-313).
/// Only `read` is stored; `write` is the absence of the key
/// (default_workflow_permissions.rb:34-43).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DefaultWorkflowPermissions {
    Read,
    Write,
}

impl DefaultWorkflowPermissions {
    /// Reads the stored value: anything but `"read"` is `write`.
    pub fn from_stored(v: Option<&str>) -> Self {
        if v == Some("read") {
            Self::Read
        } else {
            Self::Write
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Write => "write",
        }
    }

    /// The value to store (`None` deletes the key), or the legacy error
    /// (`set_default_workflow_permissions`, default_workflow_permissions.rb:34-43).
    pub fn parse_for_store(v: &str) -> Result<Option<&'static str>, ActionsError> {
        match v {
            "write" => Ok(None),
            "read" => Ok(Some("read")),
            other => Err(ActionsError::invalid(format!("Invalid permission value: {other}"))),
        }
    }
}

/// Which level set a cascading value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PolicySource {
    Organization,
    Enterprise,
}

impl PolicySource {
    fn as_str(self) -> &'static str {
        match self {
            Self::Organization => "organization",
            Self::Enterprise => "enterprise",
        }
    }
}

/// The repository's view of the cascading workflow permission settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorkflowPermissionSettings {
    pub default_permissions: DefaultWorkflowPermissions,
    /// Set when the `read` value is inherited from an owner (then `write` is locked).
    pub permissions_inherited_from: Option<PolicySource>,
    /// `actions_workflow_permission_can_approve_pr?`: true unless the key exists
    /// (default_workflow_permissions.rb:47-49).
    pub can_approve_pull_request_reviews: bool,
    /// Set when the PR-approval restriction is inherited (final) from an owner.
    pub can_approve_inherited_from: Option<PolicySource>,
}

/// `PUT .../permissions/workflow` checks (repository_actions_permissions.rb:338-346).
pub fn check_workflow_permissions_update(
    current: &WorkflowPermissionSettings,
    default_permissions: Option<&str>,
    can_approve_pull_request_reviews: Option<bool>,
) -> Result<(), ActionsError> {
    if let (Some(src), Some("write")) = (current.permissions_inherited_from, default_permissions) {
        return Err(ActionsError::conflict(format!("Write permissions for workflows are disabled by the {}", src.as_str())));
    }
    if let (Some(src), Some(true)) = (current.can_approve_inherited_from, can_approve_pull_request_reviews) {
        return Err(ActionsError::conflict(format!(
            "The {} does not allow GitVault Actions to create or approve pull requests",
            src.as_str()
        )));
    }
    if let Some(v) = default_permissions {
        DefaultWorkflowPermissions::parse_for_store(v)?;
    }
    Ok(())
}

// ---- Enabling Actions and allowed actions -------------------------------------------------

/// `Configurable::ActionsAccess` values (actions_access.rb:8-10). `All` is
/// the default (`DEFAULT_VALUE`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ActionsAccess {
    #[default]
    All,
    Selected,
    None,
}

impl ActionsAccess {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Selected => "selected",
            Self::None => "none",
        }
    }

    /// The API value.
    ///
    /// # Parameters:
    /// - `s`: `all`, `selected` or `none`.
    ///
    /// # Returns
    /// The value, or `None` for anything else.
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "all" => Some(Self::All),
            "selected" => Some(Self::Selected),
            "none" => Some(Self::None),
            _ => None,
        }
    }
}

/// `AllowedTypesUpdater` policies (allowed_types_updater.rb:7-9).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AllowedActions {
    All,
    LocalOnly,
    Selected,
}

impl AllowedActions {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::LocalOnly => "local_only",
            Self::Selected => "selected",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "all" => Some(Self::All),
            "local_only" => Some(Self::LocalOnly),
            "selected" => Some(Self::Selected),
            _ => None,
        }
    }

    /// `Allowlist.to_rank` (allowlist.rb:37-41): higher is stricter.
    pub fn rank(self) -> u8 {
        match self {
            Self::All => 0,
            Self::Selected => 1,
            Self::LocalOnly => 2,
        }
    }
}

/// Owner-level facts for `check_actions_allowed_by_owner!`
/// (repository_actions_permissions.rb:544-553). All false for user-owned repos.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OwnerActionsState {
    pub disabled_for_repo_by_org: bool,
    pub org_disabled: bool,
    pub org_disabled_by_enterprise: bool,
    pub enterprise_disabled: bool,
}

/// `check_actions_allowed_by_owner!` (repository_actions_permissions.rb:544-553).
pub fn check_actions_allowed_by_owner(o: OwnerActionsState) -> Result<(), ActionsError> {
    let msg = if o.disabled_for_repo_by_org {
        "GitVault Actions is disabled on this repository by the organization"
    } else if o.org_disabled {
        "GitVault Actions is disabled in this organization"
    } else if o.org_disabled_by_enterprise {
        "GitVault Actions is disabled in this organization by the enterprise"
    } else if o.enterprise_disabled {
        "GitVault Actions is disabled in this enterprise"
    } else {
        return Ok(());
    };
    Err(ActionsError::conflict(msg))
}

/// `policy_text` (repository_actions_permissions.rb:569-571).
const POLICY_TEXT: &str = "actions and workflows";

/// `PUT /repositories/:id/actions/permissions` compatibility checks
/// (repository_actions_permissions.rb:77-95). `owner_allowed` is
/// `owner_actions_permissions` (`:536-542`, `All` for user-owned repos).
/// Returns the access policy to store (repositories are normalised to
/// all/none, `:97-100`).
pub fn check_repo_permissions_update(
    enabled: bool,
    allowed_actions: Option<AllowedActions>,
    sha_pinning_required: Option<bool>,
    owner_requires_sha_pinning: bool,
    owner_allowed: AllowedActions,
    owner_state: OwnerActionsState,
) -> Result<ActionsAccess, ActionsError> {
    if sha_pinning_required == Some(false) && owner_requires_sha_pinning {
        return Err(ActionsError::conflict(
            "'sha_pinning_required' cannot be disabled because it is enabled at the organization or enterprise level",
        ));
    }
    let policy_text = POLICY_TEXT;
    if !enabled {
        if allowed_actions.is_some() {
            return Err(ActionsError::conflict("You can't specify 'allowed_actions' unless enabled is true."));
        }
        return Ok(ActionsAccess::None);
    }
    check_actions_allowed_by_owner(owner_state)?;
    match owner_allowed {
        AllowedActions::LocalOnly if allowed_actions != Some(AllowedActions::LocalOnly) => {
            return Err(ActionsError::conflict(format!("Only 'local_only' {policy_text} are allowed in this organization.")));
        }
        AllowedActions::Selected if allowed_actions == Some(AllowedActions::All) => {
            return Err(ActionsError::conflict(format!(
                "Only 'selected' or 'local_only' {policy_text} are allowed in this organization."
            )));
        }
        _ => {}
    }
    Ok(ActionsAccess::All)
}

/// `MAXIMUM_PATTERNS` (allowlist.rb:22).
pub const MAXIMUM_PATTERNS: usize = 1_000;
/// `AllowedActionPattern` value length (allowed_action_pattern.rb:11).
pub const PATTERN_MAX_LENGTH: usize = 255;
/// `BLOCKED_PREFIX` (allowed_action_pattern.rb:16).
pub const BLOCKED_PREFIX: &str = "!";

/// One allowlist pattern (`ActionsPolicy::AllowedActionPattern`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActionPattern(String);

impl ActionPattern {
    /// Validates presence and length (allowed_action_pattern.rb:11), with the
    /// legacy per-pattern error text (allowlist.rb:191).
    pub fn new(value: &str) -> Result<Self, ActionsError> {
        if value.trim().is_empty() {
            return Err(ActionsError::invalid(format!("Specified actions {value} can't be blank")));
        }
        if value.chars().count() > PATTERN_MAX_LENGTH {
            return Err(ActionsError::invalid(format!(
                "Specified actions {value} is too long (maximum is {PATTERN_MAX_LENGTH} characters)"
            )));
        }
        Ok(Self(value.to_string()))
    }

    pub fn value(&self) -> &str {
        &self.0
    }

    pub fn blocked(&self) -> bool {
        self.0.starts_with(BLOCKED_PREFIX)
    }

    /// `regex` (allowed_action_pattern.rb:25-34): case-insensitive exact match
    /// with `*` as `.*`, anchored, blocked prefix stripped.
    pub fn matches(&self, action: &str) -> bool {
        let pat = self.0.strip_prefix(BLOCKED_PREFIX).unwrap_or(&self.0).to_lowercase();
        glob(pat.as_bytes(), action.to_lowercase().as_bytes())
    }
}

fn glob(p: &[u8], s: &[u8]) -> bool {
    let (mut pi, mut si, mut star, mut mark) = (0, 0, None, 0);
    while si < s.len() {
        if pi < p.len() && p[pi] == b'*' {
            star = Some(pi);
            mark = si;
            pi += 1;
        } else if pi < p.len() && p[pi] == s[si] {
            pi += 1;
            si += 1;
        } else if let Some(st) = star {
            pi = st + 1;
            mark += 1;
            si = mark;
        } else {
            return false;
        }
    }
    p[pi..].iter().all(|&c| c == b'*')
}

/// `Allowlist.update_or_create_with_patterns` (allowlist.rb:43-64): dedupe,
/// then the count limit, then per-pattern validation.
pub fn validate_patterns(patterns: &[String], validate_length_first: bool) -> Result<Vec<ActionPattern>, ActionsError> {
    let mut seen = std::collections::HashSet::new();
    let unique: Vec<&String> = patterns.iter().filter(|p| seen.insert(p.as_str())).collect();
    if unique.len() > MAXIMUM_PATTERNS {
        return Err(ActionsError::invalid(if validate_length_first {
            format!("You can only add up to {MAXIMUM_PATTERNS} patterns in 'patterns_allowed'.")
        } else {
            format!("Specified actions cannot be set to more than {MAXIMUM_PATTERNS}")
        }));
    }
    unique.into_iter().map(|p| ActionPattern::new(p)).collect()
}

/// An entity's allowlist (allowlist.rb:4-128).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Allowlist {
    pub all_allowed: bool,
    pub gitvault_owned_allowed: bool,
    pub verified_allowed: bool,
    pub sha_pinning_required: bool,
    pub patterns: Vec<ActionPattern>,
}

impl Allowlist {
    /// `includes_specific_actions?` (allowlist.rb:70-72).
    pub fn includes_specific_actions(&self) -> bool {
        self.gitvault_owned_allowed || self.verified_allowed || !self.patterns.is_empty()
    }

    /// `determine_policy_type` (allowlist.rb:232-236). A missing allowlist is `All`.
    pub fn policy(this: Option<&Self>) -> AllowedActions {
        match this {
            None => AllowedActions::All,
            Some(a) if a.all_allowed => AllowedActions::All,
            Some(a) if a.includes_specific_actions() => AllowedActions::Selected,
            Some(_) => AllowedActions::LocalOnly,
        }
    }

    /// The patterns' verdict on an action reference: blocked patterns win,
    /// then any allowed pattern. GitVault-owned / verified creator checks need
    /// owner metadata and are resolved by the caller.
    pub fn pattern_verdict(&self, action: &str) -> Option<bool> {
        if self.patterns.iter().any(|p| p.blocked() && p.matches(action)) {
            return Some(false);
        }
        self.patterns.iter().any(|p| !p.blocked() && p.matches(action)).then_some(true)
    }
}

// ---- Fork pull request approvals ---------------------------------------------------------

/// `Configurable::ActionsForkPrApprovals` (actions_fork_pr_approvals.rb:10-28):
/// public repositories.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ForkPrApprovalPolicy {
    FirstTimeContributorNewUsers,
    FirstTimeContributors,
    AllOutsideCollaborators,
}

impl ForkPrApprovalPolicy {
    /// `DEFAULT_VALUE` (actions_fork_pr_approvals.rb:15).
    pub const DEFAULT: Self = Self::FirstTimeContributors;

    pub fn stored(self) -> &'static str {
        match self {
            Self::FirstTimeContributorNewUsers => "FIRST_TIME_CONTRIBUTOR_NEW_USERS",
            Self::FirstTimeContributors => "FIRST_TIME_CONTRIBUTORS",
            Self::AllOutsideCollaborators => "ALL_OUTSIDE_COLLABORATORS",
        }
    }

    /// `API_POLICY_MAPPING` (actions_fork_pr_approvals.rb:24-28).
    pub fn api(self) -> &'static str {
        match self {
            Self::FirstTimeContributorNewUsers => "first_time_contributors_new_to_gitvault",
            Self::FirstTimeContributors => "first_time_contributors",
            Self::AllOutsideCollaborators => "all_external_contributors",
        }
    }

    pub fn from_api(s: &str) -> Option<Self> {
        [Self::FirstTimeContributorNewUsers, Self::FirstTimeContributors, Self::AllOutsideCollaborators]
            .into_iter()
            .find(|p| p.api() == s)
    }

    /// `actions_fork_pr_approvals_policy` (actions_fork_pr_approvals.rb:37-40):
    /// unknown stored values read as the default.
    pub fn from_stored(v: Option<&str>) -> Self {
        [Self::FirstTimeContributorNewUsers, Self::FirstTimeContributors, Self::AllOutsideCollaborators]
            .into_iter()
            .find(|p| Some(p.stored()) == v)
            .unwrap_or(Self::DEFAULT)
    }
}

/// Reading the fork PR approval policy is for public repositories only
/// (repository_actions_permissions.rb:394).
pub fn check_fork_pr_policy_readable(repository_public: bool) -> Result<(), ActionsError> {
    if repository_public {
        Ok(())
    } else {
        Err(ActionsError::invalid("Fork PR approval is not allowed for private repositories."))
    }
}

/// `Configurable::ActionsPrivateForkPrApprovals` (actions_private_fork_pr_approvals.rb:10-15):
/// private and internal repositories.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrivateForkPrApprovalPolicy {
    None,
    ReadOnlyUsers,
}

impl PrivateForkPrApprovalPolicy {
    pub fn stored(self) -> &'static str {
        match self {
            Self::None => "NONE",
            Self::ReadOnlyUsers => "READ_ONLY_USERS",
        }
    }

    pub fn parse(v: &str) -> Option<Self> {
        match v {
            "NONE" => Some(Self::None),
            "READ_ONLY_USERS" => Some(Self::ReadOnlyUsers),
            _ => None,
        }
    }

    /// `actions_private_fork_pr_approvals_policy` (:28-34): the owner's strictest
    /// setting overrides; unknown values read as `NONE`.
    pub fn effective(stored: Option<&str>, owner: Self) -> Self {
        if owner == Self::ReadOnlyUsers {
            return Self::ReadOnlyUsers;
        }
        stored.and_then(Self::parse).unwrap_or(Self::None)
    }

    /// `validate_actions_private_fork_pr_approvals_policy!` (:58-72).
    pub fn validate_set(policy: &str, repository_public: bool, owner: Self) -> Result<Self, ActionsError> {
        if repository_public {
            return Err(ActionsError::invalid("Actions private fork PR approvals policy not configurable"));
        }
        let p = Self::parse(policy).ok_or_else(|| ActionsError::invalid("Invalid Actions private fork PR approvals policy"))?;
        if p == Self::None && owner == Self::ReadOnlyUsers {
            return Err(ActionsError::invalid("Policy is forbidden by entity owner"));
        }
        Ok(p)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workflow_permissions() {
        assert_eq!(DefaultWorkflowPermissions::from_stored(None), DefaultWorkflowPermissions::Write);
        assert_eq!(DefaultWorkflowPermissions::from_stored(Some("read")), DefaultWorkflowPermissions::Read);
        assert_eq!(DefaultWorkflowPermissions::parse_for_store("write"), Ok(None));
        assert_eq!(DefaultWorkflowPermissions::parse_for_store("admin").unwrap_err().message(), "Invalid permission value: admin");
        let locked = WorkflowPermissionSettings {
            default_permissions: DefaultWorkflowPermissions::Read,
            permissions_inherited_from: Some(PolicySource::Organization),
            can_approve_pull_request_reviews: false,
            can_approve_inherited_from: Some(PolicySource::Enterprise),
        };
        assert_eq!(
            check_workflow_permissions_update(&locked, Some("write"), None).unwrap_err().message(),
            "Write permissions for workflows are disabled by the organization"
        );
        assert_eq!(
            check_workflow_permissions_update(&locked, None, Some(true)).unwrap_err().message(),
            "The enterprise does not allow GitVault Actions to create or approve pull requests"
        );
        assert!(check_workflow_permissions_update(&locked, Some("read"), Some(false)).is_ok());
    }

    #[test]
    fn repo_permissions() {
        use AllowedActions::*;
        let ok = OwnerActionsState::default();
        assert_eq!(check_repo_permissions_update(false, None, None, false, All, ok), Ok(ActionsAccess::None));
        assert!(check_repo_permissions_update(false, Some(All), None, false, All, ok).is_err());
        assert_eq!(
            check_repo_permissions_update(true, Some(All), None, false, Selected, ok).unwrap_err().message(),
            "Only 'selected' or 'local_only' actions and workflows are allowed in this organization."
        );
        assert!(check_repo_permissions_update(true, Some(Selected), None, false, LocalOnly, ok).is_err());
        assert_eq!(check_repo_permissions_update(true, Some(LocalOnly), None, false, LocalOnly, ok), Ok(ActionsAccess::All));
        assert!(check_repo_permissions_update(true, None, Some(false), true, All, ok).is_err());
        let off = OwnerActionsState { org_disabled: true, ..ok };
        assert_eq!(
            check_repo_permissions_update(true, None, None, false, All, off).unwrap_err().message(),
            "GitVault Actions is disabled in this organization"
        );
    }

    #[test]
    fn patterns() {
        let p = ActionPattern::new("actions/*").unwrap();
        assert!(p.matches("Actions/checkout@v4"));
        assert!(!p.matches("other/actions/x"));
        let b = ActionPattern::new("!evil/*").unwrap();
        assert!(b.blocked() && b.matches("evil/x@v1"));
        assert!(ActionPattern::new(&"a".repeat(256)).is_err());
        let al = Allowlist { patterns: vec![p, b], ..Default::default() };
        assert_eq!(al.pattern_verdict("evil/x"), Some(false));
        assert_eq!(al.pattern_verdict("actions/x"), Some(true));
        assert_eq!(al.pattern_verdict("x/y"), None);
        assert_eq!(Allowlist::policy(Some(&al)), AllowedActions::Selected);
        assert_eq!(Allowlist::policy(Some(&Allowlist::default())), AllowedActions::LocalOnly);
        assert_eq!(Allowlist::policy(None), AllowedActions::All);
        let many: Vec<String> = (0..1001).map(|i| format!("a/{i}")).collect();
        assert!(validate_patterns(&many, true).unwrap_err().message().starts_with("You can only add up to 1000"));
        assert_eq!(validate_patterns(&["a/b".into(), "a/b".into()], false).unwrap().len(), 1);
    }

    #[test]
    fn fork_pr_policies() {
        assert_eq!(ForkPrApprovalPolicy::from_stored(Some("junk")), ForkPrApprovalPolicy::FirstTimeContributors);
        assert_eq!(ForkPrApprovalPolicy::from_api("all_external_contributors"), Some(ForkPrApprovalPolicy::AllOutsideCollaborators));
        use PrivateForkPrApprovalPolicy as P;
        assert_eq!(P::effective(Some("NONE"), P::ReadOnlyUsers), P::ReadOnlyUsers);
        assert_eq!(P::validate_set("NONE", false, P::ReadOnlyUsers).unwrap_err().message(), "Policy is forbidden by entity owner");
        assert!(P::validate_set("READ_ONLY_USERS", true, P::None).is_err());
        assert!(check_fork_pr_policy_readable(false).is_err());
    }
}
