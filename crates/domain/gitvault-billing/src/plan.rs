//! Plans and the per-plan feature/limit table (legacy `GitVault::Plan`,
//! packages/billing/app/models/github/plan.rb, data from config/plans.yml).
//!
//! `config/plans.yml` and `config/enterprise-plans.yml` are byte-identical in
//! the legacy tree and define exactly four plans: `free`, `enterprise`,
//! `emu_user` and `business_plus`. `plan.rb` also names `free_with_addons`,
//! `business` and `pro` (plan.rb:28-34) but no table defines them, so legacy
//! `Plan.find` returns nil for them; [`Plan::find`] does the same.

/// Plan name constants (plan.rb:28-40).
pub mod names {
    pub const FREE: &str = "free";
    pub const FREE_WITH_ADDONS: &str = "free_with_addons";
    pub const ENTERPRISE: &str = "enterprise";
    pub const BUSINESS: &str = "business";
    pub const BUSINESS_PLUS: &str = "business_plus";
    pub const PRO: &str = "pro";
    pub const EMU_USER: &str = "emu_user";
    pub const TEAM_FREE_PLAN_NAME: &str = "team_free";
    pub const ENGINEYARD: &str = "engineyard";
}

/// "Magic" private repo count meaning unlimited (plan.rb:24-26).
pub const UNLIMITED_REPOS: u64 = 9999;

/// Value legacy uses for "unlimited" limits (plans.yml:38-40).
pub const UNLIMITED_SENTINEL: u64 = 999_999_999_999;

/// Repository visibility scope used by scoped settings (`feature.private`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Visibility {
    Public,
    Private,
    /// Falls back to the `private` scope (plan.rb:683).
    Internal,
}

impl Visibility {
    fn as_str(self) -> &'static str {
        match self {
            Self::Public => "public",
            Self::Private => "private",
            Self::Internal => "internal",
        }
    }
}

macro_rules! keyed_enum {
    ($(#[$m:meta])* $name:ident { $($var:ident => $key:literal),* $(,)? }) => {
        $(#[$m])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum $name { $($var),* }
        impl $name {
            pub const ALL: &'static [$name] = &[$($name::$var),*];
            pub fn key(self) -> &'static str { match self { $($name::$var => $key),* } }
            pub fn from_key(s: &str) -> Option<Self> { match s { $($key => Some($name::$var),)* _ => None } }
        }
    };
}

keyed_enum!(
    /// Gated features (`Plan::FEATURES`, plan.rb:42-76). Unknown names are
    /// unrepresentable (legacy raises `UnknownFeatureError`, plan.rb:8-18).
    Feature {
        Attestations => "attestations",
        Codeowners => "codeowners",
        Insights => "insights",
        Projectsv2ChartsBasic => "projectsv2_charts_basic",
        Projectsv2InsightsLimited => "projectsv2_insights_limited",
        Projectsv2InsightsBasic => "projectsv2_insights_basic",
        Pages => "pages",
        PrivatePages => "private_pages",
        ProtectedBranches => "protected_branches",
        ProtectedTags => "protected_tags",
        RepoAccessExport => "repo_access_export",
        FineGrainedPermissions => "fine_grained_permissions",
        CustomRoles => "custom_roles",
        Repos => "repos",
        Wikis => "wikis",
        DraftPrs => "draft_prs",
        DisplayCommenterFullName => "display_commenter_full_name",
        DisplayVerifiedDomainEmails => "display_verified_domain_emails",
        RestrictNotificationDelivery => "restrict_notification_delivery",
        AuditLogApi => "audit_log_api",
        SshCertificates => "ssh_certificates",
        IpAllowlist => "ip_allowlist",
        CustomKeyLinks => "custom_key_links",
        Reminders => "reminders",
        TeamReviewRequests => "team_review_requests",
        AllowCodespaces => "allow_codespaces",
        InsightsSelfService => "insights_self_service",
        EnvironmentProtectionRules => "environment_protection_rules",
        EnvironmentProtectionSecrets => "environment_protection_secrets",
        PrivateSecretsAndVariables => "private_secrets_and_variables",
        MergeQueue => "merge_queue",
        EnterpriseRulesets => "enterprise_rulesets",
        Rulesets => "rulesets",
    }
);

keyed_enum!(
    /// Numeric limits (`Plan::LIMITS`, plan.rb:78-86).
    Limit {
        Collaborators => "collaborators",
        Repos => "repos",
        RawBlobAccessExpiresInSeconds => "raw_blob_access_expires_in_seconds",
        MediaBlobMaxSize => "media_blob_max_size",
        IssuePrAssignees => "issue_pr_assignees",
        ManualReviewRequests => "manual_review_requests",
        Projectsv2AutoAddWorkflows => "projectsv2_auto_add_workflows",
    }
);

type Table = &'static [(&'static str, u64)];

/// `default_features` (plans.yml:5-35). 1 = true, 0 = false.
const DEFAULT_FEATURES: Table = &[
    ("attestations.public", 1), ("attestations.private", 0), ("codeowners", 1), ("pages", 1),
    ("private_pages", 1), ("protected_branches", 1), ("protected_tags", 1), ("repos", 1),
    ("wikis", 1), ("insights", 1), ("projectsv2_charts_basic.public", 1),
    ("projectsv2_charts_basic.private", 1), ("repo_access_export", 1),
    ("fine_grained_permissions", 1), ("custom_roles", 1), ("draft_prs", 1),
    ("display_commenter_full_name.private", 1), ("display_commenter_full_name.public", 1),
    ("display_verified_domain_emails", 1), ("restrict_notification_delivery", 1),
    ("audit_log_api", 1), ("custom_key_links", 1), ("reminders", 1), ("team_review_requests", 1),
    ("allow_codespaces", 0), ("insights_self_service", 0), ("private_secrets_and_variables", 1),
    ("merge_queue.public", 0), ("merge_queue.private", 0), ("enterprise_rulesets", 0),
];

/// `default_limits` (plans.yml:37-46).
const DEFAULT_LIMITS: Table = &[
    ("collaborators", UNLIMITED_SENTINEL), ("repos.private", UNLIMITED_SENTINEL),
    ("repos.public", UNLIMITED_SENTINEL), ("raw_blob_access_expires_in_seconds", 604_800),
    ("raw_blob_access_expires_in_seconds.private", 3600), ("media_blob_max_size", 5_368_709_120),
    ("issue_pr_assignees", 10), ("manual_review_requests", 15), ("projectsv2_auto_add_workflows", 20),
];

/// `org_features` shared by free, enterprise and business_plus.
const ORG_FEATURES_SSH_IP: Table = &[("ssh_certificates", 1), ("ip_allowlist", 1)];

/// Included metered quantities (`gitvault_actions`, `package_registry`,
/// `shared_storage`, `codespaces` sections; plan.rb:447-531).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Included {
    pub actions_private_minutes: Option<u64>,
    pub package_bandwidth_gb: Option<u64>,
    pub shared_storage_mb: Option<u64>,
    pub codespaces_compute_minutes: Option<u64>,
    pub codespaces_storage_gb_hours: Option<u64>,
}

/// One plan from plans.yml.
#[derive(Debug, PartialEq, Eq)]
pub struct Plan {
    pub name: &'static str,
    pub orgs: bool,
    pub hidden: bool,
    pub coupon: bool,
    /// Explicit overrides on top of `DEFAULT_FEATURES` (YAML `<<:` merge).
    features: Table,
    limits: Table,
    org_features: Table,
    org_limits: Table,
    pub included: Included,
    /// Enterprise Cloud trial Actions minutes, newest first
    /// (`trial.gitvault_actions`, plans.yml:150-155): (minutes, effective date).
    pub trial_actions_minutes: &'static [(u64, &'static str)],
}

/// `free` (plans.yml:49-60).
pub static FREE: Plan = Plan {
    name: names::FREE, orgs: true, hidden: false, coupon: false,
    features: &[], limits: &[("repos.private", 0)],
    org_features: ORG_FEATURES_SSH_IP, org_limits: &[],
    included: Included { actions_private_minutes: None, package_bandwidth_gb: None, shared_storage_mb: None,
        codespaces_compute_minutes: None, codespaces_storage_gb_hours: None },
    trial_actions_minutes: &[],
};

/// `enterprise`, the unlimited plan of Enterprise Server installs
/// (plans.yml:62-82). Legacy only loads it when
/// `GitVault.single_or_multi_tenant_enterprise?` (plan.rb:240).
pub static ENTERPRISE: Plan = Plan {
    name: names::ENTERPRISE, orgs: true, hidden: true, coupon: false,
    features: &[("insights_self_service", 1), ("enterprise_rulesets", 1), ("projectsv2_insights_basic", 1)],
    limits: &[("repos.private", UNLIMITED_SENTINEL), ("manual_review_requests", 100)],
    org_features: ORG_FEATURES_SSH_IP, org_limits: &[],
    included: Included { actions_private_minutes: Some(50_000), package_bandwidth_gb: None, shared_storage_mb: None,
        codespaces_compute_minutes: None, codespaces_storage_gb_hours: None },
    trial_actions_minutes: &[],
};

/// `emu_user` (plans.yml:84-117).
pub static EMU_USER: Plan = Plan {
    name: names::EMU_USER, orgs: false, hidden: true, coupon: false,
    features: &[
        ("codeowners.private", 1), ("pages.private", 0), ("protected_branches.private", 1),
        ("protected_tags.private", 1), ("wikis.private", 0), ("insights.private", 0),
        ("fine_grained_permissions", 1), ("custom_roles", 0), ("reminders.private", 0),
        ("team_review_requests.private", 0), ("custom_key_links", 1), ("enterprise_rulesets", 1),
        ("projectsv2_insights_basic", 1),
    ],
    limits: &[("raw_blob_access_expires_in_seconds.private", 60)],
    org_features: &[], org_limits: &[("manual_review_requests.private", 1)],
    included: Included { actions_private_minutes: Some(2000), package_bandwidth_gb: Some(1), shared_storage_mb: Some(512),
        codespaces_compute_minutes: Some(0), codespaces_storage_gb_hours: Some(0) },
    trial_actions_minutes: &[],
};

/// `business_plus`, "Enterprise cloud" (plans.yml:119-180).
pub static BUSINESS_PLUS: Plan = Plan {
    name: names::BUSINESS_PLUS, orgs: true, hidden: true, coupon: false,
    features: &[
        ("attestations.private", 1), ("repo_access_export", 1), ("fine_grained_permissions", 1),
        ("custom_roles", 1), ("display_verified_domain_emails", 1), ("restrict_notification_delivery", 1),
        ("display_commenter_full_name.private", 1), ("display_commenter_full_name.public", 0),
        ("audit_log_api", 1), ("custom_key_links", 1), ("private_pages", 1),
        ("projectsv2_charts_basic.private", 1), ("projectsv2_insights_basic", 1), ("allow_codespaces", 1),
        ("insights_self_service", 1), ("private_secrets_and_variables", 1), ("enterprise_rulesets", 1),
    ],
    limits: &[("manual_review_requests", 100), ("repos.private", 999_999), ("media_blob_max_size", 5_368_709_120)],
    org_features: ORG_FEATURES_SSH_IP, org_limits: &[],
    included: Included { actions_private_minutes: Some(50_000), package_bandwidth_gb: Some(100), shared_storage_mb: Some(51_200),
        codespaces_compute_minutes: Some(0), codespaces_storage_gb_hours: Some(0) },
    trial_actions_minutes: &[(3000, "2021-11-01"), (2000, "2021-03-24")],
};

pub static ALL_PLANS: [&Plan; 4] = [&FREE, &ENTERPRISE, &EMU_USER, &BUSINESS_PLUS];

fn lookup(over: Table, base: Table, key: &str) -> Option<u64> {
    over.iter().chain(base).find(|(k, _)| *k == key).map(|(_, v)| *v)
}

/// `find_feature_setting` (plan.rb:681-687): `name.scope`, then for internal
/// `name.private`, then `name`.
fn find_setting(over: Table, base: Table, name: &str, scope: Option<Visibility>) -> Option<u64> {
    let mut cands: Vec<String> = Vec::with_capacity(3);
    if let Some(s) = scope {
        cands.push(format!("{name}.{}", s.as_str()));
        if s == Visibility::Internal {
            cands.push(format!("{name}.private"));
        }
    }
    cands.push(name.to_string());
    cands.iter().find_map(|c| lookup(over, base, c))
}

impl Plan {
    /// Case-insensitive lookup (plan.rb:152-158). `include_enterprise` mirrors
    /// the enterprise-install gate at plan.rb:240.
    pub fn find(name: &str, include_enterprise: bool) -> Option<&'static Plan> {
        let n = name.to_ascii_lowercase();
        ALL_PLANS
            .iter()
            .copied()
            .filter(|p| include_enterprise || p.name != names::ENTERPRISE)
            .find(|p| p.name == n)
    }

    /// `supports?` (plan.rb:595-606). With `org`, `org_features` win when set.
    pub fn supports(&self, feature: Feature, visibility: Option<Visibility>, org: bool) -> bool {
        if org {
            if let Some(v) = find_setting(self.org_features, &[], feature.key(), visibility) {
                return v != 0;
            }
        }
        find_setting(self.features, DEFAULT_FEATURES, feature.key(), visibility).unwrap_or(0) != 0
    }

    /// `limit` (plan.rb:619-630). Missing settings are 0 (`nil.to_i`).
    pub fn limit(&self, limit: Limit, visibility: Option<Visibility>, org: bool) -> u64 {
        if org {
            if let Some(v) = find_setting(self.org_limits, &[], limit.key(), visibility) {
                return v;
            }
        }
        find_setting(self.limits, DEFAULT_LIMITS, limit.key(), visibility).unwrap_or(0)
    }

    /// `unlimited?` (plan.rb:787-790).
    pub fn unlimited_repos(&self, org: bool) -> bool {
        self.limit(Limit::Repos, Some(Visibility::Private), org) >= UNLIMITED_REPOS
    }

    /// `per_seat?` (plan.rb:839-841).
    pub fn per_seat(&self) -> bool {
        self.name == names::BUSINESS || self.name == names::BUSINESS_PLUS
    }

    /// `org_plan?` / `hidden_org_plan?` (plan.rb:773-782).
    pub fn org_plan(&self) -> bool {
        !self.coupon && self.orgs && !self.hidden
    }

    pub fn hidden_org_plan(&self) -> bool {
        !self.coupon && self.orgs && self.hidden
    }

    /// `display_name` (plan.rb:549-563).
    pub fn display_name(&self, organization: bool) -> &'static str {
        match self.name {
            names::FREE_WITH_ADDONS => "free",
            names::FREE if organization => "free",
            names::PRO => "pro",
            names::BUSINESS => "team",
            names::BUSINESS_PLUS => "enterprise",
            n => n,
        }
    }

    /// Included Actions minutes during an Enterprise Cloud trial started on
    /// `trial_started_on` (YYYY-MM-DD) (plan.rb:489-531): newest override
    /// effective on or before the date, else the plan's own minutes.
    pub fn trial_actions_included_minutes(&self, trial_started_on: &str) -> u64 {
        self.trial_actions_minutes
            .iter()
            .find(|(_, eff)| *eff <= trial_started_on)
            .map(|(m, _)| *m)
            .or(self.included.actions_private_minutes)
            .unwrap_or(0)
    }
}
