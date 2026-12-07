//! gitvault-authz: repository permissions (unit 1d).
//!
//! Port of legacy `Ability` (packages/app_security/app/models/ability.rb),
//! `Repository#async_permit?` (packages/repositories/app/models/repository/ability_dependency.rb:374-438),
//! `Repository#pushable_by?` / `writable?` (packages/repositories/app/models/repository/organizations_dependency.rb:140-147,
//! packages/repositories/app/models/repository.rb:1814-1824), roles from config/system_roles.yml
//! and `RepositoryRole` (packages/app_security/app/models/repository_role.rb).
//!
//! # How a repository permission is computed ([`effective_permission`])
//!
//! The effective role is the **maximum** (by `ACTION_RANKING`, ability.rb:30-37) of every source
//! that applies. Legacy `can_sql_query` (ability.rb:259-318) is a `UNION ALL` of `action >= :action`
//! checks, so sources never subtract; a lower direct grant does not cap a higher team grant.
//!
//! 1. Owner of a user-owned repo: admin (ability_dependency.rb:388).
//! 2. Owner of the owning organization: admin (ability.rb:305-315, `action = admin` on the org;
//!    also `accessible_via_org_admin`, ability_dependency.rb:144-178).
//! 3. Direct collaborator grant (ability.rb:276-284).
//! 4. Team grants, including grants to every ancestor team (ability.rb:288-303 grandparent join;
//!    `Team#id_and_ancestor_ids`, packages/orgs/app/models/team/nested.rb:302-309, used for
//!    repo roles at ability_dependency.rb:486). A child team inherits its parents' access.
//! 5. Org base permission for any org member: legacy grants the org itself
//!    `default_repository_permission` on each repo (packages/orgs/app/models/organization/ability_dependency.rb:173-178)
//!    and members reach it through the grandparent join (ability.rb:288-303).
//!
//! Custom roles resolve to their base role for the read/write/admin ladder; a custom role owned by
//! a different org than the repo's owner is ignored.
//!
//! # Repository state gates ([`permit`])
//!
//! * Public repos: anyone, including anonymous, may read (ability_dependency.rb:382).
//! * Write requires a write-level role **and** a writable repo: not archived, not locked
//!   (repository.rb:1818-1824, organizations_dependency.rb:140-142). This applies to admins too.
//! * Admin is not gated by archived/locked: legacy `permit?` does not check them, and admins
//!   must be able to unarchive.
//! * `bypass_branch_protection` is a separate fine-grained permission held only by the preset
//!   `admin` role (system_roles.yml:125) or a custom role that adds it; legacy checks it via
//!   `Permissions::Enforcer.authorize(action: :bypass_branch_protection)` in
//!   `ProtectedBranch#can_override_protection?` (packages/branch_protections/app/models/protected_branch.rb:1667-1690).
//!   It is a push-time permission, so it is also gated on the repo being writable.

pub mod role;
pub mod store;

use gitvault_core::auth::{Action, Authorizer, Decision, Principal};
use gitvault_core::RepoId;

pub use role::{AbilityAction, CustomRole, RepoRole, RoleRef, FGP_BYPASS_BRANCH_PROTECTION};
pub use store::{AbilityStore, MemAbilityStore, OrgRole, Owner, RepoFacts, StoreError, Visibility};

/// Bound on team nesting walks; guards against cycles in bad data.
const MAX_TEAM_DEPTH: usize = 64;

/// The level being asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Read,
    Write,
    Admin,
    BypassBranchProtection,
}

/// Where the winning role came from (for audit, fundamental 07 decision 11).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    RepoOwner,
    OrgOwner,
    Direct,
    Team(u64),
    OrgBase,
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct EffectivePermission {
    /// Highest role, `None` if the actor has no grant.
    pub role: Option<RepoRole>,
    pub source: Option<Source>,
    pub bypass_branch_protection: bool,
}

impl EffectivePermission {
    fn consider(&mut self, role: RepoRole, source: Source, bypass: bool) {
        self.bypass_branch_protection |= bypass || role.bypasses_branch_protection();
        if self.role.is_none_or(|r| role > r) {
            self.role = Some(role);
            self.source = Some(source);
        }
    }

    pub fn at_least(&self, a: AbilityAction) -> bool {
        self.role.is_some_and(|r| r.ability_action() >= a)
    }
}

fn resolve_role(
    store: &dyn AbilityStore,
    r: RoleRef,
    owning_org: Option<u64>,
) -> Result<Option<(RepoRole, bool)>, StoreError> {
    match r {
        RoleRef::Preset(p) => Ok(Some((p, false))),
        RoleRef::Custom(id) => Ok(store.custom_role(id)?.and_then(|c| {
            (Some(c.org) == owning_org && c.base.valid_custom_base())
                .then(|| (c.base, c.permissions.contains(FGP_BYPASS_BRANCH_PROTECTION)))
        })),
    }
}

/// Compute an actor's effective permission on a repository. See the crate docs for the rules.
pub fn effective_permission(
    store: &dyn AbilityStore,
    actor: u64,
    repo: RepoId,
) -> Result<EffectivePermission, StoreError> {
    let mut eff = EffectivePermission::default();
    let Some(facts) = store.repo(repo)? else { return Ok(eff) };
    let owning_org = match facts.owner {
        Owner::User(u) => {
            if u == actor {
                eff.consider(RepoRole::Admin, Source::RepoOwner, true);
            }
            None
        }
        Owner::Org(o) => Some(o),
    };

    if let Some(org) = owning_org {
        match store.org_role(actor, org)? {
            Some(OrgRole::Owner) => eff.consider(RepoRole::Admin, Source::OrgOwner, true),
            Some(OrgRole::Member) => {}
            None => {}
        }
    }

    if let Some(g) = store.user_grant(actor, repo)? {
        if let Some((role, bypass)) = resolve_role(store, g, owning_org)? {
            eff.consider(role, Source::Direct, bypass);
        }
    }

    for team in store.teams_of(actor)? {
        let mut cur = Some(team);
        let mut depth = 0;
        while let Some(t) = cur {
            if depth >= MAX_TEAM_DEPTH {
                break;
            }
            if let Some(g) = store.team_grant(t, repo)? {
                if let Some((role, bypass)) = resolve_role(store, g, owning_org)? {
                    eff.consider(role, Source::Team(t), bypass);
                }
            }
            cur = store.parent_team(t)?;
            depth += 1;
        }
    }

    if let Some(org) = owning_org {
        if store.org_role(actor, org)?.is_some() {
            if let Some(base) = store.org_base_permission(org)? {
                eff.consider(base, Source::OrgBase, false);
            }
        }
    }
    Ok(eff)
}

/// Decide whether `principal` may act at `level` on `repo`. Unknown repos and store errors deny.
pub fn permit(
    store: &dyn AbilityStore,
    principal: &Principal,
    level: Level,
    repo: RepoId,
) -> Result<bool, StoreError> {
    let Some(facts) = store.repo(repo)? else { return Ok(false) };
    let writable = !facts.archived && !facts.locked;
    if level == Level::Read && facts.visibility == Visibility::Public {
        return Ok(true);
    }
    // User layer only: token and app principals are narrowed by
    // `gitvault_core::auth::CredentialAuthorizer`, which asks again for the bare user.
    let Some(id) = principal.user_id() else { return Ok(false) };
    let eff = effective_permission(store, id, repo)?;
    Ok(match level {
        Level::Read => eff.at_least(AbilityAction::Read),
        Level::Write => writable && eff.at_least(AbilityAction::Write),
        Level::Admin => eff.at_least(AbilityAction::Admin),
        Level::BypassBranchProtection => writable && eff.bypass_branch_protection,
    })
}

/// `gitvault_core::auth::Authorizer` backed by an [`AbilityStore`].
/// ReadRefs -> read, WriteRef -> write, AdminRepo -> admin.
pub struct AbilityAuthorizer<S> {
    store: S,
}

impl<S: AbilityStore> AbilityAuthorizer<S> {
    pub fn new(store: S) -> Self {
        Self { store }
    }
    pub fn store(&self) -> &S {
        &self.store
    }
    fn allow(&self, principal: &Principal, level: Level, repo: RepoId) -> Decision {
        match permit(&self.store, principal, level, repo) {
            Ok(true) => Decision::Allow,
            _ => Decision::Deny,
        }
    }
    /// Read access without the public shortcut: the user must hold read.
    fn signed_in_read(&self, principal: &Principal, repo: RepoId) -> Decision {
        let Some(id) = principal.user_id() else { return Decision::Deny };
        match self.store.repo(repo) {
            Ok(Some(f)) if f.visibility == Visibility::Public => Decision::Allow,
            Ok(Some(_)) => match effective_permission(&self.store, id, repo) {
                Ok(eff) if eff.at_least(AbilityAction::Read) => Decision::Allow,
                _ => Decision::Deny,
            },
            _ => Decision::Deny,
        }
    }
    /// Separate from `AdminRepo` because legacy treats it as its own fine-grained permission.
    pub fn bypass_branch_protection(&self, principal: &Principal, repo: RepoId) -> Decision {
        self.allow(principal, Level::BypassBranchProtection, repo)
    }
}

impl<S: AbilityStore> Authorizer for AbilityAuthorizer<S> {
    fn decide(&self, principal: &Principal, action: Action, repo: RepoId) -> Decision {
        let level = match action {
            Action::ReadRefs
            | Action::ReadMetadata
            | Action::ReadStatuses
            | Action::ReadDeployments
            | Action::ReadChecks
            | Action::ReadIssues
            | Action::ReadPullRequests
            | Action::ReadDiscussions
            | Action::ReadActions => Level::Read,
            // `repo_pages_reader` and `repo_forker` need a user: a signed-in
            // reader.
            Action::ReadPages | Action::Fork => return self.signed_in_read(principal, repo),
            // Coarse write (`parent.async_permit?(actor, :write)`).
            Action::WriteIssues
            | Action::WritePullRequests
            | Action::WriteDiscussions
            | Action::WriteActions
            | Action::WritePages
            // `contents.writable_by?(user)` (secrets and variables).
            | Action::ReadSecrets
            | Action::WriteSecrets
            | Action::ReadVariables
            | Action::WriteVariables
            // `contents.writable_by?(user) ||
            // can_write_repository_actions_environments?(user)` (environment
            // secrets and variables); admins hold write.
            | Action::ReadEnvironments
            | Action::WriteEnvironments
            // `security_events` readable/writable by the user: write and up
            // (system_roles.yml:33-34); the security manager role is decided
            // by the security endpoints themselves.
            | Action::ReadSecurityEvents
            | Action::WriteSecurityEvents => Level::Write,
            // `resources.administration.readable_by?(user)`.
            Action::ReadAdministration => Level::Admin,
            // `async_can_toggle_page_settings?`, `async_can_manage_webhooks?`.
            Action::AdminPages | Action::ReadRepoHooks | Action::WriteRepoHooks | Action::AdminRepoHooks => {
                Level::Admin
            }
            // A user who may write may write workflow files; only credentials
            // need more (`workflow` scope, `workflows: write`).
            Action::WriteRef
            | Action::WriteWorkflowRef
            | Action::WriteStatuses
            | Action::WriteDeployments
            | Action::WriteChecks => Level::Write,
            Action::AdminRepo | Action::EditRepo | Action::DeleteRepo => Level::Admin,
            Action::BypassBranchProtection => Level::BypassBranchProtection,
        };
        self.allow(principal, level, repo)
    }
}

/// Repository facts for `gitvault_core::auth::CredentialAuthorizer`, read
/// from the same store. A store error is `None`, which denies.
impl<S: AbilityStore> gitvault_core::auth::RepoFactsSource for AbilityAuthorizer<S> {
    fn facts(&self, repo: RepoId) -> Option<gitvault_core::auth::RepoFacts> {
        let f = self.store.repo(repo).ok()??;
        let (owner_id, owner_is_org) = match f.owner {
            Owner::User(id) => (id, false),
            Owner::Org(id) => (id, true),
        };
        Some(gitvault_core::auth::RepoFacts { id: repo, public: f.visibility == Visibility::Public, owner_id, owner_is_org })
    }
}

#[cfg(test)]
mod tests;
