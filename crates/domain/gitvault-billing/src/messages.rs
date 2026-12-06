//! Legacy client-facing messages for plan gates and trade controls.

/// app/api/repository_branches.rb:1383, app/api/actions_policies.rb:330,
/// app/api/app/repository_rules_dependency.rb:87, app/api/internal/git_content.rb:84,
/// app/platform/mutations/shared/modify_branch_protection_rule.rb:298 (403).
pub const UPGRADE_TO_PRO_OR_PUBLIC: &str =
    "Upgrade to GitVault Pro or make this repository public to enable this feature.";

/// app/api/actions_policies.rb:337, app/api/app/repository_rules_dependency.rb:101 (403).
pub const UPGRADE_TO_TEAM: &str = "Upgrade to GitVault Team to enable this feature.";

/// app/api/actions_policies.rb:344, app/api/app/repository_rules_dependency.rb:94 (403).
pub const UPGRADE_TO_ENTERPRISE: &str = "Upgrade to GitVault Enterprise to enable this feature.";

/// app/api/pulls.rb:266-268 (422).
pub const DRAFT_PRS_NOT_SUPPORTED: &str = "Draft pull requests are not supported in this repository.";

/// app/platform/objects/organization.rb:138 (GraphQL `PlanNotSupported`).
pub const AUDIT_LOG_NOT_SUPPORTED: &str =
    "Organization billing plan does not support access to auditLog information.";

/// app/api/attestations.rb:646-650 (org-owned private repo).
pub fn attestations_org_not_available(org_login: &str) -> String {
    format!(
        "Feature not available for the {org_login} organization. To enable this feature, please upgrade the billing plan, or make this repository public."
    )
}

/// app/api/attestations.rb:650 (user-owned private repo).
pub const ATTESTATIONS_USER_NOT_AVAILABLE: &str =
    "Feature not available for user-owned private repositories. To enable this feature, please make this repository public.";

/// `Repository#next_plan` (packages/billing/app/models/repository/plan_dependency.rb:95-98),
/// used in app/controllers/wiki_controller.rb:757.
pub fn upgrade_to_next_plan(owner_is_org: bool) -> String {
    let plan = if owner_is_org { "GitVault Team" } else { "GitVault Pro" };
    format!("Upgrade to {plan} or make this repository public to enable this feature.")
}

/// Legacy `GitVault.trade_controls_help_url` path (lib/github/config.rb:2051-2053),
/// appended to the deployment's help URL.
pub const TRADE_CONTROLS_HELP_PATH: &str = "/en/gitvault/site-policy/gitvault-and-trade-controls";

/// `TradeControls::Notices.notice_as_plaintext(:api_access_restricted)`
/// (packages/management_tools/app/models/trade_controls/notices.rb:18,53-56,372-377;
/// links become " at <href>" by app/helpers/text_helper.rb:304-306). Used with
/// 403/451/422 across app/api (repositories.rb:525, organization_members.rb:194,
/// repository_invitations.rb:114, ...).
pub fn api_access_restricted(help_url: &str) -> String {
    format!(
        "Due to U.S. trade controls law restrictions, we are unable to provide this access to this API. Please read about GitVault and Trade Controls at {help_url}{TRADE_CONTROLS_HELP_PATH} for more information.\n"
    )
}

/// `Business#ensure_sufficient_licenses_for_organization!`
/// (packages/licensing/app/models/business/license_dependency.rb:241-248).
pub fn insufficient_licenses_for_org(consumed: u64, org_login: &str, extra_required: u64) -> String {
    let lic = if consumed == 1 { "license" } else { "licenses" };
    format!(
        "Insufficient licenses to add this organization ({consumed} {lic} required to add {org_login}, {extra_required} more must be purchased for the enterprise account)"
    )
}
