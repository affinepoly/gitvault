//! Deployment settings and per-repository feature flags that change Pages
//! behaviour. Legacy reads these from `GitVault.*` config and
//! `FeatureFlag.vexi`; here they are plain data handed in by the caller.

/// `GitVault.*` settings used by `Page`, `Page::CName`, `Page::URL` and
/// `Api::RepositoryPages`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PagesSettings {
    /// `GitVault.enterprise?`
    pub enterprise: bool,
    /// `GitVault.multi_tenant_enterprise?`
    pub multi_tenant_enterprise: bool,
    /// `GitVault.actions_enabled?`
    pub actions_enabled: bool,
    /// `GitVault.private_pages_enabled?`
    pub private_pages_enabled: bool,
    /// `GitVault.pages_custom_cnames?`
    pub custom_cnames: bool,
    /// `GitVault.pages_custom_domain_https_enabled?` (the ACME integration).
    pub custom_domain_https: bool,
    /// `GitVault.pages_https_redirect_enabled?`
    pub https_redirect_enabled: bool,
    /// `GitVault.pages_https_domains`
    pub https_domains: Vec<String>,
    /// `GitVault.pages_https_required_after`, unix seconds.
    pub https_required_after: i64,
    /// `GitVault.pages_host_name_v1`, such as `gitvault.com`.
    pub host_name_v1: String,
    /// `GitVault.pages_host_name_v2`, such as `gitvault.io`.
    pub host_name_v2: String,
    /// `GitVault.pages_domain_protection_enabled?`
    pub domain_protection: bool,
    /// `GitVault.help_url`
    pub help_url: String,
    /// `GitVault.developer_help_url`
    pub developer_help_url: String,
    /// `GitVault.pages_preview_hostname`
    pub preview_hostname: String,
    /// `GitVault.acme_denylist`: suffixes that never get a certificate.
    pub acme_denylist: Vec<String>,
    /// `GitVault.actions_results_core_address.present?` (artifact ids accepted).
    pub actions_results_core: bool,
    /// `GitVault.host_name` (GVES artifact URL host).
    pub host_name: String,
}

impl Default for PagesSettings {
    fn default() -> Self {
        Self {
            enterprise: false,
            multi_tenant_enterprise: false,
            actions_enabled: true,
            private_pages_enabled: true,
            custom_cnames: true,
            custom_domain_https: true,
            https_redirect_enabled: true,
            https_domains: Vec::new(),
            https_required_after: 0,
            host_name_v1: "gitvault.com".into(),
            host_name_v2: "gitvault.io".into(),
            domain_protection: true,
            help_url: "https://docs.gitvault.com".into(),
            developer_help_url: "https://docs.gitvault.com".into(),
            preview_hostname: "drafts.gitvault.io".into(),
            acme_denylist: Vec::new(),
            actions_results_core: true,
            host_name: "gitvault.com".into(),
        }
    }
}

impl PagesSettings {
    /// `Page#build_types_enabled?` (`page.rb:128`).
    pub fn build_types_enabled(&self) -> bool {
        !self.enterprise || self.actions_enabled
    }

    /// `pages_build_actions_enabled?` (`repository_pages.rb:146`). On GVES it
    /// is `repository&.page&.build_types_enabled?`, so a repository without a
    /// page is refused there.
    pub fn build_actions_enabled(&self, has_page: bool) -> bool {
        if self.enterprise {
            has_page && self.build_types_enabled()
        } else {
            true
        }
    }

    /// `build_type` is read from the request unless `GitVault.enterprise? &&
    /// !GitVault.actions_enabled?` (`repository_pages.rb:235,375`).
    pub fn accepts_build_type(&self) -> bool {
        !(self.enterprise && !self.actions_enabled)
    }
}

/// Feature flags legacy evaluates per repository (or its owner).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PagesFlags {
    /// `:pages_health_check`
    pub health_check: bool,
    /// `:private_pages_org_toggle`
    pub private_pages_org_toggle: bool,
    /// `:pages_soft_deletion` (`Page#should_soft_delete?`)
    pub soft_deletion: bool,
    /// `:deployment_id_tracking`
    pub deployment_id_tracking: bool,
    /// `:pages_preview_deployments`
    pub preview_deployments: bool,
}
