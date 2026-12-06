//! Who may read, write or administer a project.
//!
//! Legacy asks authzd (`read_project`, `write_project`, `admin_project`,
//! `MemexProject::PermissionsDependency`) and the REST roles in
//! `config/access_control/roles.rb:3271-3345` (`project_v2_reader`,
//! `project_v2_lister`, `project_v2_writer`). The authzd policy itself is
//! not in the legacy tree; this is the documented model it implements:
//!
//! - a public project is readable by everyone (the reader role checks
//!   `project.public?` before anything else);
//! - the owning user administers a user-owned project;
//! - organization owners administer organization projects;
//! - organization members get the project's org-wide base role
//!   (`organization_wide_role`);
//! - collaborator grants (users, and teams of the owning organization) give
//!   their role (`grant_role`);
//! - the highest of these wins.
//!
//! Credentials only narrow (fundamental 07, decision 5): a token or app
//! principal must also be permitted by its grant, which
//! [`ProjectCredentialPolicy`] answers (legacy scopes `read:project` /
//! `project`, fine-grained `organization_projects`). Bots never reach
//! user-owned projects (`async_user_project_bot_access?`).

use gitvault_authz::OrgRole;
use gitvault_core::auth::Principal;

use crate::model::{Collaborator, CollaboratorActor, OwnerKind, OwnerRef, Project, ProjectRole};

/// Facts about the acting user that the decision needs, resolved by the
/// caller (through [`crate::store::Membership`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ViewerFacts {
    /// Role in the owning organization, if the project is org-owned.
    pub org_role: Option<OrgRole>,
    /// Teams the user belongs to (of any organization; only grants on the
    /// project matter).
    pub team_ids: Vec<u64>,
}

/// What a narrowing credential permits on an owner's projects.
pub trait ProjectCredentialPolicy: Send + Sync {
    /// Called only for principals carrying a grant (token users and
    /// installations). `need` is `Read` or `Write` (`Admin` is never granted
    /// to a credential through the REST endpoints).
    fn permits(&self, principal: &Principal, owner: OwnerRef, need: ProjectRole) -> bool;
}

/// Denies every narrowed credential. The default until the credential
/// grants carry project permissions (see the crate docs).
#[derive(Clone, Copy, Debug, Default)]
pub struct DenyNarrowedCredentials;

impl ProjectCredentialPolicy for DenyNarrowedCredentials {
    fn permits(&self, _: &Principal, _: OwnerRef, _: ProjectRole) -> bool {
        false
    }
}

/// The user's own role on the project, before credential narrowing.
pub fn user_role(user_id: u64, project: &Project, collaborators: &[Collaborator], facts: &ViewerFacts) -> Option<ProjectRole> {
    let mut role = None;
    match project.owner.kind {
        OwnerKind::User if project.owner.id == user_id => return Some(ProjectRole::Admin),
        OwnerKind::User => {}
        OwnerKind::Organization => match facts.org_role {
            Some(OrgRole::Owner) => return Some(ProjectRole::Admin),
            Some(OrgRole::Member) => role = project.org_wide_role.role(),
            None => {}
        },
    }
    for c in collaborators {
        let applies = match c.actor {
            CollaboratorActor::User(id) => id == user_id,
            // Team grants only exist on organization projects (`remove_collaborators`
            // refuses teams on user-owned projects).
            CollaboratorActor::Team(id) => project.owner.kind == OwnerKind::Organization && facts.team_ids.contains(&id),
        };
        if applies {
            role = role.max(Some(c.role));
        }
    }
    role
}

/// Whether the principal may act on the project at level `need`.
pub fn allowed(
    principal: &Principal,
    project: &Project,
    collaborators: &[Collaborator],
    facts: &ViewerFacts,
    policy: &dyn ProjectCredentialPolicy,
    need: ProjectRole,
) -> bool {
    if need == ProjectRole::Read && project.public {
        return true;
    }
    match principal {
        Principal::Anonymous => false,
        Principal::Installation { .. } => {
            project.owner.kind == OwnerKind::Organization && policy.permits(principal, project.owner, need)
        }
        Principal::Actor { id, .. } => {
            if principal.grant().is_some() && !policy.permits(principal, project.owner, need) {
                return false;
            }
            user_role(*id, project, collaborators, facts).is_some_and(|r| r >= need)
        }
    }
}

/// `project_v2_lister` (roles.rb:3292): listing a user's projects needs
/// nothing; listing an organization's projects needs a credential that may
/// read its projects. Each project is then filtered with [`allowed`].
pub fn may_list(principal: &Principal, owner: OwnerRef, policy: &dyn ProjectCredentialPolicy) -> bool {
    match (owner.kind, principal) {
        (OwnerKind::User, Principal::Installation { .. }) => false,
        (OwnerKind::User, _) | (_, Principal::Anonymous) => true,
        (OwnerKind::Organization, p) if p.grant().is_some() => policy.permits(p, owner, ProjectRole::Read),
        (OwnerKind::Organization, _) => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::OrgWideRole;

    fn project(owner: OwnerRef, public: bool) -> Project {
        Project {
            id: 1,
            owner,
            number: 1,
            creator_id: 1,
            title: None,
            description: None,
            short_description: None,
            public,
            closed_at: None,
            deleted_at: None,
            deleted_by: None,
            is_template: false,
            org_wide_role: OrgWideRole::Read,
            created_at: 0,
            updated_at: 0,
        }
    }

    #[test]
    fn roles() {
        let p = project(OwnerRef::org(9), false);
        let member = ViewerFacts { org_role: Some(OrgRole::Member), team_ids: vec![5] };
        assert_eq!(user_role(2, &p, &[], &member), Some(ProjectRole::Read));
        let team = [Collaborator { actor: CollaboratorActor::Team(5), role: ProjectRole::Write }];
        assert_eq!(user_role(2, &p, &team, &member), Some(ProjectRole::Write));
        let owner = ViewerFacts { org_role: Some(OrgRole::Owner), team_ids: vec![] };
        assert_eq!(user_role(2, &p, &[], &owner), Some(ProjectRole::Admin));
        assert_eq!(user_role(2, &p, &[], &ViewerFacts::default()), None);

        let up = project(OwnerRef::user(2), false);
        assert_eq!(user_role(2, &up, &[], &ViewerFacts::default()), Some(ProjectRole::Admin));
    }

    #[test]
    fn public_read_and_anonymous() {
        let p = project(OwnerRef::user(2), true);
        let f = ViewerFacts::default();
        assert!(allowed(&Principal::Anonymous, &p, &[], &f, &DenyNarrowedCredentials, ProjectRole::Read));
        assert!(!allowed(&Principal::Anonymous, &p, &[], &f, &DenyNarrowedCredentials, ProjectRole::Write));
        assert!(allowed(&Principal::actor(2), &p, &[], &f, &DenyNarrowedCredentials, ProjectRole::Write));
    }
}
