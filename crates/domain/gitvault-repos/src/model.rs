//! The repository record and its owner.

use gitvault_authz::{Owner, RepoFacts};
use gitvault_core::RepoId;

/// `Repository::VISIBILITIES` (repository.rb:174-181).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Visibility {
    Public,
    Private,
    Internal,
}

impl Visibility {
    pub const ALL: [Visibility; 3] = [Self::Public, Self::Private, Self::Internal];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Public => "public",
            Self::Private => "private",
            Self::Internal => "internal",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|v| v.as_str() == s)
    }

    /// `public?`. Internal repositories are not public.
    pub fn is_public(self) -> bool {
        self == Self::Public
    }

    /// `private?` in serializers is `!public?`, so internal counts as private.
    pub fn is_private(self) -> bool {
        !self.is_public()
    }

    /// `toggled_visibility` (visibility_dependency.rb:76-78).
    pub fn toggled(self) -> Self {
        if self.is_public() {
            Self::Private
        } else {
            Self::Public
        }
    }
}

/// `RepositoryNetwork#id`. Forks share their root's network.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NetworkId(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccountKind {
    User,
    Organization,
}

/// The owner of a repository: what the repository rules need about a user or
/// organization. Owned by the accounts units; carried here as a value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Account {
    pub id: u64,
    pub login: String,
    pub kind: AccountKind,
    /// `owner.business` present (needed for internal visibility).
    pub has_business: bool,
    /// Archived organization (`unarchive_blocked?`, archived_dependency.rb:90-92).
    pub archived: bool,
    /// Org setting: members may create repositories.
    pub members_can_create_repositories: bool,
    /// Org setting: members with admin on a repository may delete it.
    pub members_can_delete_repositories: bool,
    /// `owner_default_new_repo_branch`.
    pub default_new_repo_branch: String,
    /// `users.created_at`, Unix seconds; `None` when the store does not know it.
    pub created_at: Option<i64>,
    /// `users.updated_at`, Unix seconds.
    pub updated_at: Option<i64>,
}

impl Account {
    pub fn user(id: u64, login: &str) -> Self {
        Self {
            id,
            login: login.to_owned(),
            kind: AccountKind::User,
            has_business: false,
            archived: false,
            members_can_create_repositories: false,
            members_can_delete_repositories: false,
            default_new_repo_branch: "main".into(),
            created_at: None,
            updated_at: None,
        }
    }

    /// The account as created at `now` (Unix seconds): both timestamps set.
    pub fn created(mut self, now: i64) -> Self {
        self.created_at = Some(now);
        self.updated_at = Some(now);
        self
    }

    pub fn org(id: u64, login: &str) -> Self {
        Self {
            kind: AccountKind::Organization,
            members_can_create_repositories: true,
            members_can_delete_repositories: true,
            ..Self::user(id, login)
        }
    }

    pub fn is_org(&self) -> bool {
        self.kind == AccountKind::Organization
    }

    pub fn authz_owner(&self) -> Owner {
        match self.kind {
            AccountKind::User => Owner::User(self.id),
            AccountKind::Organization => Owner::Org(self.id),
        }
    }
}

/// A repository row. Timestamps are Unix seconds (UTC).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Repository {
    pub id: RepoId,
    pub owner_id: u64,
    pub owner_login: String,
    pub owner_kind: AccountKind,
    /// Normalized (`EntityName.normalize`).
    pub name: String,
    pub description: Option<String>,
    pub homepage: Option<String>,
    pub visibility: Visibility,
    pub archived: bool,
    pub locked: bool,
    /// Short branch name.
    pub default_branch: String,
    /// `parent_id`: set for forks.
    pub parent_id: Option<RepoId>,
    pub network_id: NetworkId,
    /// `false` once deleted (legacy soft delete via `active`).
    pub active: bool,
    pub is_template: bool,
    pub has_issues: bool,
    pub has_projects: bool,
    pub has_wiki: bool,
    pub created_at: i64,
    pub updated_at: i64,
    pub pushed_at: Option<i64>,
}

impl Repository {
    pub fn name_with_owner(&self) -> String {
        format!("{}/{}", self.owner_login, self.name)
    }

    pub fn is_fork(&self) -> bool {
        self.parent_id.is_some()
    }

    /// A ref update at `at` (unix seconds): `pushed_at` moves forward only
    /// (`update_repo_timestamps`, hydro_repositories_on_push_job.rb:264-275).
    pub fn record_push(&mut self, at: i64) {
        if self.pushed_at.is_none_or(|p| at > p) {
            self.pushed_at = Some(at);
        }
    }

    pub fn authz_owner(&self) -> Owner {
        match self.owner_kind {
            AccountKind::User => Owner::User(self.owner_id),
            AccountKind::Organization => Owner::Org(self.owner_id),
        }
    }

    /// Facts for `gitvault-authz`. Internal repositories are private to the
    /// permission model (enterprise-member read access is not modelled).
    pub fn authz_facts(&self) -> RepoFacts {
        RepoFacts {
            owner: self.authz_owner(),
            visibility: if self.visibility.is_public() {
                gitvault_authz::Visibility::Public
            } else {
                gitvault_authz::Visibility::Private
            },
            archived: self.archived,
            locked: self.locked,
        }
    }

    /// `gitvault_core::ports::RepoInfo` for the ref endpoints.
    pub fn repo_info(&self) -> gitvault_core::ports::RepoInfo {
        gitvault_core::ports::RepoInfo {
            id: self.id,
            owner_login: self.owner_login.clone(),
            name: self.name.clone(),
            default_branch: self.default_branch.clone(),
            archived: self.archived,
            locked: self.locked,
            merge_queue_enabled: false,
        }
    }
}
