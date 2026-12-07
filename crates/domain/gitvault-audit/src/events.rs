//! Typed constructors for the catalogued events, so producers cannot misspell
//! an action or a field. Each mirrors the legacy payload; field names are the
//! legacy keys after `Context::Expander` (models become `<prefix>` and
//! `<prefix>_id`).

use serde_json::{json, Value};

use crate::entry::{AuditEvent, Named, RepoRef};

/// `git.push` (a git event; legacy gets these from the git servers, not from
/// `instrument`). Fields from `Audit::Fields::LISTS["git"]` (fields.rb:28919):
/// `repository`, `repository_id`, `repository_public`, plus the usual
/// `repo`/`org`/`actor`. The ref and oids are kept for search but are not in
/// the API allowlist.
pub fn git_push(repo: &RepoRef, org: Option<Named>, actor: Option<Named>, ref_name: &str, before: &str, after: &str) -> AuditEvent {
    let mut ev = AuditEvent::new("git.push")
        .repo(repo.clone())
        .org(org)
        .with("repository", repo.nwo.as_str())
        .with("repository_id", repo.id)
        .with("repository_public", repo.public)
        .with("ref", ref_name)
        .with("before", before)
        .with("after", after);
    ev.actor = actor;
    ev
}

/// Whether a protected ref update went through on a bypass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RefUpdateOutcome {
    /// `protected_branch.policy_override`: failed rules, bypassed.
    Overridden,
    /// `protected_branch.rejected_ref_update`: failed rules, rejected.
    Rejected,
}

/// A failed rule (`{code:, message:}`, protected_branch_legacy_instrumenter.rb:30-35).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuleFailure {
    pub code: String,
    pub message: String,
}

/// Who pushed: a user, or a deploy key acting for its verifier
/// (protected_branch_legacy_instrumenter.rb:23-28).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RefUpdateActor {
    User(Named),
    DeployKey { verifier: Named, fingerprint: String },
}

/// The ref update facts `ProtectedBranchLegacyInstrumenter.instrumentation_payload_for`
/// records (protected_branch_legacy_instrumenter.rb:16-50), plus
/// `overridden_codes` and `rule_suite_id` (`RuleSuite#instrument_payload`,
/// rule_suite.rb:543-551).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProtectedRefUpdate {
    pub repo: RepoRef,
    pub org: Option<Named>,
    pub actor: RefUpdateActor,
    pub branch: String,
    pub before: String,
    pub after: String,
    /// Sorted by code, as legacy sorts them.
    pub reasons: Vec<RuleFailure>,
    pub overridden_codes: Vec<String>,
    pub rule_suite_id: Option<u64>,
    pub policy: Option<String>,
}

/// Legacy instruments only when rules failed (`return if rules_fulfilled?`,
/// rule_suite.rb:545); callers check that first.
pub fn protected_ref_update(outcome: RefUpdateOutcome, u: &ProtectedRefUpdate) -> AuditEvent {
    let action = match outcome {
        RefUpdateOutcome::Overridden => "protected_branch.policy_override",
        RefUpdateOutcome::Rejected => "protected_branch.rejected_ref_update",
    };
    let mut reasons = u.reasons.clone();
    reasons.sort_by(|a, b| a.code.cmp(&b.code));
    let reasons: Vec<Value> = reasons.iter().map(|r| json!({ "code": r.code, "message": r.message })).collect();
    let mut ev = AuditEvent::new(action)
        .repo(u.repo.clone())
        .org(u.org.clone())
        .with("branch", u.branch.as_str())
        .with("before", u.before.as_str())
        .with("after", u.after.as_str())
        .with("reasons", reasons)
        .with("overridden_codes", u.overridden_codes.clone())
        .with_opt("rule_suite_id", u.rule_suite_id)
        .with_opt("policy", u.policy.clone());
    match &u.actor {
        RefUpdateActor::User(a) => ev.actor = Some(a.clone()),
        RefUpdateActor::DeployKey { verifier, fingerprint } => {
            ev.actor = Some(verifier.clone());
            ev = ev.with("deploy_key_fingerprint", fingerprint.as_str());
        }
    }
    ev
}

/// `repo.create` (`instrument_creation`, repository/instrumentation_dependency.rb:47-64),
/// with the repository `event_payload` (`visibility`, owner).
pub fn repo_create(repo: &RepoRef, owner_org: Option<Named>, visibility: &str) -> AuditEvent {
    AuditEvent::new("repo.create").repo(repo.clone()).org(owner_org).with("visibility", visibility)
}

/// `repo.rename` (`instrument :rename, old_name:`, rename_dependency.rb:64).
pub fn repo_rename(repo: &RepoRef, owner_org: Option<Named>, visibility: &str, old_name: &str) -> AuditEvent {
    AuditEvent::new("repo.rename")
        .repo(repo.clone())
        .org(owner_org)
        .with("visibility", visibility)
        .with("old_name", old_name)
}

/// `repo.destroy`.
pub fn repo_destroy(repo: &RepoRef, owner_org: Option<Named>, visibility: &str) -> AuditEvent {
    AuditEvent::new("repo.destroy").repo(repo.clone()).org(owner_org).with("visibility", visibility)
}

/// `repo.access`: a visibility change (`instrument :access, access:,
/// previous_visibility:`, visibility_repository_orchestration.rb:266).
pub fn repo_access(repo: &RepoRef, owner_org: Option<Named>, visibility: &str, previous_visibility: &str) -> AuditEvent {
    AuditEvent::new("repo.access")
        .repo(repo.clone())
        .org(owner_org)
        .with("visibility", visibility)
        .with("access", visibility)
        .with("previous_visibility", previous_visibility)
}

/// Organization membership changes (`organization.rb:1966-1976,4966-4980`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OrgMembership {
    /// `org.add_member` with the granted role (`permission`).
    Added { permission: String, invitation_id: Option<u64> },
    /// `org.remove_member` with the membership types the user had.
    Removed { reason: Option<String>, membership_types: Vec<String> },
    /// `org.update_member`.
    Updated { permission: String, old_permission: String },
}

pub fn org_membership(org: Named, user: Named, change: &OrgMembership) -> AuditEvent {
    let ev = AuditEvent::new("").org(Some(org)).user(user);
    match change {
        OrgMembership::Added { permission, invitation_id } => AuditEvent { action: "org.add_member".into(), ..ev }
            .with("permission", permission.as_str())
            .with_opt("invitation_id", *invitation_id),
        OrgMembership::Removed { reason, membership_types } => AuditEvent { action: "org.remove_member".into(), ..ev }
            .with_opt("reason", reason.clone())
            .with("membership_types", membership_types.clone()),
        OrgMembership::Updated { permission, old_permission } => AuditEvent { action: "org.update_member".into(), ..ev }
            .with("permission", permission.as_str())
            .with("old_permission", old_permission.as_str()),
    }
}

/// `org.invite_member`.
pub fn org_invite_member(org: Named, invitee: Option<Named>, email: Option<&str>, invitation_id: u64) -> AuditEvent {
    let mut ev = AuditEvent::new("org.invite_member")
        .org(Some(org))
        .with("invitation_id", invitation_id)
        .with_opt("email", email);
    ev.user = invitee;
    ev
}

/// Team events (`team.rb`); the team is named `org/slug` (`Team#to_s`,
/// `event_context`, team.rb:2184-2189).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TeamChange {
    Create,
    Destroy,
    Rename { name_was: String },
    AddMember(Named),
    RemoveMember(Named),
    PromoteMaintainer(Named),
    DemoteMaintainer(Named),
    AddRepository { repo: RepoRef, permission: String },
    RemoveRepository(RepoRef),
    UpdateRepositoryPermission { repo: RepoRef, permission: String, old_permission: String },
    ChangePrivacy { privacy: String },
    ChangeParentTeam { parent_team: Option<String>, parent_team_was: Option<String> },
}

pub fn team(org: Named, team: &str, team_id: u64, change: &TeamChange) -> AuditEvent {
    let base = |action: &str| AuditEvent::new(action).org(Some(org.clone())).with("team", team).with("team_id", team_id);
    match change {
        TeamChange::Create => base("team.create"),
        TeamChange::Destroy => base("team.destroy"),
        TeamChange::Rename { name_was } => base("team.rename").with("name_was", name_was.as_str()),
        TeamChange::AddMember(u) => base("team.add_member").user(u.clone()),
        TeamChange::RemoveMember(u) => base("team.remove_member").user(u.clone()),
        TeamChange::PromoteMaintainer(u) => base("team.promote_maintainer").user(u.clone()),
        TeamChange::DemoteMaintainer(u) => base("team.demote_maintainer").user(u.clone()),
        TeamChange::AddRepository { repo, permission } => {
            base("team.add_repository").repo(repo.clone()).with("permission", permission.as_str())
        }
        TeamChange::RemoveRepository(repo) => base("team.remove_repository").repo(repo.clone()),
        TeamChange::UpdateRepositoryPermission { repo, permission, old_permission } => base("team.update_repository_permission")
            .repo(repo.clone())
            .with("permission", permission.as_str())
            .with("old_permission", old_permission.as_str()),
        TeamChange::ChangePrivacy { privacy } => base("team.change_privacy").with("privacy", privacy.as_str()),
        TeamChange::ChangeParentTeam { parent_team, parent_team_was } => base("team.change_parent_team")
            .with_opt("parent_team", parent_team.clone())
            .with_opt("parent_team_was", parent_team_was.clone()),
    }
}

/// Where a hook is installed (`installation_target_event_payload`,
/// hook/instrumented.rb:71-102).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HookTarget {
    Repository { repo: RepoRef, org: Option<Named>, owner_user: Option<Named> },
    Organization(Named),
    Business(Named),
}

/// The hook as `Hook::Instrumented#event_payload` describes it
/// (hook/instrumented.rb:26-37): `config` is the masked config.
#[derive(Clone, Debug, PartialEq)]
pub struct HookFacts {
    pub id: u64,
    pub hook_type: String,
    pub name: String,
    pub webhook: bool,
    pub masked_config: Value,
    pub events: Vec<String>,
    pub active: bool,
    pub target: HookTarget,
}

/// Hook changes (`after_commit` callbacks, hook/instrumented.rb:13-17).
#[derive(Clone, Debug, PartialEq)]
pub enum HookChange {
    Create { creator: Option<String> },
    EventsChanged { events_were: Vec<String> },
    ConfigChanged { masked_config_was: Value },
    ActiveChanged { active_was: bool },
    Destroy,
}

pub fn hook(h: &HookFacts, change: &HookChange) -> AuditEvent {
    let action = match change {
        HookChange::Create { .. } => "hook.create",
        HookChange::EventsChanged { .. } => "hook.events_changed",
        HookChange::ConfigChanged { .. } => "hook.config_changed",
        HookChange::ActiveChanged { .. } => "hook.active_changed",
        HookChange::Destroy => "hook.destroy",
    };
    let mut ev = AuditEvent::new(action)
        .with("hook_id", h.id)
        .with("hook_type", h.hook_type.as_str())
        .with("name", h.name.as_str())
        .with("webhook", h.webhook)
        .with("config", h.masked_config.clone())
        .with("events", h.events.clone())
        .with("active", h.active);
    match &h.target {
        HookTarget::Repository { repo, org, owner_user } => {
            ev = ev.repo(repo.clone()).org(org.clone()).with("public_repo", repo.public);
            ev.user = owner_user.clone();
        }
        HookTarget::Organization(o) => ev = ev.org(Some(o.clone())),
        HookTarget::Business(b) => ev = ev.business(Some(b.clone())),
    }
    match change {
        HookChange::Create { creator } => ev.with_opt("creator", creator.clone()),
        HookChange::EventsChanged { events_were } => ev.with("events_were", events_were.clone()),
        HookChange::ConfigChanged { masked_config_was } => ev.with("config_was", masked_config_was.clone()),
        HookChange::ActiveChanged { active_was } => ev.with("active_was", *active_was),
        HookChange::Destroy => ev,
    }
}

/// Token lifecycle events (user audit log).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenChange {
    /// `oauth_access.create`.
    OauthCreate,
    /// `oauth_access.destroy` (with an `explanation`).
    OauthDestroy,
    /// `oauth_access.regenerate`.
    OauthRegenerate,
    /// `oauth_access.revoke`: automatic revocation; the API never shows the actor.
    OauthRevoke,
    /// `personal_access_token.create` (fine-grained).
    PatCreate,
    /// `personal_access_token.destroy`.
    PatDestroy,
    /// `personal_access_token.credential_revoked`; actor hidden as above.
    PatCredentialRevoked,
}

pub fn token(change: TokenChange, user: Named, token_id: u64, scopes: Option<&str>, explanation: Option<&str>) -> AuditEvent {
    let action = match change {
        TokenChange::OauthCreate => "oauth_access.create",
        TokenChange::OauthDestroy => "oauth_access.destroy",
        TokenChange::OauthRegenerate => "oauth_access.regenerate",
        TokenChange::OauthRevoke => "oauth_access.revoke",
        TokenChange::PatCreate => "personal_access_token.create",
        TokenChange::PatDestroy => "personal_access_token.destroy",
        TokenChange::PatCredentialRevoked => "personal_access_token.credential_revoked",
    };
    let key = if matches!(change, TokenChange::PatCreate | TokenChange::PatDestroy | TokenChange::PatCredentialRevoked) {
        "user_programmatic_access_id"
    } else {
        "oauth_access_id"
    };
    AuditEvent::new(action)
        .user(user)
        .with(key, token_id)
        .with_opt("scopes", scopes)
        .with_opt("explanation", explanation)
}

/// App installation events (`integration_installation.*`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InstallationChange {
    Create { permissions: Value, repository_selection: String },
    Destroy { permissions: Value },
    RepositoriesAdded { names: Vec<String>, ids: Vec<u64> },
    RepositoriesRemoved { names: Vec<String>, ids: Vec<u64> },
    Suspend,
    Unsuspend,
    VersionUpdated { permissions_added: Value, permissions_removed: Value, permissions_upgraded: Value, permissions_downgraded: Value },
}

/// Installation on an organization (`org`) or a user account (`user`).
pub fn installation(
    target_org: Option<Named>,
    target_user: Option<Named>,
    installation_id: u64,
    integration: &str,
    application_client_id: &str,
    change: &InstallationChange,
) -> AuditEvent {
    let base = |action: &str| {
        let mut ev = AuditEvent::new(action)
            .org(target_org.clone())
            .with("installation_id", installation_id)
            .with("integration", integration)
            .with("application_client_id", application_client_id);
        ev.user = target_user.clone();
        ev
    };
    match change {
        InstallationChange::Create { permissions, repository_selection } => base("integration_installation.create")
            .with("permissions", permissions.clone())
            .with("repository_selection", repository_selection.as_str()),
        InstallationChange::Destroy { permissions } => {
            base("integration_installation.destroy").with("permissions", permissions.clone())
        }
        InstallationChange::RepositoriesAdded { names, ids } => base("integration_installation.repositories_added")
            .with("repositories_added", ids.clone())
            .with("repositories_added_names", names.clone()),
        InstallationChange::RepositoriesRemoved { names, ids } => base("integration_installation.repositories_removed")
            .with("repositories_removed", ids.clone())
            .with("repositories_removed_names", names.clone()),
        InstallationChange::Suspend => base("integration_installation.suspend"),
        InstallationChange::Unsuspend => base("integration_installation.unsuspend"),
        InstallationChange::VersionUpdated { permissions_added, permissions_removed, permissions_upgraded, permissions_downgraded } => {
            base("integration_installation.version_updated")
                .with("permissions_added", permissions_added.clone())
                .with("permissions_removed", permissions_removed.clone())
                .with("permissions_upgraded", permissions_upgraded.clone())
                .with("permissions_downgraded", permissions_downgraded.clone())
        }
    }
}

/// Classic branch protection changes (`protected_branch.*`). The setting
/// actions carry the new value under the setting's own key.
#[derive(Clone, Debug, PartialEq)]
pub enum ProtectionChange {
    Create,
    Destroy,
    UpdateName { old_name: String },
    /// One of the `update_*` settings: the action suffix and the field.
    Setting(ProtectionSetting, Value),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProtectionSetting {
    AdminEnforced,
    AllowForcePushesEnforcementLevel,
    AllowDeletionsEnforcementLevel,
    RequiredStatusChecksEnforcementLevel,
    PullRequestReviewsEnforcementLevel,
    RequiredApprovingReviewCount,
    LinearHistoryRequirementEnforcementLevel,
}

impl ProtectionSetting {
    fn action_and_field(self) -> (&'static str, &'static str) {
        match self {
            Self::AdminEnforced => ("protected_branch.update_admin_enforced", "admin_enforced"),
            Self::AllowForcePushesEnforcementLevel => (
                "protected_branch.update_allow_force_pushes_enforcement_level",
                "allow_force_pushes_enforcement_level",
            ),
            Self::AllowDeletionsEnforcementLevel => {
                ("protected_branch.update_allow_deletions_enforcement_level", "allow_deletions_enforcement_level")
            }
            Self::RequiredStatusChecksEnforcementLevel => (
                "protected_branch.update_required_status_checks_enforcement_level",
                "required_status_checks_enforcement_level",
            ),
            Self::PullRequestReviewsEnforcementLevel => (
                "protected_branch.update_pull_request_reviews_enforcement_level",
                "pull_request_reviews_enforcement_level",
            ),
            Self::RequiredApprovingReviewCount => {
                ("protected_branch.update_required_approving_review_count", "required_approving_review_count")
            }
            Self::LinearHistoryRequirementEnforcementLevel => (
                "protected_branch.update_linear_history_requirement_enforcement_level",
                "linear_history_requirement_enforcement_level",
            ),
        }
    }
}

pub fn protected_branch(repo: &RepoRef, org: Option<Named>, name: &str, change: &ProtectionChange) -> AuditEvent {
    let base = |action: &str| AuditEvent::new(action).repo(repo.clone()).org(org.clone()).with("name", name);
    match change {
        ProtectionChange::Create => base("protected_branch.create"),
        ProtectionChange::Destroy => base("protected_branch.destroy"),
        ProtectionChange::UpdateName { old_name } => base("protected_branch.update_name").with("old_name", old_name.as_str()),
        ProtectionChange::Setting(s, v) => {
            let (action, field) = s.action_and_field();
            base(action).with(field, v.clone())
        }
    }
}

/// Where a ruleset lives (`ruleset_source_type`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RulesetSource {
    Repository(RepoRef, Option<Named>),
    Organization(Named),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RulesetChange {
    Create,
    Update,
    Destroy,
}

/// `repository_ruleset.*` with the `ruleset_*` fields of fields.rb:63346.
/// `changes` holds the `ruleset_*_added/_deleted/_updated` and
/// `ruleset_old_*` fields for updates.
pub fn ruleset(
    change: RulesetChange,
    source: &RulesetSource,
    id: u64,
    name: &str,
    enforcement: &str,
    changes: Vec<(&str, Value)>,
) -> AuditEvent {
    let action = match change {
        RulesetChange::Create => "repository_ruleset.create",
        RulesetChange::Update => "repository_ruleset.update",
        RulesetChange::Destroy => "repository_ruleset.destroy",
    };
    let mut ev = AuditEvent::new(action)
        .with("ruleset_id", id)
        .with("ruleset_name", name)
        .with("ruleset_enforcement", enforcement);
    ev = match source {
        RulesetSource::Repository(repo, org) => ev.repo(repo.clone()).org(org.clone()).with("ruleset_source_type", "Repository"),
        RulesetSource::Organization(o) => ev.org(Some(o.clone())).with("ruleset_source_type", "Organization"),
    };
    for (k, v) in changes {
        ev = ev.with(k, v);
    }
    ev
}

/// Where an Actions secret or variable lives.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ActionsScope {
    Repository(RepoRef, Option<Named>),
    Organization(Named),
    Environment { repo: RepoRef, org: Option<Named>, environment_name: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActionsKind {
    Secret,
    Variable,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActionsChange {
    Create,
    Update,
    Remove,
}

/// `{repo,org,environment}.{create,update,remove}_actions_{secret,variable}`.
/// Only the name is recorded, never a value.
pub fn actions_config(scope: &ActionsScope, kind: ActionsKind, change: ActionsChange, name: &str) -> AuditEvent {
    let prefix = match scope {
        ActionsScope::Repository(..) => "repo",
        ActionsScope::Organization(_) => "org",
        ActionsScope::Environment { .. } => "environment",
    };
    let verb = match change {
        ActionsChange::Create => "create",
        ActionsChange::Update => "update",
        ActionsChange::Remove => "remove",
    };
    let noun = match kind {
        ActionsKind::Secret => "secret",
        ActionsKind::Variable => "variable",
    };
    let ev = AuditEvent::new(format!("{prefix}.{verb}_actions_{noun}")).with("name", name);
    match scope {
        ActionsScope::Repository(repo, org) => ev.repo(repo.clone()).org(org.clone()),
        ActionsScope::Organization(o) => ev.org(Some(o.clone())),
        ActionsScope::Environment { repo, org, environment_name } => {
            ev.repo(repo.clone()).org(org.clone()).with("environment_name", environment_name.as_str())
        }
    }
}

/// Changes to an Actions OIDC subject template
/// (`{repo,org}.update_actions_oidc_subject`), with the values before and
/// after.
pub struct OidcSubjectEvent;

impl OidcSubjectEvent {
    fn keys(keys: &[String]) -> Value {
        Value::Array(keys.iter().map(|k| Value::String(k.clone())).collect())
    }

    /// `repo.update_actions_oidc_subject`.
    ///
    /// # Parameters:
    /// - `repo`: the repository.
    /// - `org`: its organization, if any.
    /// - `use_default`: the new `use_default` (`None`: unset).
    /// - `keys`: the new claim keys.
    /// - `previous_use_default`: the `use_default` before.
    /// - `previous_keys`: the claim keys before.
    ///
    /// # Returns
    /// The event.
    pub fn repo(
        repo: RepoRef,
        org: Option<Named>,
        use_default: Option<bool>,
        keys: &[String],
        previous_use_default: Option<bool>,
        previous_keys: &[String],
    ) -> AuditEvent {
        AuditEvent::new("repo.update_actions_oidc_subject")
            .repo(repo)
            .org(org)
            .with("use_default", json!(use_default))
            .with("include_claim_keys", Self::keys(keys))
            .with("previous_use_default", json!(previous_use_default))
            .with("previous_include_claim_keys", Self::keys(previous_keys))
    }

    /// `org.update_actions_oidc_subject`.
    ///
    /// # Parameters:
    /// - `org`: the organization.
    /// - `keys`: the new claim keys.
    /// - `previous_keys`: the claim keys before.
    ///
    /// # Returns
    /// The event.
    pub fn org(org: Named, keys: &[String], previous_keys: &[String]) -> AuditEvent {
        AuditEvent::new("org.update_actions_oidc_subject")
            .org(Some(org))
            .with("include_claim_keys", Self::keys(keys))
            .with("previous_include_claim_keys", Self::keys(previous_keys))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog;

    fn repo() -> RepoRef {
        RepoRef::new("octo/r", 1, false)
    }
    fn org() -> Named {
        Named::new("octo", 2)
    }
    fn user() -> Named {
        Named::new("mona", 3)
    }

    /// Every constructor produces a catalogued action.
    #[test]
    fn every_event_is_catalogued() {
        let hook_facts = HookFacts {
            id: 9,
            hook_type: "Repository".into(),
            name: "web".into(),
            webhook: true,
            masked_config: json!({"url": "https://x", "secret": "********"}),
            events: vec!["push".into()],
            active: true,
            target: HookTarget::Repository { repo: repo(), org: Some(org()), owner_user: None },
        };
        let pru = ProtectedRefUpdate {
            repo: repo(),
            org: Some(org()),
            actor: RefUpdateActor::DeployKey { verifier: user(), fingerprint: "SHA256:x".into() },
            branch: "refs/heads/main".into(),
            before: "a".repeat(40),
            after: "b".repeat(40),
            reasons: vec![
                RuleFailure { code: "required_status_checks".into(), message: "m2".into() },
                RuleFailure { code: "review_policy_not_satisfied".into(), message: "m1".into() },
            ],
            overridden_codes: vec!["required_status_checks".into()],
            rule_suite_id: Some(5),
            policy: None,
        };
        let mut all = vec![
            git_push(&repo(), Some(org()), Some(user()), "refs/heads/main", "a", "b"),
            protected_ref_update(RefUpdateOutcome::Overridden, &pru),
            protected_ref_update(RefUpdateOutcome::Rejected, &pru),
            repo_create(&repo(), Some(org()), "private"),
            repo_rename(&repo(), Some(org()), "private", "old"),
            repo_destroy(&repo(), Some(org()), "private"),
            repo_access(&repo(), Some(org()), "public", "private"),
            org_membership(org(), user(), &OrgMembership::Added { permission: "admin".into(), invitation_id: None }),
            org_membership(org(), user(), &OrgMembership::Removed { reason: None, membership_types: vec![] }),
            org_membership(org(), user(), &OrgMembership::Updated { permission: "admin".into(), old_permission: "read".into() }),
            org_invite_member(org(), None, Some("a@b.c"), 4),
            hook(&hook_facts, &HookChange::Create { creator: Some("mona".into()) }),
            hook(&hook_facts, &HookChange::EventsChanged { events_were: vec![] }),
            hook(&hook_facts, &HookChange::ConfigChanged { masked_config_was: json!({}) }),
            hook(&hook_facts, &HookChange::ActiveChanged { active_was: false }),
            hook(&hook_facts, &HookChange::Destroy),
            protected_branch(&repo(), Some(org()), "main", &ProtectionChange::Create),
            protected_branch(&repo(), Some(org()), "main", &ProtectionChange::Destroy),
            protected_branch(&repo(), Some(org()), "main", &ProtectionChange::UpdateName { old_name: "m".into() }),
            ruleset(RulesetChange::Create, &RulesetSource::Organization(org()), 1, "r", "active", vec![]),
            ruleset(RulesetChange::Update, &RulesetSource::Repository(repo(), Some(org())), 1, "r", "evaluate", vec![]),
            ruleset(RulesetChange::Destroy, &RulesetSource::Organization(org()), 1, "r", "disabled", vec![]),
        ];
        for c in [
            TeamChange::Create,
            TeamChange::Destroy,
            TeamChange::Rename { name_was: "a".into() },
            TeamChange::AddMember(user()),
            TeamChange::RemoveMember(user()),
            TeamChange::PromoteMaintainer(user()),
            TeamChange::DemoteMaintainer(user()),
            TeamChange::AddRepository { repo: repo(), permission: "push".into() },
            TeamChange::RemoveRepository(repo()),
            TeamChange::UpdateRepositoryPermission { repo: repo(), permission: "admin".into(), old_permission: "push".into() },
            TeamChange::ChangePrivacy { privacy: "secret".into() },
            TeamChange::ChangeParentTeam { parent_team: None, parent_team_was: Some("octo/p".into()) },
        ] {
            all.push(team(org(), "octo/t", 1, &c));
        }
        for c in [
            TokenChange::OauthCreate,
            TokenChange::OauthDestroy,
            TokenChange::OauthRegenerate,
            TokenChange::OauthRevoke,
            TokenChange::PatCreate,
            TokenChange::PatDestroy,
            TokenChange::PatCredentialRevoked,
        ] {
            all.push(token(c, user(), 1, None, None));
        }
        for c in [
            InstallationChange::Create { permissions: json!({}), repository_selection: "all".into() },
            InstallationChange::Destroy { permissions: json!({}) },
            InstallationChange::RepositoriesAdded { names: vec![], ids: vec![] },
            InstallationChange::RepositoriesRemoved { names: vec![], ids: vec![] },
            InstallationChange::Suspend,
            InstallationChange::Unsuspend,
            InstallationChange::VersionUpdated {
                permissions_added: json!({}),
                permissions_removed: json!({}),
                permissions_upgraded: json!({}),
                permissions_downgraded: json!({}),
            },
        ] {
            all.push(installation(Some(org()), None, 1, "app", "Iv1.x", &c));
        }
        for s in [
            ProtectionSetting::AdminEnforced,
            ProtectionSetting::AllowForcePushesEnforcementLevel,
            ProtectionSetting::AllowDeletionsEnforcementLevel,
            ProtectionSetting::RequiredStatusChecksEnforcementLevel,
            ProtectionSetting::PullRequestReviewsEnforcementLevel,
            ProtectionSetting::RequiredApprovingReviewCount,
            ProtectionSetting::LinearHistoryRequirementEnforcementLevel,
        ] {
            all.push(protected_branch(&repo(), Some(org()), "main", &ProtectionChange::Setting(s, json!("everyone"))));
        }
        let env = ActionsScope::Environment { repo: repo(), org: Some(org()), environment_name: "prod".into() };
        for scope in [ActionsScope::Repository(repo(), Some(org())), ActionsScope::Organization(org()), env] {
            for kind in [ActionsKind::Secret, ActionsKind::Variable] {
                for change in [ActionsChange::Create, ActionsChange::Update, ActionsChange::Remove] {
                    all.push(actions_config(&scope, kind, change, "TOKEN"));
                }
            }
        }
        let keys = vec!["repo".to_owned()];
        all.push(OidcSubjectEvent::repo(repo(), Some(org()), Some(false), &keys, None, &[]));
        all.push(OidcSubjectEvent::org(org(), &keys, &[]));
        for ev in &all {
            assert!(catalog::lookup(&ev.action).is_some(), "{} is not catalogued", ev.action);
        }
        // Every catalogued action except clone/fetch has a constructor.
        let produced: std::collections::BTreeSet<_> = all.iter().map(|e| e.action.as_str()).collect();
        let missing: Vec<_> = catalog::ACTIONS
            .iter()
            .map(|a| a.name)
            .filter(|n| !produced.contains(n) && *n != "git.clone" && *n != "git.fetch")
            .collect();
        assert!(missing.is_empty(), "{missing:?}");
    }

    #[test]
    fn deploy_key_pushes_record_the_verifier_and_sorted_reasons() {
        let u = ProtectedRefUpdate {
            repo: repo(),
            org: None,
            actor: RefUpdateActor::DeployKey { verifier: user(), fingerprint: "fp".into() },
            branch: "refs/heads/main".into(),
            before: "a".into(),
            after: "b".into(),
            reasons: vec![
                RuleFailure { code: "z".into(), message: "last".into() },
                RuleFailure { code: "a".into(), message: "first".into() },
            ],
            overridden_codes: vec![],
            rule_suite_id: None,
            policy: None,
        };
        let ev = protected_ref_update(RefUpdateOutcome::Rejected, &u);
        assert_eq!(ev.actor, Some(user()));
        assert_eq!(ev.data["deploy_key_fingerprint"], json!("fp"));
        assert_eq!(ev.data["reasons"][0]["code"], json!("a"));
        assert!(!ev.data.contains_key("rule_suite_id"));
    }
}
