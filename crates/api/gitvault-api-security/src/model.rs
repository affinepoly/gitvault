//! Read models the endpoints serialize. The domain alerts
//! (`gitvault_security::{code_scanning, secret_scanning, dependabot}`) carry
//! the lifecycle; these records add what the legacy serializers print and the
//! domain does not model (timestamps, rule text, locations, packages).

use gitvault_core::auth::RepoFacts;
use gitvault_core::RepoId;
use gitvault_security::code_scanning::CodeScanningAlert;
use gitvault_security::dependabot::DependabotAlert;
use gitvault_security::enablement::RepoSecurityFacts;
use gitvault_security::secret_scanning::SecretScanningAlert;

/// Per-repository security settings toggled by the settings endpoints.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RepoSettings {
    /// `repo.vulnerability_alerts_enabled?`
    pub vulnerability_alerts: bool,
    /// `repo.vulnerability_updates_enabled?`
    pub automated_security_fixes: bool,
    /// `repo.dependabot_updates_paused?`
    pub automated_security_fixes_paused: bool,
    /// `repo.private_vulnerability_reporting_enabled?`
    pub private_vulnerability_reporting: bool,
}

/// Code scanning availability on a repository
/// (app/api/app/code_scanning_helpers.rb:48-63).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CodeScanningSetup {
    pub disabled_by_advanced_security: bool,
    pub disabled_by_code_security: bool,
    /// `repo.code_scanning_usable?`
    pub usable: bool,
    /// `repo.code_scanning_analysis_exists?`
    pub analysis_exists: bool,
    /// `AlertDismissalService#delegated_dismissal_enabled?`
    pub delegated_dismissal: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SecurityRepo {
    pub id: RepoId,
    pub owner_id: u64,
    pub owner_login: String,
    pub name: String,
    pub owner_is_org: bool,
    pub public: bool,
    pub archived: bool,
    /// `refs/heads/<default>`; `None` for an empty repository.
    pub default_ref: Option<String>,
    /// Enablement inputs (secret scanning, push protection).
    pub facts: RepoSecurityFacts,
    pub code_scanning: CodeScanningSetup,
    pub settings: RepoSettings,
    /// `SecretScanning::Features::Repo::DelegatedClosures#enabled?`
    pub delegated_secret_closures: bool,
    /// `AdvisoryDB::Innersource.repo_authorized?`
    pub innersource: bool,
}

impl SecurityRepo {
    pub fn full_name(&self) -> String {
        format!("{}/{}", self.owner_login, self.name)
    }

    pub fn repo_facts(&self) -> RepoFacts {
        RepoFacts { id: self.id, public: self.public, owner_id: self.owner_id, owner_is_org: self.owner_is_org }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SecurityOrg {
    pub id: u64,
    pub login: String,
    /// `org.alerts_code_scanning_external_api_enabled?`
    pub code_scanning_api_enabled: bool,
    /// `SecretScanning::Features::Org::TokenScanning#feature_available?`
    pub secret_scanning_available: bool,
}

/// What a `user_hash` needs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SimpleUser {
    pub id: u64,
    pub login: String,
    pub bot: bool,
    pub site_admin: bool,
}

// ------------------------------------------------------------ code scanning

/// One alert instance (`code_scanning_alert_instance_hash`,
/// app/api/serializer/code_scanning_dependency.rb:301-333).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AlertInstance {
    pub ref_name: String,
    pub analysis_key: String,
    pub environment: String,
    pub category: String,
    pub commit_sha: String,
    pub message: String,
    pub path: String,
    pub start_line: u64,
    pub end_line: u64,
    pub start_column: u64,
    pub end_column: u64,
    pub classifications: Vec<String>,
    pub fixed: bool,
}

/// What the engine reports besides the lifecycle fields.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CodeScanningAlertMeta {
    pub created_at: u64,
    pub updated_at: u64,
    pub fixed_at: Option<u64>,
    pub dismissed_at: Option<u64>,
    pub rule_name: String,
    pub rule_description: String,
    pub rule_full_description: String,
    pub rule_help: String,
    pub rule_help_uri: Option<String>,
    pub rule_tags: Vec<String>,
    pub tool_guid: Option<String>,
    pub tool_version: Option<String>,
    /// Newest first; the first is `most_recent_instance`.
    pub instances: Vec<AlertInstance>,
    pub dismissal_approved_by: Option<u64>,
    pub assignees: Vec<u64>,
}

/// An alert with its metadata.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeScanningRecord {
    pub alert: CodeScanningAlert,
    pub meta: CodeScanningAlertMeta,
}

/// `code_scanning_analysis_hash` (code_scanning_dependency.rb:141-167).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Analysis {
    pub id: u64,
    pub ref_name: String,
    pub commit_sha: String,
    pub analysis_key: String,
    pub environment: String,
    pub category: String,
    pub error: String,
    pub created_at: u64,
    pub results_count: u64,
    pub rules_count: u64,
    pub sarif_id: String,
    pub tool_name: String,
    pub tool_guid: Option<String>,
    pub tool_version: Option<String>,
    pub deletable: bool,
    pub warning: String,
}

// ------------------------------------------------------------ secret scanning

/// A `REPOSITORY_BLOB` location
/// (app/api/serializer/secret_scanning_alert_dependency.rb:378-400).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SecretLocation {
    pub path: String,
    pub start_line: u64,
    pub end_line: u64,
    pub start_column: u64,
    pub end_column: u64,
    pub blob_sha: String,
    pub commit_sha: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SecretAlertMeta {
    pub created_at: u64,
    pub updated_at: u64,
    pub resolved_at: Option<u64>,
    pub secret: Option<String>,
    pub display_name: String,
    pub provider: Option<String>,
    pub validity: String,
    pub multi_repo: bool,
    pub is_base64_encoded: bool,
    pub publicly_leaked: bool,
    pub locations: Vec<SecretLocation>,
    pub bypassed_by: Option<u64>,
    pub bypassed_at: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SecretRecord {
    pub alert: SecretScanningAlert,
    pub meta: SecretAlertMeta,
}

/// A blocked push's bypass placeholder
/// (`PushProtectionService.get_bypass_placeholder`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BypassPlaceholder {
    pub id: String,
    pub actor: u64,
    pub token_type: String,
    pub token_signature: String,
    pub expire_at: u64,
}

// ------------------------------------------------------------ dependabot

/// A `RepositoryVulnerabilityAlert` row with what the serializer prints
/// (app/api/serializer/dependabot_alerts_dependency.rb:51-108, 145-157).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DependabotRecord {
    pub repo: RepoId,
    pub alert: DependabotAlert,
    pub ecosystem: String,
    pub package: String,
    pub manifest_path: Option<String>,
    pub scope: Option<String>,
    pub relationship: Option<String>,
    pub ghsa_id: String,
    pub cve_id: Option<String>,
    pub summary: String,
    pub vulnerable_version_range: Option<String>,
    pub first_patched_version: Option<String>,
    pub created_at: u64,
    pub updated_at: u64,
}

impl DependabotRecord {
    /// `vulnerable_version_range.nil?` (app/api/app/dependabot_alerts_helpers.rb:61).
    pub fn withdrawn(&self) -> bool {
        self.vulnerable_version_range.is_none()
    }
}
