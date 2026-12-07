//! How an installation's permissions become repository actions.
//!
//! Legacy: the `permission_sets` of each endpoint in
//! config/access_control/programmatic_access.yaml (git refs: lines
//! 11538-11690), the roles in config/access_control/roles.rb, and
//! `ProtectedBranch#can_override_protection?` for bots
//! (packages/branch_protections/app/models/protected_branch.rb:1676-1677).

use gitvault_core::auth::{
    AccountFacts, AccountLevel, AccountScope, Action, CredentialGrant, CredentialKind, Decision, Grant, Principal,
    RepoFacts,
};
use gitvault_core::RepoId;

use crate::integration::Account;
use crate::permissions::{self, Level, Permissions, ResourceGroup};
use crate::token::AccessGrant;

/// The level per repository resource that `grant` holds on `repo` (owned
/// by `repo_owner`). Empty when the grant does not reach the repository.
/// Only repository resources are returned: organization, user and
/// enterprise resources never apply to a repository subject.
pub fn repository_permission_levels(grant: &AccessGrant, repo: RepoId, repo_owner: Account) -> Permissions {
    if !reaches(grant, repo, repo_owner) {
        return Permissions::new();
    }
    permissions::filter(&grant.permissions, ResourceGroup::Repository)
}

/// Whether the installation behind `grant` covers the repository (legacy
/// `current_integration_installation_can_see_repo?`).
pub fn reaches(grant: &AccessGrant, repo: RepoId, repo_owner: Account) -> bool {
    let covered = match &grant.repositories {
        crate::installation::RepositorySelection::All => repo_owner == grant.target,
        crate::installation::RepositorySelection::Selected(ids) => ids.contains(&repo),
    };
    covered && grant.target.kind != crate::integration::AccountKind::Business
}

/// The resource and minimum level an action needs from an app, or `None`
/// if no app permission grants it.
///
/// - `ReadRefs`: `contents: read` (get-ref, list-matching-refs, list-refs).
/// - `WriteRef`: `contents: write` (create/update/delete-ref).
/// - `WriteWorkflowRef`: `workflows: write`, on top of `contents: write`
///   (`decide` checks both). Legacy `workflow_file_edits_rejected`
///   (programmatic_access.yaml:11594) and
///   `WorkflowUpdatesPolicy#auth_via_integration_without_workflow_permission`
///   (`repository.resources.workflows.writable_by?(installation)`).
/// - `BypassBranchProtection`: `administration: write` (protected_branch.rb:1676-1677).
/// - `AdminRepo`: `None`. Legacy `repo.adminable_by?(bot)` resolves through
///   abilities, not one fine-grained permission; this port fails closed.
/// - `ReadMetadata`: `metadata: read`, which every installation holds on
///   the repositories it covers (`decide` checks coverage).
/// - `EditRepo`, `DeleteRepo`: `administration: write`
///   (`repo_administration_writer`, `repo_deleter`: roles.rb:662-667, 981-985).
pub fn required_permission(action: Action) -> Option<(&'static str, Level)> {
    match action {
        Action::ReadMetadata => Some(("metadata", Level::Read)),
        Action::EditRepo | Action::DeleteRepo => Some(("administration", Level::Write)),
        Action::ReadRefs => Some(("contents", Level::Read)),
        Action::WriteRef => Some(("contents", Level::Write)),
        Action::WriteWorkflowRef => Some(("workflows", Level::Write)),
        Action::BypassBranchProtection => Some(("administration", Level::Write)),
        Action::WriteStatuses => Some(("statuses", Level::Write)),
        Action::WriteDeployments => Some(("deployments", Level::Write)),
        Action::WriteChecks => Some(("checks", Level::Write)),
        Action::ReadStatuses => Some(("statuses", Level::Read)),
        Action::ReadDeployments => Some(("deployments", Level::Read)),
        Action::ReadChecks => Some(("checks", Level::Read)),
        Action::ReadIssues => Some(("issues", Level::Read)),
        Action::WriteIssues => Some(("issues", Level::Write)),
        Action::ReadPullRequests => Some(("pull_requests", Level::Read)),
        Action::WritePullRequests => Some(("pull_requests", Level::Write)),
        Action::ReadDiscussions => Some(("discussions", Level::Read)),
        Action::WriteDiscussions => Some(("discussions", Level::Write)),
        Action::ReadActions => Some(("actions", Level::Read)),
        Action::WriteActions => Some(("actions", Level::Write)),
        Action::ReadSecrets => Some(("secrets", Level::Read)),
        Action::WriteSecrets => Some(("secrets", Level::Write)),
        Action::ReadVariables => Some(("actions_variables", Level::Read)),
        Action::WriteVariables => Some(("actions_variables", Level::Write)),
        Action::ReadEnvironments => Some(("environments", Level::Read)),
        Action::WriteEnvironments => Some(("environments", Level::Write)),
        Action::ReadAdministration => Some(("administration", Level::Read)),
        Action::ReadPages => Some(("pages", Level::Read)),
        Action::WritePages => Some(("pages", Level::Write)),
        // `pages: write`, plus `administration: write` (`decide`).
        Action::AdminPages => Some(("pages", Level::Write)),
        Action::ReadRepoHooks => Some(("repository_hooks", Level::Read)),
        Action::WriteRepoHooks | Action::AdminRepoHooks => Some(("repository_hooks", Level::Write)),
        // `contents: read`, plus all repositories and `administration:
        // write` (`decide`).
        Action::Fork => Some(("contents", Level::Read)),
        Action::ReadSecurityEvents => Some(("security_events", Level::Read)),
        Action::WriteSecurityEvents => Some(("security_events", Level::Write)),
        Action::AdminRepo => None,
    }
}

/// The decision for an app token. `repo_public` enables the
/// `allows_public_read: true` endpoints: any app may read refs of a public
/// repository (programmatic_access.yaml:11546, :11561, :11576, :11610).
pub fn decide(
    grant: &AccessGrant,
    action: Action,
    repo: RepoId,
    repo_owner: Account,
    repo_public: bool,
) -> Decision {
    if action.public_read() && repo_public {
        return Decision::Allow;
    }
    if action == Action::ReadMetadata {
        return if reaches(grant, repo, repo_owner) { Decision::Allow } else { Decision::Deny };
    }
    let Some((resource, min)) = required_permission(action) else {
        return Decision::Deny;
    };
    let levels = repository_permission_levels(grant, repo, repo_owner);
    let at_least = |r: &str, min: Level| levels.get(r).is_some_and(|l| *l >= min);
    let contents_too = action != Action::WriteWorkflowRef || at_least("contents", Level::Write);
    let administration_too = match action {
        Action::AdminPages => at_least("administration", Level::Write),
        // `installed_on_all_repositories?` on the repository's owner.
        Action::Fork => {
            grant.repositories == crate::installation::RepositorySelection::All
                && at_least("administration", Level::Write)
        }
        _ => true,
    };
    if at_least(resource, min) && contents_too && administration_too {
        Decision::Allow
    } else {
        Decision::Deny
    }
}

/// An installation token's grant as a `gitvault_core::auth::CredentialGrant`,
/// so `CredentialAuthorizer` can apply `decide` to `Principal::Installation`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstallationGrant(pub AccessGrant);

impl CredentialGrant for InstallationGrant {
    fn kind(&self) -> CredentialKind {
        CredentialKind::App
    }

    fn permits(&self, action: Action, repo: &RepoFacts) -> bool {
        let owner = if repo.owner_is_org { Account::org(repo.owner_id) } else { Account::user(repo.owner_id) };
        decide(&self.0, action, repo.id, owner, repo.public) == Decision::Allow
    }

    fn discloses(&self, repo: &RepoFacts) -> bool {
        let owner = if repo.owner_is_org { Account::org(repo.owner_id) } else { Account::user(repo.owner_id) };
        repo.public || reaches(&self.0, repo.id, owner)
    }

    /// The installation targets the account and holds the scope's
    /// permission there (`org.resources.<permission>.readable_by?(bot)`);
    /// `org.can_create_repository?(bot)` is `administration: write`
    /// (roles.rb:927-955). Classic scopes never apply to an installation.
    fn permits_account(&self, scope: &AccountScope, account: &AccountFacts) -> bool {
        let Some((permission, level)) = scope.permission else { return false };
        let level = match level {
            AccountLevel::Read => Level::Read,
            AccountLevel::Write => Level::Write,
            AccountLevel::Admin => Level::Admin,
        };
        self.discloses_account(account) && self.0.permissions.get(permission).is_some_and(|l| *l >= level)
    }

    fn discloses_account(&self, account: &AccountFacts) -> bool {
        let target = if account.is_org { Account::org(account.id) } else { Account::user(account.id) };
        self.0.target == target
    }
}

/// The principal for a server-to-server request with `grant`, acting as
/// the app's bot user `bot_id` (legacy `Bot#ability_delegate` is the installation).
pub fn installation_principal(grant: AccessGrant, bot_id: u64) -> Principal {
    Principal::Installation { installation_id: grant.installation_id.0, bot_id, grant: Grant::new(InstallationGrant(grant)) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::installation::{InstallationId, RepositorySelection};

    fn grant(perms: &[(&str, Level)], repos: RepositorySelection) -> AccessGrant {
        AccessGrant {
            installation_id: InstallationId(1),
            target: Account::org(10),
            permissions: perms.iter().map(|(r, l)| (r.to_string(), *l)).collect(),
            repositories: repos,
            scoped: false,
        }
    }

    #[test]
    fn levels_and_actions() {
        let r1 = RepoId::new(1).unwrap();
        let r2 = RepoId::new(2).unwrap();
        let owner = Account::org(10);
        let g = grant(
            &[("contents", Level::Write), ("members", Level::Read)],
            RepositorySelection::Selected([r1].into()),
        );
        let levels = repository_permission_levels(&g, r1, owner);
        assert_eq!(levels.len(), 1);
        assert_eq!(levels.get("contents"), Some(&Level::Write));
        assert!(repository_permission_levels(&g, r2, owner).is_empty());

        assert_eq!(decide(&g, Action::WriteRef, r1, owner, false), Decision::Allow);
        assert_eq!(decide(&g, Action::ReadRefs, r1, owner, false), Decision::Allow);
        assert_eq!(decide(&g, Action::WriteRef, r2, owner, false), Decision::Deny);
        assert_eq!(decide(&g, Action::ReadRefs, r2, owner, true), Decision::Allow);
        assert_eq!(decide(&g, Action::AdminRepo, r1, owner, false), Decision::Deny);
        assert_eq!(decide(&g, Action::BypassBranchProtection, r1, owner, false), Decision::Deny);

        let read = grant(&[("contents", Level::Read), ("administration", Level::Write)], RepositorySelection::All);
        assert_eq!(decide(&read, Action::WriteRef, r1, owner, false), Decision::Deny);
        assert_eq!(decide(&read, Action::ReadRefs, r1, owner, false), Decision::Allow);
        assert_eq!(decide(&read, Action::BypassBranchProtection, r1, owner, false), Decision::Allow);
        // `All` reaches only the target's own repositories.
        assert_eq!(decide(&read, Action::ReadRefs, r1, Account::org(11), false), Decision::Deny);
    }

    #[test]
    fn status_deployment_and_check_reads_need_their_permission() {
        let r1 = RepoId::new(1).unwrap();
        let owner = Account::org(10);
        let sel = || RepositorySelection::Selected([r1].into());
        let contents = grant(&[("contents", Level::Write)], sel());
        for (perm, a) in
            [("statuses", Action::ReadStatuses), ("deployments", Action::ReadDeployments), ("checks", Action::ReadChecks)]
        {
            assert_eq!(decide(&contents, a, r1, owner, false), Decision::Deny, "{a:?}");
            assert_eq!(decide(&contents, a, r1, owner, true), Decision::Allow, "{a:?}");
            assert_eq!(decide(&grant(&[(perm, Level::Read)], sel()), a, r1, owner, false), Decision::Allow, "{a:?}");
        }
    }

    #[test]
    fn workflow_writes_need_workflows_and_contents() {
        let r1 = RepoId::new(1).unwrap();
        let owner = Account::org(10);
        let sel = || RepositorySelection::Selected([r1].into());
        let c = grant(&[("contents", Level::Write)], sel());
        assert_eq!(decide(&c, Action::WriteWorkflowRef, r1, owner, false), Decision::Deny);
        let w = grant(&[("workflows", Level::Write)], sel());
        assert_eq!(decide(&w, Action::WriteWorkflowRef, r1, owner, false), Decision::Deny);
        let both = grant(&[("contents", Level::Write), ("workflows", Level::Write)], sel());
        assert_eq!(decide(&both, Action::WriteWorkflowRef, r1, owner, false), Decision::Allow);
    }

    #[test]
    fn installation_principal_goes_through_the_credential_authorizer() {
        use gitvault_core::auth::{Authorizer, CredentialAuthorizer};
        use gitvault_core::memory::{DenyAll, MemRepoFacts};
        let r1 = RepoId::new(1).unwrap();
        let facts = MemRepoFacts::default();
        facts.insert(RepoFacts { id: r1, public: false, owner_id: 10, owner_is_org: true });
        let p = installation_principal(grant(&[("contents", Level::Write)], RepositorySelection::All), 500);
        assert_eq!(p.actor_id(), Some(500));
        assert_eq!(p.user_id(), None);
        // The user layer is not consulted for installations.
        let a = CredentialAuthorizer::new(DenyAll, facts);
        assert_eq!(a.decide(&p, Action::WriteRef, r1), Decision::Allow);
        assert_eq!(a.decide(&p, Action::WriteWorkflowRef, r1), Decision::Deny);
        assert_eq!(a.decide(&p, Action::WriteRef, RepoId::new(2).unwrap()), Decision::Deny);
    }

    #[test]
    fn installations_pass_account_scopes_by_permission_on_their_target() {
        use gitvault_core::auth::account as acct;
        let g = InstallationGrant(grant(
            &[("members", Level::Write), ("organization_administration", Level::Read)],
            RepositorySelection::All,
        ));
        let o = AccountFacts { id: 10, is_org: true };
        assert!(g.permits_account(&acct::READ_ORG_MEMBERS, &o));
        assert!(g.permits_account(&acct::MANAGE_ORG_USERS, &o));
        assert!(g.permits_account(&acct::VIEW_ORG_SETTINGS, &o));
        assert!(!g.permits_account(&acct::UPDATE_ORG, &o));
        // Another account, and verbs without a granular permission.
        assert!(!g.permits_account(&acct::READ_ORG_MEMBERS, &AccountFacts { id: 11, is_org: true }));
        assert!(!g.permits_account(&acct::WRITE_MIGRATION, &o));
        // The principal refuses verbs not enabled for installations.
        let p = installation_principal(g.0.clone(), 500);
        assert_eq!(p.account_credential(&acct::READ_ORG_MEMBERS, &o), Ok(()));
        assert_eq!(
            p.account_credential(&acct::LIST_USER_EMAILS, &o),
            Err(Some("Resource not accessible by integration"))
        );
        assert_eq!(p.account_credential(&acct::UPDATE_ORG, &o), Err(Some("Resource not accessible by integration")));
        assert_eq!(p.account_credential(&acct::UPDATE_ORG, &AccountFacts { id: 11, is_org: true }), Err(None));
    }

    /// Installations on the repository-resource actions: each needs its
    /// permission; public reads are open to any app; pages admin and fork
    /// need more.
    #[test]
    fn resource_actions_need_their_permission() {
        let owner = Account::org(10);
        let r1 = RepoId::new(1).unwrap();
        #[rustfmt::skip]
        let table: &[(&str, Action, Action)] = &[
            ("issues", Action::ReadIssues, Action::WriteIssues),
            ("pull_requests", Action::ReadPullRequests, Action::WritePullRequests),
            ("discussions", Action::ReadDiscussions, Action::WriteDiscussions),
            ("actions", Action::ReadActions, Action::WriteActions),
            ("secrets", Action::ReadSecrets, Action::WriteSecrets),
            ("actions_variables", Action::ReadVariables, Action::WriteVariables),
            ("environments", Action::ReadEnvironments, Action::WriteEnvironments),
            ("administration", Action::ReadAdministration, Action::EditRepo),
            ("pages", Action::ReadPages, Action::WritePages),
            ("repository_hooks", Action::ReadRepoHooks, Action::AdminRepoHooks),
            ("security_events", Action::ReadSecurityEvents, Action::WriteSecurityEvents),
        ];
        let sel = || RepositorySelection::Selected([r1].into_iter().collect());
        for (perm, read, write) in table {
            let r = grant(&[(perm, Level::Read)], sel());
            let w = grant(&[(perm, Level::Write)], sel());
            assert_eq!(decide(&r, *read, r1, owner, false), Decision::Allow, "{perm}");
            assert_eq!(decide(&r, *write, r1, owner, false), Decision::Deny, "{perm}");
            assert_eq!(decide(&w, *write, r1, owner, false), Decision::Allow, "{perm}");
        }
        let none = grant(&[], sel());
        for a in [Action::ReadIssues, Action::ReadPullRequests, Action::ReadDiscussions, Action::ReadActions] {
            assert_eq!(decide(&none, a, r1, owner, true), Decision::Allow, "{a:?} public");
        }
        for a in [
            Action::ReadSecrets,
            Action::ReadVariables,
            Action::ReadEnvironments,
            Action::ReadAdministration,
            Action::ReadPages,
            Action::ReadRepoHooks,
        ] {
            assert_eq!(decide(&none, a, r1, owner, true), Decision::Deny, "{a:?} never public");
        }
        let pages = grant(&[("pages", Level::Write)], sel());
        assert_eq!(decide(&pages, Action::AdminPages, r1, owner, false), Decision::Deny);
        let pages = grant(&[("pages", Level::Write), ("administration", Level::Write)], sel());
        assert_eq!(decide(&pages, Action::AdminPages, r1, owner, false), Decision::Allow);
        let fork = [("contents", Level::Read), ("administration", Level::Write)];
        assert_eq!(decide(&grant(&fork, sel()), Action::Fork, r1, owner, false), Decision::Deny);
        assert_eq!(decide(&grant(&fork, RepositorySelection::All), Action::Fork, r1, owner, false), Decision::Allow);
    }
}
