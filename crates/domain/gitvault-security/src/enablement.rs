//! Enablement settings per repository and organization, and how they are
//! inherited. Pure functions over a snapshot of repository facts; reading the
//! config keys and billing state is the caller's job.
//!
//! Config keys and rules:
//! * Advanced Security: `advanced_security.user_enabled`
//!   (packages/advanced_security/app/models/security_product/advanced_security.rb:8-15, 35-65, 71-98, 147-166, 226-243).
//! * Secret scanning: `token_scanning.user_enabled`, staff locks
//!   `token_scanning.disabled` / `token_scanning.network_disabled`
//!   (packages/secret_scanning/app/public/secret_scanning/features/repo/token_scanning.rb;
//!   packages/secret_scanning/app/models/security_product/token_scanning.rb:24-58, 234-251).
//! * Push protection: `token_scanning_push_protection.user_enabled`, plus
//!   inheritance from parents for forks owned by enterprise-managed users
//!   (packages/secret_scanning/app/public/secret_scanning/features/repo/push_protection.rb:19-89;
//!   packages/secret_scanning/app/models/security_product/token_scanning_push_protection.rb:19-29, 98-106).
//! * Delegated bypass: `secret_scanning.delegated_bypass.user_enabled`, with the
//!   applied security configuration taking precedence and an inherited
//!   repo config value ignored
//!   (packages/secret_scanning/app/public/secret_scanning/features/repo/delegated_bypass.rb:37-50).
//! * Organization: `secret_scanning_push_protection.new_repos_enable`
//!   (packages/secret_scanning/app/public/secret_scanning/features/org/push_protection.rb:6-30).
//! * Security configuration feature states `{disabled: 0, enabled: 1, not_set: 2}`
//!   (packages/security_products/app/models/security_configuration.rb:38).

/// A security configuration feature state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FeatureState {
    Disabled,
    Enabled,
    #[default]
    NotSet,
}

/// A config value as read through the owner hierarchy
/// (`config.enabled?` vs `config.inherited?`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ConfigValue {
    #[default]
    Unset,
    /// Set on the repository itself.
    Local(bool),
    /// Inherited from the owner (org/enterprise).
    Inherited(bool),
}

impl ConfigValue {
    pub fn enabled(self) -> bool {
        matches!(self, Self::Local(true) | Self::Inherited(true))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OwnerKind {
    #[default]
    Organization,
    User,
    /// A user owned by an enterprise (enterprise managed user).
    ManagedUser,
}

/// Facts about one repository (dotcom behaviour; GVES-only paths are gaps).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RepoSecurityFacts {
    pub deleted: bool,
    pub archived: bool,
    pub public: bool,
    pub fork: bool,
    pub importing: bool,
    pub owner: OwnerKind,
    /// `advanced_security_configurable?` (purchased, or eligible).
    pub advanced_security_purchased: bool,
    /// GHAS sold as one bundle (vs separate secret protection SKU).
    pub bundled_ghas: bool,
    /// `secret_scanning_available?` (purchased for this repo, or public).
    pub secret_scanning_available: bool,
    /// Push protection for free public repositories flag (`PUSH_PROTECTION_FOR_FPR`).
    pub push_protection_for_public_repos: bool,
    pub metered_usage_locked: bool,
    pub blocked_by_enterprise_policy: bool,
    pub policy_allows_enablement: bool,
    pub would_exceed_seats: bool,

    pub advanced_security_user_enabled: bool,
    pub token_scanning_user_enabled: bool,
    pub token_scanning_staff_disabled: bool,
    pub token_scanning_staff_network_disabled: bool,
    pub push_protection_user_enabled: bool,
    pub delegated_bypass: ConfigValue,
    /// The applied security configuration's `secret_scanning_delegated_bypass`, if any applied.
    pub config_delegated_bypass: FeatureState,
    /// Org or enterprise has delegated bypass available.
    pub org_delegated_bypass_available: bool,
    /// For EMU forks: whether any parent has push protection enabled.
    pub parent_push_protection_enabled: bool,
}

/// Enablement error codes with their legacy messages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EnablementError {
    AdvancedSecurityNotPurchased,
    AdvancedSecurityEnabledOnPublicRepo,
    AdvancedSecurityRequiresAnOrg,
    AdvancedSecurityRestrictedByPolicy,
    AdvancedSecurityWouldExceedLimit,
    AdvancedSecurityRestrictedByEnablementPolicy,
    AdvancedSecurityRestrictedBySecretScanningEnablementPolicy,
    AdvancedSecurityLockedByMeteredUsage,
    AdvancedSecurityDisabled,
    TokenScanningUnavailable,
    SecretProtectionNotPurchased,
    SecretProtectionWouldExceedLimit,
    TokenScanningAlwaysEnabledOnPublicRepo,
    TokenScanningRestrictedByEnablementPolicy,
    TokenScanningLockedByMeteredUsage,
    TokenScanningDisabled,
    FeatureNotAvailableOnArchivedOrDeletedRepos,
}

impl EnablementError {
    pub fn message(self) -> &'static str {
        use EnablementError::*;
        match self {
            AdvancedSecurityNotPurchased => "Advanced security has not been purchased.",
            AdvancedSecurityEnabledOnPublicRepo => "Advanced security is always available for public repos.",
            AdvancedSecurityRequiresAnOrg => "Advanced security is only available for repositories owned by organizations.",
            AdvancedSecurityRestrictedByPolicy => "Enabling advanced security is restricted by a policy.",
            AdvancedSecurityWouldExceedLimit => "Enabling advanced security would exceed seat allowance.",
            AdvancedSecurityRestrictedByEnablementPolicy => "An enterprise policy prevented modifying advanced security enablement. Contact your enterprise owner for details.",
            AdvancedSecurityRestrictedBySecretScanningEnablementPolicy => "An enterprise policy that blocks changes to Secret Scanning enablement prevented modifying advanced security enablement. Contact your enterprise owner for details.",
            AdvancedSecurityLockedByMeteredUsage => "Advanced security cannot be enabled due to a lock on metered usage.",
            AdvancedSecurityDisabled => "Secret scanning can only be enabled on repos where Advanced Security is enabled.",
            TokenScanningUnavailable | SecretProtectionNotPurchased => "Secret scanning is not available for this repository.",
            SecretProtectionWouldExceedLimit => "Enabling secret scanning would exceed available licenses.",
            TokenScanningAlwaysEnabledOnPublicRepo => "Secret scanning is always enabled for public repos.",
            TokenScanningRestrictedByEnablementPolicy => "Modifying secret scanning and push protection has been blocked by an enterprise policy. Contact your enterprise owner for details.",
            TokenScanningLockedByMeteredUsage => "Secret scanning cannot be enabled due to a lock on metered usage.",
            TokenScanningDisabled => "Push protection can only be changed on repositories with secret scanning enabled.",
            // Message comes from the base `Service#error_to_message`, not ported.
            FeatureNotAvailableOnArchivedOrDeletedRepos => "This feature is not available on archived or deleted repositories.",
        }
    }
}

/// `repository_can_enable_ghas?` dotcom branch (advanced_security.rb:35-65).
pub fn repository_can_enable_ghas(r: &RepoSecurityFacts) -> Result<(), EnablementError> {
    if r.public {
        return Err(EnablementError::AdvancedSecurityEnabledOnPublicRepo);
    }
    if r.advanced_security_purchased { Ok(()) } else { Err(EnablementError::AdvancedSecurityNotPurchased) }
}

/// `AdvancedSecurity#enabled?` (advanced_security.rb:9-15).
pub fn advanced_security_enabled(r: &RepoSecurityFacts) -> bool {
    !r.deleted && repository_can_enable_ghas(r).is_ok() && r.advanced_security_user_enabled
}

/// `AdvancedSecurity#can_enable?` (advanced_security.rb:71-98).
pub fn can_enable_advanced_security(r: &RepoSecurityFacts) -> Result<(), EnablementError> {
    if r.metered_usage_locked {
        return Err(EnablementError::AdvancedSecurityLockedByMeteredUsage);
    }
    repository_can_enable_ghas(r)?;
    if !r.policy_allows_enablement {
        return Err(EnablementError::AdvancedSecurityRestrictedByPolicy);
    }
    if r.blocked_by_enterprise_policy {
        return Err(EnablementError::AdvancedSecurityRestrictedByEnablementPolicy);
    }
    if r.would_exceed_seats {
        return Err(EnablementError::AdvancedSecurityWouldExceedLimit);
    }
    Ok(())
}

/// `AdvancedSecurity#can_disable?` (advanced_security.rb:147-166).
pub fn can_disable_advanced_security(r: &RepoSecurityFacts) -> Result<(), EnablementError> {
    repository_can_enable_ghas(r)?;
    if r.blocked_by_enterprise_policy {
        return Err(EnablementError::AdvancedSecurityRestrictedByEnablementPolicy);
    }
    // The secret scanning disable check fails only on the same enterprise policy.
    Ok(())
}

/// `TokenScanning#feature_available?` (features/repo/token_scanning.rb):
/// available and not staff-locked. Base availability is the purchase check.
pub fn secret_scanning_feature_available(r: &RepoSecurityFacts) -> bool {
    (r.secret_scanning_available || r.public) && !r.token_scanning_staff_disabled && !r.token_scanning_staff_network_disabled
}

/// `TokenScanning#enabled?`: bundled GHAS also requires Advanced Security.
pub fn secret_scanning_enabled(r: &RepoSecurityFacts) -> bool {
    if r.deleted || !secret_scanning_feature_available(r) {
        return false;
    }
    if r.bundled_ghas && !r.public && !advanced_security_enabled(r) {
        return false;
    }
    r.token_scanning_user_enabled
}

/// `SecurityProduct::TokenScanning#can_enable?` (security_product/token_scanning.rb:24-58), simplified to
/// one policy flag.
pub fn can_enable_secret_scanning(r: &RepoSecurityFacts) -> Result<(), EnablementError> {
    if r.metered_usage_locked {
        return Err(EnablementError::TokenScanningLockedByMeteredUsage);
    }
    if r.blocked_by_enterprise_policy || !r.policy_allows_enablement {
        return Err(EnablementError::TokenScanningRestrictedByEnablementPolicy);
    }
    if !r.secret_scanning_available {
        if !r.public {
            return Err(EnablementError::SecretProtectionNotPurchased);
        }
    } else if r.bundled_ghas && !advanced_security_enabled(r) {
        return Err(EnablementError::AdvancedSecurityDisabled);
    } else if !r.bundled_ghas && r.would_exceed_seats {
        return Err(EnablementError::SecretProtectionWouldExceedLimit);
    }
    if !secret_scanning_feature_available(r) {
        return Err(if r.public { EnablementError::TokenScanningAlwaysEnabledOnPublicRepo } else { EnablementError::TokenScanningUnavailable });
    }
    Ok(())
}

fn ancestor_push_protection_enabled(r: &RepoSecurityFacts) -> bool {
    r.fork && r.owner == OwnerKind::ManagedUser && r.parent_push_protection_enabled
}

/// `PushProtection#feature_available?` (features/repo/push_protection.rb:19-36).
pub fn push_protection_feature_available(r: &RepoSecurityFacts) -> bool {
    if r.archived {
        return false;
    }
    if ancestor_push_protection_enabled(r) {
        return true;
    }
    if !(r.secret_scanning_available || (r.public && r.push_protection_for_public_repos)) {
        return false;
    }
    secret_scanning_enabled(r)
}

/// `PushProtection#enabled?` (push_protection.rb:39-56). Imports suspend it
/// unless `ignore_import`.
pub fn push_protection_enabled(r: &RepoSecurityFacts, ignore_import: bool) -> bool {
    if r.deleted || r.archived || !push_protection_feature_available(r) {
        return false;
    }
    if !ignore_import && r.importing {
        return false;
    }
    ancestor_push_protection_enabled(r) || r.push_protection_user_enabled
}

/// `TokenScanningPushProtection#can_enable?` (token_scanning_push_protection.rb:19-29).
pub fn can_enable_push_protection(r: &RepoSecurityFacts) -> Result<(), EnablementError> {
    if r.archived || r.deleted {
        return Err(EnablementError::FeatureNotAvailableOnArchivedOrDeletedRepos);
    }
    if r.blocked_by_enterprise_policy {
        return Err(EnablementError::TokenScanningRestrictedByEnablementPolicy);
    }
    if !secret_scanning_enabled(r) {
        return Err(EnablementError::TokenScanningDisabled);
    }
    Ok(())
}

/// `DelegatedBypass#feature_available?` and `#enabled?` (delegated_bypass.rb:31-50):
/// push protection on, secret scanning purchased, org-owned. Then the applied
/// configuration wins (disabled before enabled); an inherited repo value is
/// ignored; otherwise the repository's own value.
pub fn delegated_bypass_enabled(r: &RepoSecurityFacts) -> bool {
    if !push_protection_enabled(r, false) || !r.secret_scanning_available || r.owner != OwnerKind::Organization {
        return false;
    }
    if r.org_delegated_bypass_available {
        match r.config_delegated_bypass {
            FeatureState::Disabled => return false,
            FeatureState::Enabled => return true,
            FeatureState::NotSet => {}
        }
    }
    matches!(r.delegated_bypass, ConfigValue::Local(true))
}

/// Organization-level facts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OrgSecurityFacts {
    pub advanced_security_purchased: bool,
    pub push_protection_for_public_repos: bool,
    pub token_scanning_available: bool,
    pub push_protection_new_repos_enable: bool,
}

/// `Org::PushProtection#enabled_for_new_repos?` (features/org/push_protection.rb:13-25):
/// new repositories inherit push protection from this setting.
pub fn org_push_protection_for_new_repos(o: &OrgSecurityFacts) -> bool {
    (o.advanced_security_purchased || o.push_protection_for_public_repos) && o.token_scanning_available && o.push_protection_new_repos_enable
}
