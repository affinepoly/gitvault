//! An account's repository counters as the user and organization
//! serializers show them (`user.repository_counts`):
//! packages/profiles/app/models/user_repository_counts.rb and
//! packages/orgs/app/models/org_repository_counts.rb.

use crate::model::{Repository, Visibility};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RepoCounts {
    /// `public_repos`: owned active public repositories, forks included
    /// (`user.repositories.public_scope.count`).
    pub public_repos: u64,
    /// `total_private_repos`: owned active non-public repositories
    /// (`private_scope`); for organizations internal ones are left out
    /// (`private_not_internal_scope`).
    pub total_private_repos: u64,
    /// `owned_private_repos`: owned active private repositories that are
    /// not locked and are network roots (`total_active_count_by_owner(
    /// visibility: Private, locked: false, network_roots: true)`).
    pub owned_private_repos: u64,
}

/// The counters of the account owning `owned` (its repositories, any
/// state). `organization`: the owner is an organization.
pub fn repository_counts<'a>(owned: impl IntoIterator<Item = &'a Repository>, organization: bool) -> RepoCounts {
    let mut c = RepoCounts::default();
    for r in owned.into_iter().filter(|r| r.active) {
        match r.visibility {
            Visibility::Public => c.public_repos += 1,
            Visibility::Internal => {
                if !organization {
                    c.total_private_repos += 1;
                }
            }
            Visibility::Private => {
                c.total_private_repos += 1;
                if !r.locked && !r.is_fork() {
                    c.owned_private_repos += 1;
                }
            }
        }
    }
    c
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{AccountKind, NetworkId};
    use gitvault_core::RepoId;

    fn repo(id: u64, visibility: Visibility) -> Repository {
        Repository {
            id: RepoId::new(id).unwrap(),
            owner_id: 1,
            owner_login: "o".into(),
            owner_kind: AccountKind::User,
            name: format!("r{id}"),
            description: None,
            homepage: None,
            visibility,
            archived: false,
            locked: false,
            default_branch: "main".into(),
            parent_id: None,
            network_id: NetworkId(id),
            active: true,
            is_template: false,
            has_issues: true,
            has_projects: true,
            has_wiki: true,
            created_at: 0,
            updated_at: 0,
            pushed_at: None,
        }
    }

    #[test]
    fn legacy_scopes() {
        let mut fork = repo(3, Visibility::Private);
        fork.parent_id = Some(RepoId::new(2).unwrap());
        let mut locked = repo(4, Visibility::Private);
        locked.locked = true;
        let mut gone = repo(5, Visibility::Public);
        gone.active = false;
        let all = [repo(1, Visibility::Public), repo(2, Visibility::Private), fork, locked, gone, repo(6, Visibility::Internal)];
        let user = repository_counts(&all, false);
        assert_eq!(user, RepoCounts { public_repos: 1, total_private_repos: 4, owned_private_repos: 1 });
        let org = repository_counts(&all, true);
        assert_eq!(org.total_private_repos, 3, "internal repositories are not private ones for organizations");
    }
}
