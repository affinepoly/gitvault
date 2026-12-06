//! Repository invitations.
//!
//! Legacy: `packages/repositories/app/models/repository_invitation.rb` and
//! the collaborator checks of `Repository#can_add_user?`
//! (packages/repositories/app/models/repository/membership_dependency.rb:451).

use std::future::Future;

use gitvault_core::error::StorageError;
use gitvault_core::RepoId;
use gitvault_repos::{Account, FieldError, Repository};

use crate::events::{AdminEvent, AdminEvents};

/// `GitVault.invitation_expiry_period` in days (lib/github/config.rb:8733).
pub const EXPIRY_DAYS: i64 = 7;
/// `GitVault.repository_invitation_rate_limit` default (lib/github/config.rb:6578).
pub const DEFAULT_RATE_LIMIT: usize = 50;

/// `enum :permissions` (repository_invitation.rb:50).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum InvitePermission {
    Read,
    Write,
    Admin,
    Triage,
    Maintain,
    TriagePlus,
}

impl InvitePermission {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Write => "write",
            Self::Admin => "admin",
            Self::Triage => "triage",
            Self::Maintain => "maintain",
            Self::TriagePlus => "triage_plus",
        }
    }

    /// `permission_to_ability` (repository_invitation.rb:965): the API names
    /// in `PERMISSIONS` (`pull`, `push`, ...) or the enum names themselves.
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "pull" | "read" => Self::Read,
            "push" | "write" => Self::Write,
            "admin" => Self::Admin,
            "triage" => Self::Triage,
            "maintain" => Self::Maintain,
            "triage_plus" => Self::TriagePlus,
            _ => return None,
        })
    }

    /// `Repository#repository_action_from_role_name!` for a system role
    /// (membership_dependency.rb:977): `Role.clean_action` first.
    pub fn from_role_name(s: &str) -> Option<Self> {
        Self::parse(s.trim().to_lowercase().as_str())
    }

    /// `Role.plan_protected_role?`: triage, triage_plus and maintain.
    pub fn plan_protected(self) -> bool {
        matches!(self, Self::Triage | Self::Maintain | Self::TriagePlus)
    }
}

/// A row of `repository_invitations` for a user invitee. Email invitations
/// and custom roles are not modelled.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Invitation {
    pub id: u64,
    pub repository_id: RepoId,
    pub invitee_id: u64,
    pub inviter_id: u64,
    /// `None` reads as `write` (`permission_string`, repository_invitation.rb:586).
    pub permission: Option<InvitePermission>,
    /// Unix seconds.
    pub created_at: i64,
    /// `false` for invitations that never expire (sponsorship or advisory
    /// workspace, `can_expire?` at repository_invitation.rb:825).
    pub can_expire: bool,
}

impl Invitation {
    pub fn permission_string(&self) -> &'static str {
        self.permission.map_or("write", InvitePermission::as_str)
    }

    /// `invite_expired?` (repository_invitation.rb:707).
    pub fn expired(&self, now: i64) -> bool {
        self.created_at < now - EXPIRY_DAYS * 86_400 && self.can_expire
    }
}

pub trait InvitationStore: Send + Sync {
    /// `repo.repository_invitations`, id order.
    fn list_for_repo(&self, repo: RepoId) -> impl Future<Output = Result<Vec<Invitation>, StorageError>> + Send + '_;
    /// `received_repository_invitations`, id order.
    fn list_for_invitee(&self, user: u64) -> impl Future<Output = Result<Vec<Invitation>, StorageError>> + Send + '_;
    fn get(&self, id: u64) -> impl Future<Output = Result<Option<Invitation>, StorageError>> + Send + '_;
    fn find(&self, repo: RepoId, invitee: u64) -> impl Future<Output = Result<Option<Invitation>, StorageError>> + Send + '_;
    /// Invitations on the repository created at or after `since`.
    fn count_since(&self, repo: RepoId, since: i64) -> impl Future<Output = Result<usize, StorageError>> + Send + '_;
    /// Assigns the id. `Conflict` on the unique `(repository_id, invitee_id)`.
    fn insert(&self, inv: Invitation) -> impl Future<Output = Result<Invitation, StorageError>> + Send + '_;
    fn update(&self, inv: Invitation) -> impl Future<Output = Result<(), StorageError>> + Send + '_;
    fn delete(&self, id: u64) -> impl Future<Output = Result<bool, StorageError>> + Send + '_;
}

/// Repository membership, owned by the authorization domain.
pub trait Collaborators: Send + Sync {
    /// The direct collaborator permission, if the user is one (`repo.member?`).
    fn permission(&self, repo: RepoId, user: u64) -> impl Future<Output = Result<Option<InvitePermission>, StorageError>> + Send + '_;
    /// `add_member_without_validation_or_notifications`.
    fn add(&self, repo: RepoId, user: u64, permission: InvitePermission) -> impl Future<Output = Result<(), StorageError>> + Send + '_;
    /// `update_member`.
    fn update(&self, repo: RepoId, user: u64, permission: InvitePermission) -> impl Future<Output = Result<(), StorageError>> + Send + '_;
    /// Direct or team member of the organization.
    fn is_org_member(&self, org: u64, user: u64) -> impl Future<Output = Result<bool, StorageError>> + Send + '_;
}

/// Facts about the people involved, from the accounts and abuse systems.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InviteFacts {
    /// The invitee is blocked by the owner (or an organization admin).
    pub blocked_by_owner: bool,
    /// The invitee ignores (blocked) the inviter or the owner.
    pub invitee_blocks_inviter: bool,
    pub invitee_suspended: bool,
    /// `expose_triage_plus_role?` for the repository.
    pub triage_plus_enabled: bool,
    /// `fine_grained_permissions_supported?` (plan).
    pub fine_grained_supported: bool,
    /// `RepositoryInvitationRateLimitOverride.overridden?` or rate limiting off.
    pub rate_limit_disabled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InviteError {
    /// `repository.errors` (resource `Repository`).
    Repository(Vec<FieldError>),
    /// The invitation record's errors (resource `RepositoryInvitation`).
    Invitation(Vec<FieldError>),
    Storage(StorageError),
}

impl From<StorageError> for InviteError {
    fn from(e: StorageError) -> Self {
        InviteError::Storage(e)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InviteOutcome {
    /// An invitation the invitee must accept.
    Invited(Invitation),
    /// Added straight away (the invitee is a member of the owning organization).
    Added,
}

fn base(msg: &str) -> InviteError {
    InviteError::Repository(vec![FieldError::new("base", msg)])
}

/// `can_add_user?` (membership_dependency.rb:451), the checks that apply to
/// a user invitee on a repository the inviter administers.
async fn can_add_user<C: Collaborators, S: InvitationStore>(
    members: &C,
    store: &S,
    repo: &Repository,
    invitee: &Account,
    permission: InvitePermission,
    facts: &InviteFacts,
    already_invited: bool,
) -> Result<(), InviteError> {
    if permission == InvitePermission::TriagePlus && !facts.triage_plus_enabled {
        return Err(base("Invalid permission passed"));
    }
    if !already_invited && store.find(repo.id, invitee.id).await?.is_some() {
        return Err(base("User has already been invited"));
    }
    if facts.blocked_by_owner {
        return Err(base("User is blocked"));
    }
    if facts.invitee_blocks_inviter {
        return Err(base("User has blocked you"));
    }
    if facts.invitee_suspended {
        return Err(base("User is suspended"));
    }
    if members.permission(repo.id, invitee.id).await?.is_some() {
        return Err(base("User is already a collaborator"));
    }
    if repo.owner_id == invitee.id {
        return Err(base("Repository owner cannot be a collaborator"));
    }
    Ok(())
}

/// Record validations that apply to a permission
/// (`must_be_org_to_use_roles`, `triage_plus_requires_flag`,
/// repository_invitation.rb:905-925).
fn permission_errors(repo: &Repository, p: Option<InvitePermission>, facts: &InviteFacts) -> Vec<FieldError> {
    let mut errs = Vec::new();
    let Some(p) = p else { return errs };
    if matches!(p, InvitePermission::Triage | InvitePermission::Maintain | InvitePermission::TriagePlus)
        && !matches!(repo.owner_kind, gitvault_repos::AccountKind::Organization)
    {
        errs.push(FieldError::new("permissions", "is invalid"));
    }
    if p == InvitePermission::TriagePlus && !facts.triage_plus_enabled {
        errs.push(FieldError::new("permissions", "is invalid"));
    }
    errs
}

/// `RepositoryInvitation.invite_to_repo` (repository_invitation.rb:97) for a
/// user invitee: members of the owning organization are added directly,
/// everyone else gets an invitation.
#[allow(clippy::too_many_arguments)]
pub async fn invite<S: InvitationStore, C: Collaborators, E: AdminEvents>(
    store: &S,
    members: &C,
    events: &E,
    repo: &Repository,
    invitee: &Account,
    inviter_id: u64,
    permission: InvitePermission,
    facts: &InviteFacts,
    now: i64,
) -> Result<InviteOutcome, InviteError> {
    let org_member = match repo.owner_kind {
        gitvault_repos::AccountKind::Organization => members.is_org_member(repo.owner_id, invitee.id).await?,
        gitvault_repos::AccountKind::User => false,
    };
    if org_member {
        // invite_to_repo_without_confirmation (:175)
        can_add_user(members, store, repo, invitee, permission, facts, false).await?;
        members.add(repo.id, invitee.id, permission).await?;
        return Ok(InviteOutcome::Added);
    }
    // invite_to_repo_with_confirmation (:140)
    can_add_user(members, store, repo, invitee, permission, facts, false).await?;
    let mut errs = Vec::new();
    // validations in declaration order (:30-43)
    if store.find(repo.id, invitee.id).await?.is_some() {
        errs.push(FieldError::new("invitee_id", "has already been taken"));
    }
    if !facts.rate_limit_disabled && store.count_since(repo.id, now - 86_400).await? >= DEFAULT_RATE_LIMIT {
        errs.push(FieldError::new("rate_limit", "exceeded"));
    }
    errs.extend(permission_errors(repo, Some(permission), facts));
    if !errs.is_empty() {
        return Err(InviteError::Invitation(errs));
    }
    let inv = Invitation {
        id: 0,
        repository_id: repo.id,
        invitee_id: invitee.id,
        inviter_id,
        permission: Some(permission),
        created_at: now,
        can_expire: true,
    };
    let saved = match store.insert(inv).await {
        Ok(i) => i,
        Err(StorageError::Conflict { .. }) => {
            return Err(InviteError::Invitation(vec![FieldError::new("invitee_id", "has already been taken")]))
        }
        Err(e) => return Err(e.into()),
    };
    events.emit(AdminEvent::InvitationCreated { repo: repo.id, invitation_id: saved.id });
    Ok(InviteOutcome::Invited(saved))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SetPermissionError {
    /// `ArgumentError`, "Invalid permission <p>".
    InvalidPermission(String),
}

/// `set_permissions` (repository_invitation.rb:632) without the save: the
/// new value and the record errors the save would report.
pub fn set_permission(
    inv: &Invitation,
    repo: &Repository,
    permission: &str,
    facts: &InviteFacts,
) -> Result<(Invitation, Vec<FieldError>), SetPermissionError> {
    let p = InvitePermission::parse(permission).ok_or_else(|| SetPermissionError::InvalidPermission(format!("Invalid permission {permission}")))?;
    let mut out = inv.clone();
    out.permission = Some(p);
    let errs = permission_errors(repo, out.permission, facts);
    Ok((out, errs))
}

/// What `accept!` did (repository_invitation.rb:416). The API answers 204
/// in every case.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AcceptOutcome {
    Accepted,
    /// Expired: the invitation was deleted instead.
    Expired,
    /// `can_add_user?` refused or triage_plus is off: nothing happened.
    Refused,
}

/// `accept!` (repository_invitation.rb:416) by the invitee.
#[allow(clippy::too_many_arguments)]
pub async fn accept<S: InvitationStore, C: Collaborators, E: AdminEvents>(
    store: &S,
    members: &C,
    events: &E,
    inv: &Invitation,
    repo: &Repository,
    invitee: &Account,
    facts: &InviteFacts,
    now: i64,
) -> Result<AcceptOutcome, StorageError> {
    if inv.expired(now) {
        store.delete(inv.id).await?;
        return Ok(AcceptOutcome::Expired);
    }
    let permission = inv.permission.unwrap_or(InvitePermission::Read);
    if permission == InvitePermission::TriagePlus && !facts.triage_plus_enabled {
        return Ok(AcceptOutcome::Refused);
    }
    match can_add_user(members, store, repo, invitee, permission, facts, true).await {
        Ok(()) => {}
        Err(InviteError::Storage(e)) => return Err(e),
        Err(_) => return Ok(AcceptOutcome::Refused),
    }
    members.add(repo.id, invitee.id, permission).await?;
    store.delete(inv.id).await?;
    events.emit(AdminEvent::InvitationAccepted { repo: repo.id, invitation_id: inv.id, user_id: invitee.id });
    Ok(AcceptOutcome::Accepted)
}

/// `reject!` (repository_invitation.rb:470).
pub async fn decline<S: InvitationStore, E: AdminEvents>(store: &S, events: &E, inv: &Invitation) -> Result<(), StorageError> {
    store.delete(inv.id).await?;
    events.emit(AdminEvent::InvitationDeclined { repo: inv.repository_id, invitation_id: inv.id, user_id: inv.invitee_id });
    Ok(())
}

/// `invitation.destroy` by an administrator (repository_invitations.rb:39).
pub async fn rescind<S: InvitationStore, E: AdminEvents>(store: &S, events: &E, inv: &Invitation) -> Result<(), StorageError> {
    store.delete(inv.id).await?;
    events.emit(AdminEvent::InvitationDeleted { repo: inv.repository_id, invitation_id: inv.id });
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::memory::{MemCollaborators, MemInvitations, RecordingEvents};
    use gitvault_repos::{AccountKind, NetworkId, Visibility};

    pub(crate) fn repo(owner_kind: AccountKind) -> Repository {
        Repository {
            id: RepoId::new(1).unwrap(),
            owner_id: 100,
            owner_login: "acme".into(),
            owner_kind,
            name: "app".into(),
            description: None,
            homepage: None,
            visibility: Visibility::Private,
            archived: false,
            locked: false,
            default_branch: "main".into(),
            parent_id: None,
            network_id: NetworkId(1),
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

    #[tokio::test]
    async fn invite_accept_flow() {
        let (s, m, e) = (MemInvitations::default(), MemCollaborators::default(), RecordingEvents::default());
        let r = repo(AccountKind::User);
        let bob = Account::user(7, "bob");
        let f = InviteFacts::default();
        let InviteOutcome::Invited(inv) = invite(&s, &m, &e, &r, &bob, 100, InvitePermission::Write, &f, 1000).await.unwrap() else {
            panic!()
        };
        assert_eq!(
            invite(&s, &m, &e, &r, &bob, 100, InvitePermission::Write, &f, 1000).await,
            Err(InviteError::Repository(vec![FieldError::new("base", "User has already been invited")]))
        );
        assert_eq!(accept(&s, &m, &e, &inv, &r, &bob, &f, 2000).await.unwrap(), AcceptOutcome::Accepted);
        assert_eq!(m.permission(r.id, 7).await.unwrap(), Some(InvitePermission::Write));
        assert!(s.get(inv.id).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn owner_and_roles() {
        let (s, m, e) = (MemInvitations::default(), MemCollaborators::default(), RecordingEvents::default());
        let r = repo(AccountKind::User);
        let f = InviteFacts::default();
        let owner = Account::user(100, "acme");
        assert_eq!(
            invite(&s, &m, &e, &r, &owner, 100, InvitePermission::Write, &f, 0).await,
            Err(InviteError::Repository(vec![FieldError::new("base", "Repository owner cannot be a collaborator")]))
        );
        assert_eq!(
            invite(&s, &m, &e, &r, &Account::user(8, "c"), 100, InvitePermission::Maintain, &f, 0).await,
            Err(InviteError::Invitation(vec![FieldError::new("permissions", "is invalid")]))
        );
    }

    #[tokio::test]
    async fn expired_invitations_are_deleted_on_accept() {
        let (s, m, e) = (MemInvitations::default(), MemCollaborators::default(), RecordingEvents::default());
        let r = repo(AccountKind::User);
        let bob = Account::user(7, "bob");
        let f = InviteFacts::default();
        let InviteOutcome::Invited(inv) = invite(&s, &m, &e, &r, &bob, 100, InvitePermission::Read, &f, 0).await.unwrap() else { panic!() };
        assert_eq!(accept(&s, &m, &e, &inv, &r, &bob, &f, 8 * 86_400).await.unwrap(), AcceptOutcome::Expired);
        assert_eq!(m.permission(r.id, 7).await.unwrap(), None);
    }

    #[test]
    fn set_permission_rules() {
        let r = repo(AccountKind::User);
        let inv = Invitation { id: 1, repository_id: r.id, invitee_id: 7, inviter_id: 100, permission: None, created_at: 0, can_expire: true };
        assert_eq!(inv.permission_string(), "write");
        assert_eq!(set_permission(&inv, &r, "foo", &InviteFacts::default()), Err(SetPermissionError::InvalidPermission("Invalid permission foo".into())));
        let (out, errs) = set_permission(&inv, &r, "pull", &InviteFacts::default()).unwrap();
        assert_eq!((out.permission_string(), errs.len()), ("read", 0));
        let (_, errs) = set_permission(&inv, &r, "triage", &InviteFacts::default()).unwrap();
        assert_eq!(errs, vec![FieldError::new("permissions", "is invalid")]);
    }
}
