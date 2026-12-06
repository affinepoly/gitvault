//! Who may read, publish, delete and restore a package.
//!
//! Two models, as in legacy:
//!
//! - **Inherited from the repository** (repository-backed packages,
//!   `config/access_control/packages_access.rb` and the `repo_packages_*`
//!   roles in `config/access_control/roles.rb:367-425`): reading needs a
//!   public repository or read access to it; deleting and restoring need
//!   repository admin. The credential narrows: `read:packages` (or
//!   `write:packages`) to read, plus `delete:packages` to delete, plus
//!   `write:packages` to restore.
//! - **Granular** (`PackageRegistry::Package`, decided by the registry
//!   metadata service through package roles): the namespace owner and
//!   organization owners are admins; package collaborators (users and
//!   teams) hold reader, writer or admin roles; public packages are readable
//!   by everyone and internal ones by organization members; when the
//!   package inherits access, the linked repository's roles map onto package
//!   roles (`map_package_access_type`, package_registry/package.rb:388-399).
//!   The credential gate is the `packages_*_v2` roles (roles.rb:426-458).
//!
//! These functions are pure. The API layer gathers the facts (repository
//! permission through the authorization port, package roles and
//! organization membership through lookup ports, the credential through
//! [`crate::ports::PackageCredentials`]) and asks.

use crate::visibility::Visibility;
use crate::{TeamId, UserId};

/// Package roles (`Role.package_reader_role`, `package_writer_role`,
/// `package_admin_role`). Ordered: a higher role includes the lower ones.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum PackageRole {
    Reader,
    Writer,
    Admin,
}

impl PackageRole {
    pub fn as_str(self) -> &'static str {
        match self {
            PackageRole::Reader => "read",
            PackageRole::Writer => "write",
            PackageRole::Admin => "admin",
        }
    }
}

/// Package operations.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PackageOp {
    Read,
    /// Publish a version (`create_package`, `repo_packages_writer`).
    Write,
    Delete,
    Restore,
}

impl PackageOp {
    /// The package role a granular package requires.
    pub fn required_role(self) -> PackageRole {
        match self {
            PackageOp::Read => PackageRole::Reader,
            PackageOp::Write => PackageRole::Writer,
            PackageOp::Delete | PackageOp::Restore => PackageRole::Admin,
        }
    }
}

/// A user's permission on a repository, highest first resolved by the
/// caller.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum RepoPermission {
    None,
    Read,
    Triage,
    Write,
    Maintain,
    Admin,
}

/// `map_package_access_type` (package_registry/package.rb:388-399): read and
/// triage are reader, write and maintain are writer, admin is admin. No
/// access maps to no role.
pub fn role_from_repository(p: RepoPermission) -> Option<PackageRole> {
    match p {
        RepoPermission::None => None,
        RepoPermission::Read | RepoPermission::Triage => Some(PackageRole::Reader),
        RepoPermission::Write | RepoPermission::Maintain => Some(PackageRole::Writer),
        RepoPermission::Admin => Some(PackageRole::Admin),
    }
}

/// What the request's credential permits on packages, independent of the
/// user. A session (or any credential that does not narrow) is
/// [`CredentialAccess::FULL`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CredentialAccess {
    pub read: bool,
    pub write: bool,
    pub delete: bool,
}

impl CredentialAccess {
    pub const FULL: Self = Self { read: true, write: true, delete: true };
    pub const NONE: Self = Self { read: false, write: false, delete: false };

    /// Classic token or OAuth scopes. `write:packages` includes reading
    /// (`oauth_allows_package_read_access?`, egress.rb:52-56);
    /// `delete:packages` is separate and does not include reading.
    pub fn from_scopes<'a>(scopes: impl IntoIterator<Item = &'a str>) -> Self {
        let mut c = Self::NONE;
        for s in scopes {
            match s {
                "read:packages" => c.read = true,
                "write:packages" => {
                    c.read = true;
                    c.write = true;
                }
                "delete:packages" => c.delete = true,
                _ => {}
            }
        }
        c
    }

    /// An installation's (or fine-grained token's) `packages` permission:
    /// read reads; write also publishes, deletes and restores
    /// (`Ability.can_at_least?(:write, permissions["packages"])`,
    /// roles.rb:439-456).
    pub fn from_permission(level: Option<PackageRole>) -> Self {
        match level {
            None => Self::NONE,
            Some(PackageRole::Reader) => Self { read: true, write: false, delete: false },
            Some(_) => Self::FULL,
        }
    }

    /// The credential gate of the granular registry (`packages_reader_v2`,
    /// `packages_deleter_v2`, `packages_restorer_v2`, `packages_writer_v2`):
    /// every operation needs reading, deleting adds `delete:packages`,
    /// restoring and publishing add `write:packages`.
    pub fn permits(&self, op: PackageOp) -> bool {
        match op {
            PackageOp::Read => self.read,
            PackageOp::Write => self.read && self.write,
            PackageOp::Delete => self.read && self.delete,
            PackageOp::Restore => self.read && self.write,
        }
    }
}

/// Facts for a repository-backed package.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RepositoryFacts {
    pub public: bool,
    /// The bare user's permission on the repository; `None` for an
    /// installation, which is decided by its credential alone
    /// (`can_have_granular_permissions?` branch of the roles).
    pub user: Option<RepoPermission>,
}

/// The inherited model (`get_package`, `create_package`, `delete_package`,
/// `restore_package` accesses with the `repo_packages_*` roles).
pub fn repository_allows(op: PackageOp, facts: RepositoryFacts, cred: CredentialAccess) -> bool {
    // `access.allow(:everyone) { context[:repo].public? }` (packages_access.rb:7).
    if op == PackageOp::Read && facts.public {
        return true;
    }
    if !cred.permits(op) {
        return false;
    }
    let need = match op {
        PackageOp::Read => RepoPermission::Read,
        PackageOp::Write => RepoPermission::Write,
        PackageOp::Delete | PackageOp::Restore => RepoPermission::Admin,
    };
    match facts.user {
        Some(p) => p >= need,
        // Installations: `repo.resources.packages.readable_by?/writable_by?`,
        // already folded into the credential.
        None => true,
    }
}

/// The actor's relation to the package's owner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OwnerRelation {
    /// The user namespace itself, or an owner of the organization.
    Owner,
    /// A member of the owning organization.
    Member,
    Outside,
}

/// Facts for a granular package.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GranularFacts {
    pub visibility: Visibility,
    pub relation: OwnerRelation,
    /// The highest role granted to the user directly or through a team.
    pub direct_role: Option<PackageRole>,
    /// The role mapped from the linked repository, when the package
    /// inherits access (`None` otherwise).
    pub repository_role: Option<PackageRole>,
}

/// The effective role on a granular package.
pub fn granular_role(f: GranularFacts) -> Option<PackageRole> {
    if f.relation == OwnerRelation::Owner {
        return Some(PackageRole::Admin);
    }
    let visible = match f.visibility {
        Visibility::Public => Some(PackageRole::Reader),
        Visibility::Internal if f.relation == OwnerRelation::Member => Some(PackageRole::Reader),
        _ => None,
    };
    [visible, f.direct_role, f.repository_role].into_iter().flatten().max()
}

/// Whether the user's role (not the credential) allows `op`.
pub fn granular_allows(op: PackageOp, f: GranularFacts) -> bool {
    granular_role(f).is_some_and(|r| r >= op.required_role())
}

/// A package collaborator.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Collaborator {
    User(UserId),
    Team(TeamId),
}

/// One change of `sync_access_from_repo`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoleChange {
    Grant(Collaborator, PackageRole),
    /// Revoke the old role, then grant the new one.
    Change { who: Collaborator, from: PackageRole, to: PackageRole },
    Revoke(Collaborator, PackageRole),
}

/// `PackageRegistry::Package#sync_access_from_repo` (package_registry/package.rb:242-342)
/// as a plan: repository collaborators get the mapped role (anything
/// unmapped is reader, as legacy's `else` branch), changed roles are
/// replaced, and package roles of actors no longer collaborators are
/// revoked. Legacy stops after 30 pages of collaborators; callers pass the
/// list they could read.
pub fn sync_plan(existing: &[(Collaborator, PackageRole)], collaborators: &[(Collaborator, RepoPermission)]) -> Vec<RoleChange> {
    let mut out = Vec::new();
    for (who, perm) in collaborators {
        let want = role_from_repository(*perm).unwrap_or(PackageRole::Reader);
        match existing.iter().find(|(c, _)| c == who) {
            None => out.push(RoleChange::Grant(*who, want)),
            Some((_, have)) if *have != want => out.push(RoleChange::Change { who: *who, from: *have, to: want }),
            Some(_) => {}
        }
    }
    for (who, have) in existing {
        if !collaborators.iter().any(|(c, _)| c == who) {
            out.push(RoleChange::Revoke(*who, *have));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const OPS: [PackageOp; 4] = [PackageOp::Read, PackageOp::Write, PackageOp::Delete, PackageOp::Restore];

    #[test]
    fn scopes() {
        let r = CredentialAccess::from_scopes(["read:packages"]);
        assert!(r.permits(PackageOp::Read) && !r.permits(PackageOp::Delete) && !r.permits(PackageOp::Restore));
        let d = CredentialAccess::from_scopes(["delete:packages"]);
        assert!(!d.permits(PackageOp::Delete), "delete:packages alone does not read");
        let rd = CredentialAccess::from_scopes(["read:packages", "delete:packages"]);
        assert!(rd.permits(PackageOp::Delete) && !rd.permits(PackageOp::Restore));
        let w = CredentialAccess::from_scopes(["write:packages"]);
        assert!(w.permits(PackageOp::Restore) && w.permits(PackageOp::Write) && !w.permits(PackageOp::Delete));
        assert!(CredentialAccess::from_permission(Some(PackageRole::Writer)).permits(PackageOp::Delete));
        assert!(!CredentialAccess::from_permission(Some(PackageRole::Reader)).permits(PackageOp::Restore));
    }

    #[test]
    fn repository_model() {
        let admin = RepositoryFacts { public: false, user: Some(RepoPermission::Admin) };
        let reader = RepositoryFacts { public: false, user: Some(RepoPermission::Read) };
        let public_stranger = RepositoryFacts { public: true, user: Some(RepoPermission::None) };
        for op in OPS {
            assert!(repository_allows(op, admin, CredentialAccess::FULL));
        }
        assert!(repository_allows(PackageOp::Read, reader, CredentialAccess::FULL));
        assert!(!repository_allows(PackageOp::Delete, reader, CredentialAccess::FULL));
        assert!(repository_allows(PackageOp::Read, public_stranger, CredentialAccess::NONE));
        assert!(!repository_allows(PackageOp::Read, reader, CredentialAccess::NONE));
        assert!(!repository_allows(PackageOp::Delete, admin, CredentialAccess::from_scopes(["read:packages"])));
    }

    #[test]
    fn credentials_only_narrow() {
        // Never wider than the user, never wider than the credential.
        let creds = [
            CredentialAccess::NONE,
            CredentialAccess::FULL,
            CredentialAccess::from_scopes(["read:packages"]),
            CredentialAccess::from_scopes(["write:packages"]),
            CredentialAccess::from_scopes(["read:packages", "delete:packages"]),
        ];
        let perms = [RepoPermission::None, RepoPermission::Read, RepoPermission::Write, RepoPermission::Admin];
        for public in [false, true] {
            for p in perms {
                let facts = RepositoryFacts { public, user: Some(p) };
                for c in creds {
                    for op in OPS {
                        let with = repository_allows(op, facts, c);
                        let user = repository_allows(op, facts, CredentialAccess::FULL);
                        assert!(!with || user);
                        assert!(!with || c.permits(op) || (public && op == PackageOp::Read));
                    }
                }
            }
        }
    }

    #[test]
    fn granular_model() {
        let base = GranularFacts {
            visibility: Visibility::Private,
            relation: OwnerRelation::Outside,
            direct_role: None,
            repository_role: None,
        };
        assert_eq!(granular_role(base), None);
        assert_eq!(granular_role(GranularFacts { relation: OwnerRelation::Owner, ..base }), Some(PackageRole::Admin));
        assert_eq!(granular_role(GranularFacts { visibility: Visibility::Public, ..base }), Some(PackageRole::Reader));
        assert_eq!(granular_role(GranularFacts { visibility: Visibility::Internal, ..base }), None);
        assert_eq!(
            granular_role(GranularFacts { visibility: Visibility::Internal, relation: OwnerRelation::Member, ..base }),
            Some(PackageRole::Reader)
        );
        let writer = GranularFacts { direct_role: Some(PackageRole::Writer), repository_role: Some(PackageRole::Reader), ..base };
        assert!(granular_allows(PackageOp::Write, writer));
        assert!(!granular_allows(PackageOp::Delete, writer));
        let inherited_admin = GranularFacts { repository_role: Some(PackageRole::Admin), ..base };
        assert!(granular_allows(PackageOp::Restore, inherited_admin));
    }

    #[test]
    fn sync() {
        let a = Collaborator::User(UserId(1));
        let b = Collaborator::User(UserId(2));
        let t = Collaborator::Team(TeamId(3));
        let plan = sync_plan(
            &[(a, PackageRole::Reader), (b, PackageRole::Admin)],
            &[(a, RepoPermission::Maintain), (t, RepoPermission::Triage)],
        );
        assert_eq!(
            plan,
            vec![
                RoleChange::Change { who: a, from: PackageRole::Reader, to: PackageRole::Writer },
                RoleChange::Grant(t, PackageRole::Reader),
                RoleChange::Revoke(b, PackageRole::Admin),
            ]
        );
    }
}
