//! How an installation's permissions become repository actions.
//!
//! Legacy: the `permission_sets` of each endpoint in
//! config/access_control/programmatic_access.yaml (git refs: lines
//! 11538-11690), the roles in config/access_control/roles.rb, and
//! `ProtectedBranch#can_override_protection?` for bots
//! (packages/branch_protections/app/models/protected_branch.rb:1676-1677).

use gitvault_core::auth::{Action, Decision};
use gitvault_core::RepoId;

use crate::integration::Account;
use crate::permissions::{self, Level, Permissions, ResourceGroup};
use crate::token::AccessGrant;

/// The level per repository resource that `grant` holds on `repo` (owned
/// by `repo_owner`). Empty when the grant does not reach the repository.
/// Only repository resources are returned: organization, user and
/// enterprise resources never apply to a repository subject.
pub fn repository_permission_levels(grant: &AccessGrant, repo: RepoId, repo_owner: Account) -> Permissions {
    let reaches = match &grant.repositories {
        crate::installation::RepositorySelection::All => repo_owner == grant.target,
        crate::installation::RepositorySelection::Selected(ids) => ids.contains(&repo),
    };
    if !reaches || grant.target.kind == crate::integration::AccountKind::Business {
        return Permissions::new();
    }
    permissions::filter(&grant.permissions, ResourceGroup::Repository)
}

/// The resource and minimum level an action needs from an app, or `None`
/// if no app permission grants it.
///
/// - `ReadRefs`: `contents: read` (get-ref, list-matching-refs, list-refs).
/// - `WriteRef`: `contents: write` (create/update/delete-ref). Legacy also
///   requires `workflows: write` when the update changes files under
///   `.github/workflows` (`workflow_file_edits_rejected`); see gaps.
/// - `BypassBranchProtection`: `administration: write` (protected_branch.rb:1676-1677).
/// - `AdminRepo`: `None`. Legacy `repo.adminable_by?(bot)` resolves through
///   abilities, not one fine-grained permission; this port fails closed.
pub fn required_permission(action: Action) -> Option<(&'static str, Level)> {
    match action {
        Action::ReadRefs => Some(("contents", Level::Read)),
        Action::WriteRef => Some(("contents", Level::Write)),
        Action::BypassBranchProtection => Some(("administration", Level::Write)),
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
    if action == Action::ReadRefs && repo_public {
        return Decision::Allow;
    }
    let Some((resource, min)) = required_permission(action) else {
        return Decision::Deny;
    };
    match repository_permission_levels(grant, repo, repo_owner).get(resource) {
        Some(level) if *level >= min => Decision::Allow,
        _ => Decision::Deny,
    }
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
}
