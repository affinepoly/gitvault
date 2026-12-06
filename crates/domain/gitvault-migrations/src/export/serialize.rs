//! Facts to archive records: the `as_json` of each serializer, with
//! associations turned into URLs through [`UrlIndex`] (the role of
//! `ModelUrlService#url_for_model` during an export).

use std::collections::HashMap;

use gitvault_core::ids::RepoId;

use crate::export::facts::*;
use crate::export::records::*;
use crate::migration::Owner;
use crate::urls::{json_time, xmlschema, ModelUrls};

/// Everything the serializers read beyond the model itself.
#[derive(Clone, Debug)]
pub struct SerializeContext {
    pub urls: ModelUrls,
    /// The migration owner (`options[:owner]`).
    pub owner: Owner,
    /// `actor_can_admin?` on the owner: the actor may see the owner's
    /// personal data, organization members and hooks.
    pub actor_can_admin_owner: bool,
    pub org_metadata_only: bool,
}

/// Model id to URL, for everything in the export.
#[derive(Clone, Debug, Default)]
pub struct UrlIndex {
    pub users: HashMap<u64, Option<String>>,
    pub orgs: HashMap<u64, String>,
    pub org_logins: HashMap<u64, String>,
    pub teams: HashMap<u64, String>,
    pub repos: HashMap<RepoId, String>,
    pub issues: HashMap<u64, String>,
    pub pulls: HashMap<u64, String>,
    pub milestones: HashMap<u64, String>,
    pub labels: HashMap<u64, String>,
    pub comments: HashMap<u64, String>,
    pub reviews: HashMap<u64, String>,
}

impl UrlIndex {
    /// An account URL: users first, then organizations (both are `User`
    /// rows in legacy).
    pub fn user(&self, id: Option<u64>) -> Option<String> {
        let id = id?;
        match self.users.get(&id) {
            Some(u) => u.clone(),
            None => self.orgs.get(&id).cloned(),
        }
    }
    pub fn repo(&self, id: Option<RepoId>) -> Option<String> {
        self.repos.get(&id?).cloned()
    }
    pub fn team(&self, id: u64) -> Option<String> {
        self.teams.get(&id).cloned()
    }
}

fn opt_time(t: Option<i64>) -> Option<String> {
    t.map(xmlschema)
}

fn webhooks(hooks: &[WebhookFacts]) -> Vec<WebhookRecord> {
    hooks
        .iter()
        .map(|h| WebhookRecord {
            payload_url: h.url.clone(),
            content_type: h.content_type.clone(),
            event_types: h.events.clone(),
            enable_ssl_verification: h.enable_ssl_verification,
            active: h.active,
        })
        .collect()
}

/// Reactions; `json_ms` is the raw `Time#as_json` form (issues, comments,
/// reviews); releases use `time()`.
fn reactions(idx: &UrlIndex, rs: &[ReactionFacts], json_ms: bool) -> Vec<ReactionRecord> {
    rs.iter()
        .map(|r| ReactionRecord {
            user: idx.user(Some(r.user_id)),
            content: r.content.clone(),
            subject_type: r.subject_type.clone(),
            created_at: if json_ms { json_time(r.created_at) } else { xmlschema(r.created_at) },
        })
        .collect()
}

/// `UserSerializer`. Personal data (all emails, plan) only for the owner
/// when the actor can administer it (`should_serialize_personal_data?`).
pub fn user(ctx: &SerializeContext, idx: &UrlIndex, u: &UserFacts) -> UserRecord {
    let personal = u.id == ctx.owner.id && ctx.actor_can_admin_owner;
    let p = u.profile.as_ref();
    UserRecord {
        kind: "user".into(),
        url: idx.users.get(&u.id).cloned().flatten(),
        avatar_url: u.avatar_url.clone(),
        login: u.login.clone(),
        name: u.display_name.clone(),
        bio: p.and_then(|p| p.bio.clone()),
        company: p.and_then(|p| p.company.clone()),
        website: p.and_then(|p| p.blog.clone()),
        location: p.and_then(|p| p.location.clone()),
        emails: if personal {
            u.emails
                .iter()
                .map(|e| EmailRecord { address: e.address.clone(), primary: e.primary, verified: e.verified })
                .collect()
        } else {
            vec![EmailRecord {
                address: u.public_email.clone().unwrap_or_else(|| u.stealth_email.clone()),
                primary: true,
                verified: true,
            }]
        },
        social_accounts: p
            .map(|p| {
                p.social_accounts
                    .iter()
                    .map(|s| SocialAccountRecord { provider: s.provider.clone(), url: s.url.clone() })
                    .collect()
            })
            .unwrap_or_default(),
        billing_plan: if personal {
            u.plan.as_ref().map(|pl| BillingPlanRecord {
                name: pl.name.clone(),
                space: pl.space_bytes / 1024,
                private_repos: pl.private_repos,
            })
        } else {
            None
        },
        created_at: xmlschema(u.created_at),
    }
}

/// `OrganizationSerializer`.
pub fn organization(ctx: &SerializeContext, idx: &UrlIndex, o: &OrganizationFacts) -> OrganizationRecord {
    let admin = ctx.actor_can_admin_owner && o.id == ctx.owner.id;
    let p = o.profile.as_ref();
    let mp = &o.member_privileges;
    OrganizationRecord {
        kind: "organization".into(),
        url: idx.orgs.get(&o.id).cloned(),
        login: o.login.clone(),
        name: o.display_name.clone(),
        description: p.and_then(|p| p.bio.clone()),
        website: p.and_then(|p| p.blog.clone()),
        location: p.and_then(|p| p.location.clone()),
        email: p
            .and_then(|p| p.email.clone())
            .filter(|e| !e.trim().is_empty())
            .unwrap_or_else(|| o.stealth_email.clone()),
        members: if !admin || ctx.org_metadata_only {
            Vec::new()
        } else {
            o.members
                .iter()
                .map(|m| OrgMemberRecord { user: idx.user(Some(m.user_id)), role: m.role.clone(), state: m.state.clone() })
                .collect()
        },
        owners_team: None,
        webhooks: if admin { webhooks(&o.webhooks) } else { Vec::new() },
        created_at: xmlschema(o.created_at),
        member_privileges: MemberPrivilegesRecord {
            default_repository_permission: mp.default_repository_permission.clone(),
            members_can_create_public_repositories: mp.members_can_create_public_repositories,
            members_can_create_private_repositories: mp.members_can_create_private_repositories,
            members_can_create_internal_repositories: mp.members_can_create_internal_repositories,
            members_can_invite_outside_collaborators: mp.members_can_invite_outside_collaborators,
            allows_private_repository_forking: mp.allows_private_repository_forking,
            members_can_create_pages: mp.members_can_create_pages,
            members_can_change_repo_visibility: mp.members_can_change_repo_visibility,
            members_can_delete_repositories: mp.members_can_delete_repositories,
            members_can_delete_issues: mp.members_can_delete_issues,
            display_commenter_full_name_setting_enabled: mp.display_commenter_full_name_setting_enabled,
            readers_can_create_discussions: mp.readers_can_create_discussions,
            members_can_create_teams: mp.members_can_create_teams,
            members_can_view_dependency_insights: mp.members_can_view_dependency_insights,
        },
        repository_defaults: RepositoryDefaultsRecord {
            repository_default_branch: o.default_new_repo_branch.clone(),
            commit_signoff: o.commit_signoff,
            repository_labels: o
                .repository_labels
                .iter()
                .map(|l| LabelTemplateRecord { name: l.name.clone(), description: l.description.clone(), color: l.color.clone() })
                .collect(),
        },
    }
}

/// `TeamSerializer`.
pub fn team(ctx: &SerializeContext, idx: &UrlIndex, t: &TeamFacts) -> TeamRecord {
    TeamRecord {
        kind: "team".into(),
        url: idx.team(t.id),
        organization: idx.orgs.get(&t.org_id).cloned(),
        parent_team: t.parent_id.and_then(|p| idx.team(p)),
        name: t.name.clone(),
        description: t.description.clone(),
        privacy: t.privacy.clone(),
        permissions: t
            .permissions
            .iter()
            .map(|p| TeamPermissionRecord { repository: idx.repo(Some(p.repository_id)), access: p.access.clone(), role: p.role.clone() })
            .collect(),
        members: if ctx.org_metadata_only {
            Vec::new()
        } else {
            t.members
                .iter()
                .map(|(u, maintainer)| TeamMemberRecord {
                    user: idx.user(Some(*u)),
                    role: if *maintainer { "maintainer" } else { "member" }.into(),
                })
                .collect()
        },
        created_at: xmlschema(t.created_at),
    }
}

/// `git_url`/`wiki_url`: `tarball://root/repositories/<owner>/<name>.git`.
pub fn git_url(owner: &str, name: &str, wiki: bool) -> String {
    format!("tarball://root/repositories/{owner}/{name}{}.git", if wiki { ".wiki" } else { "" })
}

/// `RepositorySerializer` (full form).
pub fn repository(idx: &UrlIndex, f: &RepositoryFacts) -> RepositoryRecord {
    let r = &f.repo;
    let url = idx.repo(Some(r.id)).unwrap_or_default();
    let g = &f.general_settings;
    let a = &f.actions_general_settings;
    let s = &f.security_and_analysis;
    RepositoryRecord {
        kind: "repository".into(),
        url: url.clone(),
        owner: idx.user(Some(r.owner_id)),
        name: r.name.clone(),
        description: r.description.clone(),
        website: r.homepage.clone(),
        private: r.visibility.is_private(),
        has_issues: r.has_issues,
        has_wiki: r.has_wiki,
        has_downloads: true,
        is_archived: r.archived,
        labels: f
            .labels
            .iter()
            .map(|l| RepoLabelRecord {
                url: ModelUrls::label(&url, &l.name),
                name: l.name.clone(),
                color: l.color.clone(),
                description: l.description.clone(),
                created_at: xmlschema(l.created_at),
            })
            .collect(),
        collaborators: f
            .collaborators
            .iter()
            .map(|(u, perm)| CollaboratorRecord { user: idx.user(Some(*u)), permission: perm.clone() })
            .collect(),
        created_at: xmlschema(r.created_at),
        git_url: git_url(&r.owner_login, &r.name, false),
        default_branch: r.default_branch.clone(),
        webhooks: webhooks(&f.webhooks),
        page: f.page.as_ref().map(|p| PageRecord {
            cname: p.cname.clone(),
            https_redirect: p.https_redirect,
            source: p.source.clone(),
            source_ref_name: p.source_ref_name.clone(),
            source_subdir: p.source_subdir.clone(),
            is_public: p.is_public,
            subdomain: p.subdomain.clone(),
            parent_domain: p.parent_domain.clone(),
            theme: None,
            build_type: p.build_type.clone(),
        }),
        public_keys: f
            .public_keys
            .iter()
            .map(|k| PublicKeyRecord {
                title: k.title.clone(),
                key: k.key.clone(),
                read_only: k.read_only,
                fingerprint: k.fingerprint.clone(),
                created_at: xmlschema(k.created_at),
            })
            .collect(),
        repository_topics: f
            .topics
            .iter()
            .map(|t| TopicRecord {
                name: t.name.clone(),
                creator: idx.user(t.creator_id),
                repository: Some(url.clone()),
                state: t.state.clone(),
                created_at: xmlschema(t.created_at),
            })
            .collect(),
        security_and_analysis: SecurityAndAnalysisRecord {
            dependency_graph: s.dependency_graph,
            vulnerability_alerts: s.vulnerability_alerts,
            vulnerability_updates: s.vulnerability_updates,
            advanced_security: s.advanced_security,
            token_scanning: s.token_scanning,
            token_scanning_push_protection: s.token_scanning_push_protection,
        },
        autolinks: f
            .autolinks
            .iter()
            .map(|k| AutolinkRecord { key_prefix: k.key_prefix.clone(), url_template: k.url_template.clone(), is_alphanumeric: k.is_alphanumeric })
            .collect(),
        general_settings: GeneralSettingsRecord {
            template: g.template,
            allow_forking: g.allow_forking,
            sponsorships: g.sponsorships,
            projects: g.projects,
            discussions: g.discussions,
            merge_commit: g.merge_commit,
            squash_merge: g.squash_merge,
            rebase_merge: g.rebase_merge,
            auto_merge: g.auto_merge,
            delete_branch_heads: g.delete_branch_heads,
            update_branch: g.update_branch,
            git_lfs_in_archives: g.git_lfs_in_archives,
        },
        actions_general_settings: ActionsGeneralSettingsRecord {
            actions_disabled: a.actions_disabled,
            allows_all_actions: a.allows_all_actions,
            allows_local_actions_only: a.allows_local_actions_only,
            allows_gitvault_owned_actions: a.allows_gitvault_owned_actions,
            allows_verified_actions: a.allows_verified_actions,
            allows_specific_actions_patterns: a.allows_specific_actions_patterns,
            patterns: a.patterns.clone(),
        },
        wiki_url: (r.has_wiki && f.wiki_exists).then(|| git_url(&r.owner_login, &r.name, true)),
        anonymous_access_enabled: f.anonymous_access_enabled,
    }
}

/// The `org_metadata_only` repository.
pub fn repository_stub(idx: &UrlIndex, f: &RepositoryFacts) -> RepositoryStubRecord {
    RepositoryStubRecord { kind: "repository".into(), url: idx.repo(Some(f.repo.id)).unwrap_or_default(), name: f.repo.name.clone() }
}

/// `ProtectedBranchSerializer`.
pub fn protected_branch(idx: &UrlIndex, p: &ProtectedBranchFacts) -> ProtectedBranchRecord {
    let repo_url = idx.repo(p.repo);
    let users = |ids: &[u64]| ids.iter().map(|u| idx.user(Some(*u))).collect();
    let teams = |ids: &[u64]| ids.iter().map(|t| idx.team(*t)).collect();
    ProtectedBranchRecord {
        kind: "protected_branch".into(),
        name: p.name.clone(),
        url: repo_url.as_deref().map(|r| ModelUrls::protected_branch(r, &p.name)),
        creator_url: idx.user(p.creator_id),
        repository_url: repo_url.clone(),
        admin_enforced: p.admin_enforced,
        block_deletions_enforcement_level: p.block_deletions_enforcement_level,
        block_force_pushes_enforcement_level: p.block_force_pushes_enforcement_level,
        dismiss_stale_reviews_on_push: p.dismiss_stale_reviews_on_push,
        pull_request_reviews_enforcement_level: p.pull_request_reviews_enforcement_level.clone(),
        require_code_owner_review: p.require_code_owner_review,
        required_status_checks_enforcement_level: p.required_status_checks_enforcement_level.clone(),
        strict_required_status_checks_policy: p.strict_required_status_checks_policy,
        authorized_actors_only: p.authorized_actors_only,
        authorized_user_urls: users(&p.authorized_user_ids),
        authorized_team_urls: teams(&p.authorized_team_ids),
        dismissal_restricted_user_urls: users(&p.dismissal_restricted_user_ids),
        dismissal_restricted_team_urls: teams(&p.dismissal_restricted_team_ids),
        required_status_checks: p.required_status_checks.clone(),
        requires_approving_reviews: p.requires_approving_reviews(),
        required_approving_review_count: p.required_approving_review_count,
        requires_commit_signatures: p.requires_commit_signatures,
        requires_linear_history: p.requires_linear_history,
        blocks_creations: p.blocks_creations,
        allows_force_pushes: p.block_force_pushes_enforcement_level == 0,
        allows_deletions: p.block_deletions_enforcement_level == 0,
        requires_status_checks: p.requires_status_checks(),
        restricts_review_dismissals: p.restricts_review_dismissals,
        requires_review_thread_resolution: p.requires_review_thread_resolution,
        require_last_push_approval: p.require_last_push_approval,
    }
}

/// `MilestoneSerializer`.
pub fn milestone(idx: &UrlIndex, m: &MilestoneFacts) -> MilestoneRecord {
    MilestoneRecord {
        kind: "milestone".into(),
        url: idx.milestones.get(&m.id).cloned().unwrap_or_default(),
        repository: idx.repo(Some(m.repo)),
        user: idx.user(m.created_by),
        title: m.title.clone(),
        description: m.description.clone(),
        state: m.state.clone(),
        due_on: opt_time(m.due_on),
        created_at: xmlschema(m.created_at),
        updated_at: xmlschema(m.updated_at),
        closed_at: opt_time(m.closed_at),
    }
}

fn issue_refs(idx: &UrlIndex, i: &IssueFacts) -> (Vec<Option<String>>, Option<String>, Vec<Option<String>>) {
    let assignees: Vec<Option<String>> = i.assignees.iter().map(|u| idx.user(Some(*u))).collect();
    let milestone = i.milestone_id.and_then(|m| idx.milestones.get(&m).cloned());
    let labels = i.label_ids.iter().map(|l| idx.labels.get(l).cloned()).collect();
    (assignees, milestone, labels)
}

/// `IssueSerializer`.
pub fn issue(idx: &UrlIndex, i: &IssueFacts) -> IssueRecord {
    let (assignees, milestone, labels) = issue_refs(idx, i);
    IssueRecord {
        kind: "issue".into(),
        url: idx.issues.get(&i.id).cloned().unwrap_or_default(),
        repository: idx.repo(Some(i.repo)),
        user: idx.user(i.user_id),
        title: i.title.clone(),
        body: i.body.clone(),
        assignee: assignees.first().cloned().flatten(),
        assignees,
        milestone,
        labels,
        reactions: reactions(idx, &i.reactions, true),
        closed_at: opt_time(i.closed_at),
        created_at: xmlschema(i.created_at),
        updated_at: xmlschema(i.updated_at),
    }
}

/// `PullRequestSerializer`.
pub fn pull_request(idx: &UrlIndex, p: &PullRequestFacts) -> PullRequestRecord {
    let i = &p.issue;
    let (assignees, milestone, labels) = issue_refs(idx, i);
    let branch = |b: &BranchFacts| BranchRecord {
        ref_name: b.ref_name.clone(),
        sha: b.sha.clone(),
        user: idx.user(b.user_id),
        repo: idx.repo(b.repo_id),
    };
    PullRequestRecord {
        kind: "pull_request".into(),
        url: idx.pulls.get(&p.id).cloned().unwrap_or_default(),
        user: idx.user(i.user_id),
        repository: idx.repo(Some(i.repo)),
        title: i.title.clone(),
        body: i.body.clone(),
        base: branch(&p.base),
        head: branch(&p.head),
        assignee: assignees.first().cloned().flatten(),
        assignees,
        milestone,
        labels,
        reactions: reactions(idx, &i.reactions, true),
        review_requests: p
            .review_requests
            .iter()
            .map(|r| ReviewRequestRecord {
                reviewer: if r.reviewer_type == "Team" { idx.team(r.reviewer_id) } else { idx.user(Some(r.reviewer_id)) },
                reviewer_type: r.reviewer_type.clone(),
                created_at: xmlschema(r.created_at),
                updated_at: xmlschema(r.updated_at),
                dismissed_at: opt_time(r.dismissed_at),
            })
            .collect(),
        close_issue_references: p
            .close_issue_references
            .iter()
            .map(|c| CloseIssueReferenceRecord {
                issue: idx.issues.get(&c.issue_id).cloned(),
                issue_repository: idx.repo(Some(c.issue_repo)),
                actor: idx.user(i.user_id),
                source: c.source.clone(),
                created_at: xmlschema(c.created_at),
            })
            .collect(),
        work_in_progress: p.work_in_progress,
        merged_at: opt_time(p.merged_at),
        closed_at: opt_time(i.closed_at),
        created_at: xmlschema(i.created_at),
        merge_commit_sha: p.merge_commit_sha.clone(),
    }
}

/// `PullRequestReviewSerializer`.
pub fn review(idx: &UrlIndex, r: &ReviewFacts) -> PullRequestReviewRecord {
    PullRequestReviewRecord {
        kind: "pull_request_review".into(),
        url: idx.reviews.get(&r.id).cloned().unwrap_or_default(),
        pull_request: idx.pulls.get(&r.pull_request_id).cloned(),
        user: idx.user(r.user_id),
        body: r.body.clone(),
        head_sha: r.head_sha.clone(),
        formatter: r.formatter.clone(),
        state: r.state.clone(),
        reactions: reactions(idx, &r.reactions, true),
        created_at: xmlschema(r.created_at),
        submitted_at: opt_time(r.submitted_at),
    }
}

/// `IssueCommentSerializer`. `pull_request_of` maps an issue id to the pull
/// request it backs.
pub fn issue_comment(idx: &UrlIndex, pull_request_of: &HashMap<u64, u64>, c: &IssueCommentFacts) -> IssueCommentRecord {
    let pr = pull_request_of.get(&c.issue_id).and_then(|p| idx.pulls.get(p).cloned());
    IssueCommentRecord {
        kind: "issue_comment".into(),
        url: idx.comments.get(&c.id).cloned().unwrap_or_default(),
        issue: if pr.is_none() { Some(idx.issues.get(&c.issue_id).cloned()) } else { None },
        pull_request: pr,
        user: idx.user(c.user_id),
        body: c.body.clone(),
        formatter: c.formatter.clone(),
        reactions: reactions(idx, &c.reactions, true),
        created_at: xmlschema(c.created_at),
    }
}

/// `ReleaseSerializer`.
pub fn release(idx: &UrlIndex, r: &ReleaseFacts) -> ReleaseRecord {
    let repo_url = idx.repo(Some(r.repo));
    ReleaseRecord {
        kind: "release".into(),
        url: repo_url.as_deref().map(|u| ModelUrls::release(u, &r.tag_name)).unwrap_or_default(),
        repository: repo_url,
        user: idx.user(r.author_id),
        name: r.name.clone(),
        tag_name: r.tag_name.clone(),
        body: r.body.clone(),
        state: r.state.clone(),
        pending_tag: r.pending_tag.clone(),
        prerelease: r.prerelease,
        target_commitish: r.target_commitish.clone(),
        release_assets: r
            .assets
            .iter()
            .map(|a| ReleaseAssetRecord {
                user: idx.user(a.uploader_id),
                name: a.name.clone(),
                content_type: a.content_type.clone(),
                size: a.size,
                guid: a.guid.clone(),
                state: a.state.clone(),
                label: a.label.clone(),
                asset_url: format!("tarball://root/releases/{}/{}", a.guid, a.name),
            })
            .collect(),
        reactions: reactions(idx, &r.reactions, false),
        published_at: opt_time(r.published_at),
        created_at: xmlschema(r.created_at),
        mentions: r
            .mention_user_ids
            .as_ref()
            .map(|ids| ids.iter().map(|u| MentionRecord { user: idx.user(Some(*u)) }).collect()),
    }
}

/// `AttachmentSerializer`.
pub fn attachment(idx: &UrlIndex, pull_request_of: &HashMap<u64, u64>, a: &AttachmentFacts) -> AttachmentRecord {
    let mut rec = AttachmentRecord {
        kind: "attachment".into(),
        url: a.url.clone(),
        legacy_url: a.legacy_url.clone(),
        issue: None,
        pull_request: None,
        issue_comment: None,
        pull_request_review: None,
        user: idx.user(a.attacher_id),
        asset_name: a.asset_name.clone(),
        asset_content_type: a.asset_content_type.clone(),
        asset_url: format!("tarball://root/attachments/{}/{}", a.asset_guid, a.asset_name),
        created_at: xmlschema(a.created_at),
    };
    match a.target {
        AttachmentTarget::Issue(id) => match pull_request_of.get(&id) {
            Some(pr) => rec.pull_request = Some(idx.pulls.get(pr).cloned()),
            None => rec.issue = Some(idx.issues.get(&id).cloned()),
        },
        AttachmentTarget::IssueComment(id) => rec.issue_comment = Some(idx.comments.get(&id).cloned()),
        AttachmentTarget::PullRequestReview(id) => {
            rec.pull_request_review = Some(idx.reviews.get(&id).cloned())
        }
    }
    rec
}
