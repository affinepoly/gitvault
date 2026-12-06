//! What the exporter reads, per model. The read port
//! ([`crate::ports::ExportSource`]) returns these; each has a constructor
//! from the owning domain crate's public type, and carries the columns that
//! type does not (timestamps, profile fields, settings) as plain fields for
//! the adapter to fill. Ids are raw `u64` so the facts do not tie the
//! domain id types of different crates together.

use gitvault_core::ids::RepoId;
use gitvault_core::protection::{BranchProtection, Enforcement};
use gitvault_issues::issue::{Issue, IssueKind};
use gitvault_issues::label::Label;
use gitvault_issues::milestone::{Milestone, MilestoneState};
use gitvault_orgs::{Organization, Team, TeamPrivacy};
use gitvault_pulls::model::PullRequest;
use gitvault_pulls::reviews::{Review, ReviewState};
use gitvault_repos::model::Repository;
use gitvault_timeline::comment::IssueComment;
use gitvault_timeline::reaction::Reaction;
use gitvault_users::{AccountType, EmailRole, EmailState, User, UserEmail};

/// An entry of `user.profile.social_accounts`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SocialAccount {
    pub provider: String,
    pub url: String,
}

/// A user's profile (`profiles` row). `None` on the user when absent.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Profile {
    pub bio: Option<String>,
    pub company: Option<String>,
    /// `profile.blog`.
    pub blog: Option<String>,
    pub location: Option<String>,
    /// `profile.email` (organizations).
    pub email: Option<String>,
    pub social_accounts: Vec<SocialAccount>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EmailFacts {
    pub address: String,
    pub primary: bool,
    pub verified: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanFacts {
    /// `plan.display_name`.
    pub name: String,
    /// `plan.space` in bytes; exported in kilobytes.
    pub space_bytes: u64,
    /// `plan.repos`.
    pub private_repos: u64,
}

/// A user, bot or mannequin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserFacts {
    pub id: u64,
    /// `display_login`.
    pub login: String,
    /// `User.ghost`: has no URL.
    pub ghost: bool,
    /// A mannequin's URL is built from its `source_login`.
    pub mannequin_source_login: Option<String>,
    pub display_name: Option<String>,
    /// `primary_avatar_url`.
    pub avatar_url: String,
    pub profile: Option<Profile>,
    pub emails: Vec<EmailFacts>,
    /// `publicly_visible_email(logged_in: true)`.
    pub public_email: Option<String>,
    /// `StealthEmail.new(user).email`.
    pub stealth_email: String,
    pub plan: Option<PlanFacts>,
    pub created_at: i64,
}

impl UserFacts {
    /// From `gitvault_users`. Profile, avatar, plan and timestamps are not in
    /// that model; the stealth email defaults to
    /// `<id>+<login>@users.noreply.<host>` (`StealthEmail#email`).
    pub fn from_user(user: &User, emails: &[UserEmail], noreply_host: &str) -> Self {
        let primary = emails.iter().find(|e| e.roles.contains(&EmailRole::Primary));
        Self {
            id: user.id.0,
            login: user.login.clone(),
            ghost: user.login == "ghost",
            mannequin_source_login: (user.account_type == AccountType::Mannequin).then(|| user.login.clone()),
            display_name: None,
            avatar_url: String::new(),
            profile: None,
            emails: emails
                .iter()
                .map(|e| EmailFacts {
                    address: e.email.clone(),
                    primary: e.roles.contains(&EmailRole::Primary),
                    verified: e.state == EmailState::Verified,
                })
                .collect(),
            public_email: primary.filter(|e| e.public).map(|e| e.email.clone()),
            stealth_email: format!("{}+{}@users.noreply.{}", user.id.0, user.login, noreply_host),
            plan: None,
            created_at: 0,
        }
    }
}

/// A hook as the serializers show it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WebhookFacts {
    pub url: String,
    pub content_type: String,
    pub events: Vec<String>,
    /// `insecure_ssl == "0"`.
    pub enable_ssl_verification: bool,
    pub active: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OrgMemberFacts {
    pub user_id: u64,
    /// `role_of(user).type`: `admin`, `direct_member`, ...
    pub role: String,
    /// `membership_state_of(user)`.
    pub state: String,
}

/// `member_privileges` (`organization_serializer.rb:101-118`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MemberPrivileges {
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

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LabelTemplate {
    pub name: String,
    pub description: Option<String>,
    pub color: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OrganizationFacts {
    pub id: u64,
    pub login: String,
    pub display_name: Option<String>,
    pub profile: Option<Profile>,
    pub stealth_email: String,
    /// Members ordered by membership creation.
    pub members: Vec<OrgMemberFacts>,
    /// Active hooks only.
    pub webhooks: Vec<WebhookFacts>,
    pub created_at: i64,
    pub member_privileges: MemberPrivileges,
    pub default_new_repo_branch: String,
    pub commit_signoff: bool,
    pub repository_labels: Vec<LabelTemplate>,
}

impl OrganizationFacts {
    /// From `gitvault_orgs`: owners are `admin`, members `direct_member`,
    /// all `active`.
    pub fn from_org(org: &Organization, noreply_host: &str) -> Self {
        Self {
            id: org.id.0,
            login: org.login.clone(),
            display_name: None,
            profile: None,
            stealth_email: format!("{}+{}@users.noreply.{}", org.id.0, org.login, noreply_host),
            members: org
                .members()
                .map(|(u, r)| OrgMemberFacts {
                    user_id: u.0,
                    role: match r {
                        gitvault_orgs::MemberRole::Owner => "admin".into(),
                        gitvault_orgs::MemberRole::Member => "direct_member".into(),
                    },
                    state: "active".into(),
                })
                .collect(),
            webhooks: Vec::new(),
            created_at: 0,
            member_privileges: MemberPrivileges { default_repository_permission: "read".into(), ..Default::default() },
            default_new_repo_branch: "main".into(),
            commit_signoff: false,
            repository_labels: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TeamPermissionFacts {
    pub repository_id: RepoId,
    /// `team.permission_for(repo)`: `pull`, `push`, `admin`, ...
    pub access: String,
    /// `repo.direct_role_for(team)`.
    pub role: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TeamFacts {
    pub id: u64,
    pub org_id: u64,
    pub parent_id: Option<u64>,
    pub name: String,
    pub slug: String,
    pub description: Option<String>,
    /// `secret` or `closed`.
    pub privacy: String,
    pub permissions: Vec<TeamPermissionFacts>,
    /// `(user_id, maintainer?)`.
    pub members: Vec<(u64, bool)>,
    pub created_at: i64,
}

impl TeamFacts {
    pub fn from_team(team: &Team) -> Self {
        Self {
            id: team.id.0,
            org_id: team.org.0,
            parent_id: team.parent.map(|p| p.0),
            name: team.name.clone(),
            slug: team.slug.clone(),
            description: None,
            privacy: match team.privacy {
                TeamPrivacy::Secret => "secret".into(),
                TeamPrivacy::Closed => "closed".into(),
            },
            permissions: Vec::new(),
            members: Vec::new(),
            created_at: 0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LabelFacts {
    pub id: u64,
    pub name: String,
    pub color: String,
    pub description: Option<String>,
    pub created_at: i64,
}

impl LabelFacts {
    pub fn from_label(label: &Label) -> Self {
        Self {
            id: label.id.0,
            name: label.name.clone(),
            color: label.color.clone(),
            description: label.description.clone(),
            created_at: 0,
        }
    }
}

/// `repository.page`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PageFacts {
    pub cname: Option<String>,
    pub https_redirect: bool,
    pub source: Option<String>,
    pub source_ref_name: Option<String>,
    pub source_subdir: Option<String>,
    pub is_public: bool,
    pub subdomain: Option<String>,
    pub parent_domain: Option<String>,
    pub build_type: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PublicKeyFacts {
    pub title: String,
    pub key: String,
    pub read_only: bool,
    pub fingerprint: String,
    pub created_at: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SecurityAndAnalysis {
    pub dependency_graph: bool,
    pub vulnerability_alerts: bool,
    pub vulnerability_updates: bool,
    pub advanced_security: bool,
    pub token_scanning: bool,
    pub token_scanning_push_protection: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AutolinkFacts {
    pub key_prefix: String,
    pub url_template: String,
    pub is_alphanumeric: bool,
}

/// `general_settings` (`repository_serializer.rb:210-224`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GeneralSettings {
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

/// `actions_general_settings` (`repository_serializer.rb:226-236`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ActionsGeneralSettings {
    pub actions_disabled: bool,
    pub allows_all_actions: bool,
    pub allows_local_actions_only: bool,
    pub allows_gitvault_owned_actions: bool,
    pub allows_verified_actions: bool,
    pub allows_specific_actions_patterns: bool,
    pub patterns: Vec<String>,
}

/// `repository_topic.migration_attributes`, with user and repository ids.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TopicFacts {
    pub name: String,
    pub creator_id: Option<u64>,
    pub state: String,
    pub created_at: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepositoryFacts {
    pub repo: Repository,
    pub labels: Vec<LabelFacts>,
    /// `(user_id, access_level_for(member))`.
    pub collaborators: Vec<(u64, String)>,
    pub wiki_exists: bool,
    pub webhooks: Vec<WebhookFacts>,
    pub page: Option<PageFacts>,
    pub public_keys: Vec<PublicKeyFacts>,
    pub topics: Vec<TopicFacts>,
    pub security_and_analysis: SecurityAndAnalysis,
    pub autolinks: Vec<AutolinkFacts>,
    pub general_settings: GeneralSettings,
    pub actions_general_settings: ActionsGeneralSettings,
    /// `Some` when `GitVault.anonymous_git_access_enabled?`.
    pub anonymous_access_enabled: Option<bool>,
}

impl RepositoryFacts {
    pub fn from_repo(repo: Repository) -> Self {
        let general_settings = GeneralSettings {
            template: repo.is_template,
            projects: repo.has_projects,
            merge_commit: true,
            squash_merge: true,
            rebase_merge: true,
            ..Default::default()
        };
        Self {
            repo,
            labels: Vec::new(),
            collaborators: Vec::new(),
            wiki_exists: false,
            webhooks: Vec::new(),
            page: None,
            public_keys: Vec::new(),
            topics: Vec::new(),
            security_and_analysis: SecurityAndAnalysis::default(),
            autolinks: Vec::new(),
            general_settings,
            actions_general_settings: ActionsGeneralSettings::default(),
            anonymous_access_enabled: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MilestoneFacts {
    pub id: u64,
    pub repo: RepoId,
    pub number: u64,
    pub created_by: Option<u64>,
    pub title: String,
    pub description: Option<String>,
    /// `open` or `closed`.
    pub state: String,
    /// Unix seconds of the due date (midnight UTC).
    pub due_on: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
    pub closed_at: Option<i64>,
}

impl MilestoneFacts {
    pub fn from_milestone(m: &Milestone) -> Self {
        Self {
            id: m.id.0,
            repo: m.repo,
            number: m.number,
            created_by: Some(m.created_by.0),
            title: m.title.clone(),
            description: m.description.clone(),
            state: match m.state {
                MilestoneState::Open => "open".into(),
                MilestoneState::Closed => "closed".into(),
            },
            due_on: m.due_on.map(|d| days_from_civil(d.year as i64, d.month as i64, d.day as i64) * 86_400),
            created_at: 0,
            updated_at: 0,
            closed_at: None,
        }
    }
}

/// Days since 1970-01-01 for a civil date (Howard Hinnant's algorithm).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// A reaction (`reaction.user`, `content`, `subject_type`, `created_at`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReactionFacts {
    pub user_id: u64,
    pub content: String,
    pub subject_type: String,
    pub created_at: i64,
}

impl ReactionFacts {
    pub fn from_reaction(r: &Reaction) -> Self {
        Self {
            user_id: r.user_id.0,
            content: r.emotion.content().into(),
            subject_type: match r.subject {
                gitvault_timeline::reaction::ReactionSubject::Issue(_) => "Issue".into(),
                gitvault_timeline::reaction::ReactionSubject::IssueComment(_) => "IssueComment".into(),
            },
            created_at: r.created_at.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IssueFacts {
    pub id: u64,
    pub repo: RepoId,
    pub number: u64,
    /// The pull request this issue backs, if any.
    pub pull_request_id: Option<u64>,
    pub user_id: Option<u64>,
    pub title: String,
    pub body: Option<String>,
    pub assignees: Vec<u64>,
    pub milestone_id: Option<u64>,
    pub label_ids: Vec<u64>,
    pub reactions: Vec<ReactionFacts>,
    pub closed_at: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
}

impl IssueFacts {
    pub fn from_issue(i: &Issue) -> Self {
        Self {
            id: i.id.0,
            repo: i.repo,
            number: i.number.0,
            pull_request_id: match i.kind {
                IssueKind::Issue => None,
                IssueKind::PullRequest(p) => Some(p.0),
            },
            user_id: Some(i.author.0),
            title: i.title.clone(),
            body: i.body.clone(),
            assignees: i.assignees.iter().map(|u| u.0).collect(),
            milestone_id: i.milestone.map(|m| m.0),
            label_ids: i.labels.iter().map(|l| l.0).collect(),
            reactions: Vec::new(),
            closed_at: None,
            created_at: 0,
            updated_at: 0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BranchFacts {
    /// `display_*_ref_name`.
    pub ref_name: String,
    pub sha: String,
    pub user_id: Option<u64>,
    pub repo_id: Option<RepoId>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReviewRequestFacts {
    /// `User` or `Team`.
    pub reviewer_type: String,
    pub reviewer_id: u64,
    pub created_at: i64,
    pub updated_at: i64,
    pub dismissed_at: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CloseIssueReferenceFacts {
    pub issue_id: u64,
    pub issue_repo: RepoId,
    pub source: String,
    pub created_at: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PullRequestFacts {
    pub id: u64,
    /// The backing issue row: assignees, milestone, labels, reactions.
    pub issue: IssueFacts,
    pub base: BranchFacts,
    pub head: BranchFacts,
    pub review_requests: Vec<ReviewRequestFacts>,
    pub close_issue_references: Vec<CloseIssueReferenceFacts>,
    pub work_in_progress: bool,
    pub merged_at: Option<i64>,
    pub merge_commit_sha: Option<String>,
}

impl PullRequestFacts {
    /// From `gitvault_pulls` and the backing issue. Branch owners come from
    /// the repositories; `base.user_id`/`head.user_id` are left for the
    /// adapter.
    pub fn from_pull(pr: &PullRequest, issue: IssueFacts) -> Self {
        Self {
            id: pr.id.0,
            base: BranchFacts {
                ref_name: pr.base.ref_name.clone(),
                sha: pr.base.sha.as_str().to_owned(),
                user_id: None,
                repo_id: pr.base.repo,
            },
            head: BranchFacts {
                ref_name: pr.head.ref_name.clone(),
                sha: pr.head.sha.as_str().to_owned(),
                user_id: None,
                repo_id: pr.head.repo,
            },
            issue,
            review_requests: Vec::new(),
            close_issue_references: Vec::new(),
            work_in_progress: pr.is_draft(),
            merged_at: None,
            merge_commit_sha: pr.merge_commit_sha.as_ref().map(|o| o.as_str().to_owned()),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReviewFacts {
    pub id: u64,
    pub pull_request_id: u64,
    pub user_id: Option<u64>,
    pub body: Option<String>,
    pub head_sha: String,
    pub formatter: Option<String>,
    /// `pending`, `commented`, `approved`, `changes_requested`, `dismissed`.
    pub state: String,
    pub reactions: Vec<ReactionFacts>,
    pub created_at: i64,
    pub submitted_at: Option<i64>,
}

impl ReviewFacts {
    pub fn from_review(r: &Review) -> Self {
        Self {
            id: r.id.0,
            pull_request_id: r.pull.0,
            user_id: Some(r.user.0),
            body: r.body.clone(),
            head_sha: r.head_sha.as_str().to_owned(),
            formatter: None,
            state: match r.state {
                ReviewState::Pending => "pending",
                ReviewState::Commented => "commented",
                ReviewState::ChangesRequested => "changes_requested",
                ReviewState::Approved => "approved",
                ReviewState::Dismissed => "dismissed",
            }
            .into(),
            reactions: Vec::new(),
            created_at: 0,
            submitted_at: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IssueCommentFacts {
    pub id: u64,
    pub issue_id: u64,
    pub user_id: Option<u64>,
    pub body: String,
    pub formatter: Option<String>,
    pub reactions: Vec<ReactionFacts>,
    pub created_at: i64,
}

impl IssueCommentFacts {
    pub fn from_comment(c: &IssueComment) -> Self {
        Self {
            id: c.id.0,
            issue_id: c.issue_id.0,
            user_id: c.user_id.map(|u| u.0),
            body: c.body.clone(),
            formatter: None,
            reactions: Vec::new(),
            created_at: c.created_at.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReleaseAssetFacts {
    pub uploader_id: Option<u64>,
    pub name: String,
    pub content_type: String,
    pub size: u64,
    pub guid: String,
    pub state: String,
    pub label: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReleaseFacts {
    pub id: u64,
    pub repo: RepoId,
    pub author_id: Option<u64>,
    pub name: Option<String>,
    pub tag_name: String,
    pub body: Option<String>,
    /// `draft` or `published`.
    pub state: String,
    pub pending_tag: Option<String>,
    pub prerelease: bool,
    pub target_commitish: String,
    /// Uploaded assets only.
    pub assets: Vec<ReleaseAssetFacts>,
    pub reactions: Vec<ReactionFacts>,
    /// `Some` with the `import_export_release_mentions` flag.
    pub mention_user_ids: Option<Vec<u64>>,
    pub published_at: Option<i64>,
    pub created_at: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProtectedBranchFacts {
    pub id: u64,
    pub repo: Option<RepoId>,
    pub name: String,
    pub creator_id: Option<u64>,
    pub admin_enforced: bool,
    /// `LEVELS` integer (0 off, 1 non_admins, 2 everyone).
    pub block_deletions_enforcement_level: u8,
    pub block_force_pushes_enforcement_level: u8,
    pub dismiss_stale_reviews_on_push: bool,
    /// Rails enum name: `off`, `non_admins`, `everyone`.
    pub pull_request_reviews_enforcement_level: String,
    pub require_code_owner_review: bool,
    pub required_status_checks_enforcement_level: String,
    pub strict_required_status_checks_policy: bool,
    pub authorized_actors_only: bool,
    pub authorized_user_ids: Vec<u64>,
    pub authorized_team_ids: Vec<u64>,
    pub dismissal_restricted_user_ids: Vec<u64>,
    pub dismissal_restricted_team_ids: Vec<u64>,
    pub required_status_checks: Vec<String>,
    pub required_approving_review_count: u32,
    pub requires_commit_signatures: bool,
    pub requires_linear_history: bool,
    pub blocks_creations: bool,
    pub restricts_review_dismissals: bool,
    pub requires_review_thread_resolution: bool,
    pub require_last_push_approval: bool,
}

fn level_name(e: Option<Enforcement>) -> String {
    match e {
        None => "off",
        Some(Enforcement::NonAdmins) => "non_admins",
        Some(Enforcement::Everyone) => "everyone",
    }
    .into()
}

impl ProtectedBranchFacts {
    /// From the classic protection in `gitvault_core`. Review settings that
    /// model does not carry stay at their column defaults.
    pub fn from_protection(repo: RepoId, p: &BranchProtection) -> Self {
        let mut users: Vec<u64> = p.authorized_actors.iter().flatten().copied().collect();
        users.sort_unstable();
        let block_force = if p.block_force_pushes.is_some() { 2 } else { 0 };
        let pr_level = p.pull_request.as_ref().map(|r| r.enforcement);
        let checks = p.required_status_checks.as_ref();
        Self {
            id: p.id,
            repo: Some(repo),
            name: p.pattern.clone(),
            creator_id: None,
            admin_enforced: false,
            block_deletions_enforcement_level: if p.block_deletions { 2 } else { 0 },
            block_force_pushes_enforcement_level: block_force,
            dismiss_stale_reviews_on_push: false,
            pull_request_reviews_enforcement_level: level_name(pr_level),
            require_code_owner_review: false,
            required_status_checks_enforcement_level: level_name(checks.map(|c| c.0)),
            strict_required_status_checks_policy: p.strict_required_status_checks,
            authorized_actors_only: p.authorized_actors.is_some(),
            authorized_user_ids: users,
            authorized_team_ids: Vec::new(),
            dismissal_restricted_user_ids: Vec::new(),
            dismissal_restricted_team_ids: Vec::new(),
            required_status_checks: checks.map(|c| c.1.clone()).unwrap_or_default(),
            required_approving_review_count: if pr_level.is_some() { 1 } else { 0 },
            requires_commit_signatures: p.required_signatures.is_some(),
            requires_linear_history: p.required_linear_history.is_some(),
            blocks_creations: p.create_protected,
            restricts_review_dismissals: false,
            requires_review_thread_resolution: p.required_review_thread_resolution.is_some(),
            require_last_push_approval: false,
        }
    }

    /// `pull_request_reviews_enabled?`.
    pub fn requires_approving_reviews(&self) -> bool {
        self.pull_request_reviews_enforcement_level != "off"
    }

    /// `required_status_checks_enabled?`.
    pub fn requires_status_checks(&self) -> bool {
        self.required_status_checks_enforcement_level != "off"
    }
}

/// What an attachment hangs off (`attachable_type`, with `pull_request`
/// when the issue backs a pull request).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AttachmentTarget {
    Issue(u64),
    IssueComment(u64),
    PullRequestReview(u64),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AttachmentFacts {
    pub id: u64,
    pub target: AttachmentTarget,
    pub attacher_id: Option<u64>,
    /// `asset.storage_external_url`: the attachment's URL.
    pub url: String,
    /// `asset.legacy_storage_external_url`.
    pub legacy_url: Option<String>,
    pub asset_guid: String,
    pub asset_name: String,
    pub asset_content_type: String,
    pub created_at: i64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_days() {
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(days_from_civil(2024, 2, 29) * 86_400, 1_709_164_800);
    }
}
