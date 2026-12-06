//! The archive JSON, one struct per model, fields in the legacy key order of
//! each serializer's `as_json` (`lib/github/migrator/*_serializer.rb`).
//! `None` serializes as `null` unless the legacy hash leaves the key out.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EmailRecord {
    pub address: String,
    pub primary: bool,
    pub verified: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SocialAccountRecord {
    pub provider: String,
    pub url: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BillingPlanRecord {
    pub name: String,
    pub space: u64,
    pub private_repos: u64,
}

/// `UserSerializer#as_json` (`user_serializer.rb:11-27`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserRecord {
    #[serde(rename = "type")]
    pub kind: String,
    pub url: Option<String>,
    pub avatar_url: String,
    pub login: String,
    pub name: Option<String>,
    pub bio: Option<String>,
    pub company: Option<String>,
    pub website: Option<String>,
    pub location: Option<String>,
    pub emails: Vec<EmailRecord>,
    pub social_accounts: Vec<SocialAccountRecord>,
    pub billing_plan: Option<BillingPlanRecord>,
    pub created_at: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrgMemberRecord {
    pub user: Option<String>,
    pub role: String,
    pub state: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WebhookRecord {
    pub payload_url: String,
    pub content_type: String,
    pub event_types: Vec<String>,
    pub enable_ssl_verification: bool,
    pub active: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemberPrivilegesRecord {
    pub default_repository_permission: String,
    pub members_can_create_public_repositories: bool,
    pub members_can_create_private_repositories: bool,
    pub members_can_create_internal_repositories: bool,
    pub members_can_invite_outside_collaborators: bool,
    pub allows_private_repository_forking: bool,
    pub members_can_create_pages: bool,
    pub members_can_change_repo_visibility: bool,
    pub members_can_delete_repositories: bool,
    pub members_can_delete_issues: bool,
    pub display_commenter_full_name_setting_enabled: bool,
    pub readers_can_create_discussions: bool,
    pub members_can_create_teams: bool,
    pub members_can_view_dependency_insights: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LabelTemplateRecord {
    pub name: String,
    pub description: Option<String>,
    pub color: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepositoryDefaultsRecord {
    pub repository_default_branch: String,
    pub commit_signoff: bool,
    pub repository_labels: Vec<LabelTemplateRecord>,
}

/// `OrganizationSerializer#as_json` (`organization_serializer.rb:11-31`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrganizationRecord {
    #[serde(rename = "type")]
    pub kind: String,
    pub url: Option<String>,
    pub login: String,
    pub name: Option<String>,
    pub description: Option<String>,
    pub website: Option<String>,
    pub location: Option<String>,
    pub email: String,
    pub members: Vec<OrgMemberRecord>,
    /// Always `nil` (`owners_team`, "will be deprecated").
    pub owners_team: Option<String>,
    pub webhooks: Vec<WebhookRecord>,
    pub created_at: String,
    pub member_privileges: MemberPrivilegesRecord,
    pub repository_defaults: RepositoryDefaultsRecord,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamPermissionRecord {
    pub repository: Option<String>,
    pub access: String,
    pub role: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamMemberRecord {
    pub user: Option<String>,
    pub role: String,
}

/// `TeamSerializer#as_json` (`team_serializer.rb:11-24`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamRecord {
    #[serde(rename = "type")]
    pub kind: String,
    pub url: Option<String>,
    pub organization: Option<String>,
    pub parent_team: Option<String>,
    pub name: String,
    pub description: Option<String>,
    pub privacy: String,
    pub permissions: Vec<TeamPermissionRecord>,
    pub members: Vec<TeamMemberRecord>,
    pub created_at: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoLabelRecord {
    pub url: String,
    pub name: String,
    pub color: String,
    pub description: Option<String>,
    pub created_at: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CollaboratorRecord {
    pub user: Option<String>,
    pub permission: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageRecord {
    pub cname: Option<String>,
    pub https_redirect: bool,
    pub source: Option<String>,
    pub source_ref_name: Option<String>,
    pub source_subdir: Option<String>,
    pub is_public: bool,
    pub subdomain: Option<String>,
    pub parent_domain: Option<String>,
    pub theme: Option<String>,
    pub build_type: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublicKeyRecord {
    pub title: String,
    pub key: String,
    pub read_only: bool,
    pub fingerprint: String,
    pub created_at: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TopicRecord {
    pub name: String,
    pub creator: Option<String>,
    pub repository: Option<String>,
    pub state: String,
    pub created_at: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecurityAndAnalysisRecord {
    pub dependency_graph: bool,
    pub vulnerability_alerts: bool,
    pub vulnerability_updates: bool,
    pub advanced_security: bool,
    pub token_scanning: bool,
    pub token_scanning_push_protection: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutolinkRecord {
    pub key_prefix: String,
    pub url_template: String,
    pub is_alphanumeric: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GeneralSettingsRecord {
    pub template: bool,
    pub allow_forking: bool,
    pub sponsorships: bool,
    pub projects: bool,
    pub discussions: bool,
    pub merge_commit: bool,
    pub squash_merge: bool,
    pub rebase_merge: bool,
    pub auto_merge: bool,
    pub delete_branch_heads: bool,
    pub update_branch: bool,
    pub git_lfs_in_archives: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActionsGeneralSettingsRecord {
    pub actions_disabled: bool,
    pub allows_all_actions: bool,
    pub allows_local_actions_only: bool,
    pub allows_gitvault_owned_actions: bool,
    pub allows_verified_actions: bool,
    pub allows_specific_actions_patterns: bool,
    pub patterns: Vec<String>,
}

/// `RepositorySerializer#as_json` (`repository_serializer.rb:13-58`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepositoryRecord {
    #[serde(rename = "type")]
    pub kind: String,
    pub url: String,
    pub owner: Option<String>,
    pub name: String,
    pub description: Option<String>,
    pub website: Option<String>,
    pub private: bool,
    pub has_issues: bool,
    pub has_wiki: bool,
    pub has_downloads: bool,
    pub is_archived: bool,
    pub labels: Vec<RepoLabelRecord>,
    pub collaborators: Vec<CollaboratorRecord>,
    pub created_at: String,
    pub git_url: String,
    pub default_branch: String,
    pub webhooks: Vec<WebhookRecord>,
    pub page: Option<PageRecord>,
    pub public_keys: Vec<PublicKeyRecord>,
    pub repository_topics: Vec<TopicRecord>,
    pub security_and_analysis: SecurityAndAnalysisRecord,
    pub autolinks: Vec<AutolinkRecord>,
    pub general_settings: GeneralSettingsRecord,
    pub actions_general_settings: ActionsGeneralSettingsRecord,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wiki_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anonymous_access_enabled: Option<bool>,
}

/// The `org_metadata_only` form of a repository: type, url, name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepositoryStubRecord {
    #[serde(rename = "type")]
    pub kind: String,
    pub url: String,
    pub name: String,
}

/// `ProtectedBranchSerializer#as_json` (`protected_branch_serializer.rb:15-48`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProtectedBranchRecord {
    #[serde(rename = "type")]
    pub kind: String,
    pub name: String,
    pub url: Option<String>,
    pub creator_url: Option<String>,
    pub repository_url: Option<String>,
    pub admin_enforced: bool,
    pub block_deletions_enforcement_level: u8,
    pub block_force_pushes_enforcement_level: u8,
    pub dismiss_stale_reviews_on_push: bool,
    pub pull_request_reviews_enforcement_level: String,
    pub require_code_owner_review: bool,
    pub required_status_checks_enforcement_level: String,
    pub strict_required_status_checks_policy: bool,
    pub authorized_actors_only: bool,
    pub authorized_user_urls: Vec<Option<String>>,
    pub authorized_team_urls: Vec<Option<String>>,
    pub dismissal_restricted_user_urls: Vec<Option<String>>,
    pub dismissal_restricted_team_urls: Vec<Option<String>>,
    pub required_status_checks: Vec<String>,
    pub requires_approving_reviews: bool,
    pub required_approving_review_count: u32,
    pub requires_commit_signatures: bool,
    pub requires_linear_history: bool,
    pub blocks_creations: bool,
    pub allows_force_pushes: bool,
    pub allows_deletions: bool,
    pub requires_status_checks: bool,
    pub restricts_review_dismissals: bool,
    pub requires_review_thread_resolution: bool,
    pub require_last_push_approval: bool,
}

/// `MilestoneSerializer#as_json` (`milestone_serializer.rb:11-25`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MilestoneRecord {
    #[serde(rename = "type")]
    pub kind: String,
    pub url: String,
    pub repository: Option<String>,
    pub user: Option<String>,
    pub title: String,
    pub description: Option<String>,
    pub state: String,
    pub due_on: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub closed_at: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReactionRecord {
    pub user: Option<String>,
    pub content: String,
    pub subject_type: String,
    pub created_at: String,
}

/// `IssueSerializer#as_json` (`issue_serializer.rb:11-28`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct IssueRecord {
    #[serde(rename = "type")]
    pub kind: String,
    pub url: String,
    pub repository: Option<String>,
    pub user: Option<String>,
    pub title: String,
    pub body: Option<String>,
    pub assignee: Option<String>,
    pub assignees: Vec<Option<String>>,
    pub milestone: Option<String>,
    pub labels: Vec<Option<String>>,
    pub reactions: Vec<ReactionRecord>,
    pub closed_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BranchRecord {
    #[serde(rename = "ref")]
    pub ref_name: String,
    pub sha: String,
    pub user: Option<String>,
    pub repo: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewRequestRecord {
    pub reviewer: Option<String>,
    pub reviewer_type: String,
    pub created_at: String,
    pub updated_at: String,
    pub dismissed_at: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CloseIssueReferenceRecord {
    pub issue: Option<String>,
    pub issue_repository: Option<String>,
    pub actor: Option<String>,
    pub source: String,
    pub created_at: String,
}

/// `PullRequestSerializer#as_json` (`pull_request_serializer.rb:11-34`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullRequestRecord {
    #[serde(rename = "type")]
    pub kind: String,
    pub url: String,
    pub user: Option<String>,
    pub repository: Option<String>,
    pub title: String,
    pub body: Option<String>,
    pub base: BranchRecord,
    pub head: BranchRecord,
    pub assignee: Option<String>,
    pub assignees: Vec<Option<String>>,
    pub milestone: Option<String>,
    pub labels: Vec<Option<String>>,
    pub reactions: Vec<ReactionRecord>,
    pub review_requests: Vec<ReviewRequestRecord>,
    pub close_issue_references: Vec<CloseIssueReferenceRecord>,
    pub work_in_progress: bool,
    pub merged_at: Option<String>,
    pub closed_at: Option<String>,
    pub created_at: String,
    pub merge_commit_sha: Option<String>,
}

/// `PullRequestReviewSerializer#as_json` (`pull_request_review_serializer.rb:11-25`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullRequestReviewRecord {
    #[serde(rename = "type")]
    pub kind: String,
    pub url: String,
    pub pull_request: Option<String>,
    pub user: Option<String>,
    pub body: Option<String>,
    pub head_sha: String,
    pub formatter: Option<String>,
    pub state: String,
    pub reactions: Vec<ReactionRecord>,
    pub created_at: String,
    pub submitted_at: Option<String>,
}

/// `IssueCommentSerializer#as_json` (`issue_comment_serializer.rb:11-33`):
/// `pull_request` or `issue`, never both.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct IssueCommentRecord {
    #[serde(rename = "type")]
    pub kind: String,
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pull_request: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issue: Option<Option<String>>,
    pub user: Option<String>,
    pub body: String,
    pub formatter: Option<String>,
    pub reactions: Vec<ReactionRecord>,
    pub created_at: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseAssetRecord {
    pub user: Option<String>,
    pub name: String,
    pub content_type: String,
    pub size: u64,
    pub guid: String,
    pub state: String,
    pub label: Option<String>,
    pub asset_url: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MentionRecord {
    pub user: Option<String>,
}

/// `ReleaseSerializer#as_json` (`release_serializer.rb:11-32`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseRecord {
    #[serde(rename = "type")]
    pub kind: String,
    pub url: String,
    pub repository: Option<String>,
    pub user: Option<String>,
    pub name: Option<String>,
    pub tag_name: String,
    pub body: Option<String>,
    pub state: String,
    pub pending_tag: Option<String>,
    pub prerelease: bool,
    pub target_commitish: String,
    pub release_assets: Vec<ReleaseAssetRecord>,
    pub reactions: Vec<ReactionRecord>,
    pub published_at: Option<String>,
    pub created_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mentions: Option<Vec<MentionRecord>>,
}

/// `AttachmentSerializer#as_json` (`attachment_serializer.rb:7-19`). The
/// target key is the attachable type (`issue`, `pull_request`,
/// `issue_comment`, `pull_request_review`); exactly one is set.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttachmentRecord {
    #[serde(rename = "type")]
    pub kind: String,
    pub url: String,
    pub legacy_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issue: Option<Option<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pull_request: Option<Option<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issue_comment: Option<Option<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pull_request_review: Option<Option<String>>,
    pub user: Option<String>,
    pub asset_name: String,
    pub asset_content_type: String,
    pub asset_url: String,
    pub created_at: String,
}

/// `schema.json` (`exporter.rb` `write_schema_version_to_archive`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SchemaRecord {
    pub version: String,
    pub gitvault_sha: String,
}
