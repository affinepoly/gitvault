//! The `Migration` record (`packages/import_export/app/models/migration.rb`),
//! its archive file (`migration_file.rb`) and the start-request rules of
//! `Api::Migrations#validate_repositories_data_and_populate_repos`
//! (`app/api/migrations.rb:285-319`).

use gitvault_core::ids::RepoId;
use gitvault_repos::model::{Repository, Visibility};

use crate::state::{MigrationEvent, MigrationState, NoTransitionAllowed};

/// Whether the migration owner is a user or an organization.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OwnerKind {
    User,
    Organization,
}

/// The owner of a migration (`belongs_to :owner, class_name: "User"`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Owner {
    pub id: u64,
    pub login: String,
    pub kind: OwnerKind,
    /// `owner.has_any_trade_restrictions?` (OFAC).
    pub trade_restricted: bool,
}

impl Owner {
    pub fn is_organization(&self) -> bool {
        self.kind == OwnerKind::Organization
    }
}

/// The flags stored on the migration (`MigrationCoordinator#export_later`,
/// `lib/github/migration_coordinator.rb:93-107`). All default to `false`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ExportOptions {
    pub lock_repositories: bool,
    pub exclude_metadata: bool,
    pub exclude_git_data: bool,
    pub exclude_attachments: bool,
    pub exclude_releases: bool,
    pub exclude_owner_projects: bool,
    pub org_metadata_only: bool,
}

/// `Storage::Uploadable::STATES` as used by `MigrationFile`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileState {
    Starter,
    Uploaded,
    Deleted,
}

/// A migration archive (`MigrationFile`). The migration's `file` is the
/// newest one (`has_one :file, -> { order("id DESC") }`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MigrationFile {
    pub id: u64,
    pub guid: String,
    pub name: String,
    pub content_type: String,
    pub size: u64,
    pub state: FileState,
    pub uploader_id: u64,
}

/// A migration row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Migration {
    pub id: u64,
    pub guid: String,
    pub owner: Owner,
    pub creator_id: u64,
    pub state: MigrationState,
    pub options: ExportOptions,
    /// `migration_repositories`, in insertion order.
    pub repository_ids: Vec<RepoId>,
    pub file: Option<MigrationFile>,
    /// Unix seconds.
    pub created_at: i64,
    pub updated_at: i64,
}

impl Migration {
    /// Fires a workflow event. Legacy `on_transition` touches the row
    /// (`migration.rb:120-127`).
    pub fn fire(&mut self, event: MigrationEvent, now: i64) -> Result<(), NoTransitionAllowed> {
        self.state = self.state.transition(event)?;
        self.updated_at = now;
        Ok(())
    }

    /// `migration.exported? && migration.file.present?`: when
    /// `migration_hash` carries `archive_url`
    /// (`app/api/serializer/migrations_dependency.rb:64`).
    pub fn has_archive_url(&self) -> bool {
        self.state == MigrationState::Exported && self.file.is_some()
    }

    /// The public path of the migration (`migrations_dependency.rb:31-35`).
    pub fn public_path(&self) -> String {
        match self.owner.kind {
            OwnerKind::Organization => format!("/orgs/{}/migrations/{}", self.owner.login, self.id),
            OwnerKind::User => format!("/user/migrations/{}", self.id),
        }
    }

    /// GEI migration ids start with `RM_` or `OM_` (`migrations.rb:378`).
    pub fn is_gei_migration_id(id: &str) -> bool {
        id.starts_with("RM_") || id.starts_with("OM_")
    }
}

/// What `export_later` stores before enqueueing the export job.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewMigration {
    pub guid: String,
    pub owner: Owner,
    pub creator_id: u64,
    pub options: ExportOptions,
    pub repository_ids: Vec<RepoId>,
    pub now: i64,
}

/// One entry of the 422 `errors` array of a start request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StartError {
    /// `{resource: "Migration", field: "repositories", index:, code: "invalid_value"}`;
    /// `index` is absent when repositories were given with `org_metadata_only`.
    InvalidValue { index: Option<usize> },
    /// `{resource: "Migration", field: "repositories", code: "missing_field"}`.
    MissingField,
    /// GHES without blob storage (`migrations.rb:306-312`).
    BlobStorageUnconfigured,
}

impl StartError {
    pub const BLOB_STORAGE_MESSAGE: &'static str =
        "Before you can start a migration, you must configure blob storage settings in your management console.";
}

/// Deployment facts the start rules read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StartSettings {
    /// `GitVault.enterprise?`.
    pub enterprise: bool,
    /// `GitVault.migrations_blob_storage_type.present?`.
    pub blob_storage_configured: bool,
}

/// `repo.private? && owner.has_any_trade_restrictions?` (`migrations.rb:328`).
/// Internal repositories are private in legacy.
pub fn ofac_restricted(repo: &Repository, owner: &Owner) -> bool {
    repo.visibility != Visibility::Public && owner.trade_restricted
}

/// The repository lookups of the start rules: `owner.repositories.find_by_name`
/// and `Repository.with_name_with_owner`.
pub trait RepositoryResolver {
    fn find_for_owner(&self, owner_id: u64, name: &str) -> Option<Repository>;
    fn find_by_name_with_owner(&self, nwo: &str) -> Option<Repository>;
}

/// `validate_repositories_data_and_populate_repos`: the repositories to
/// export and the errors, in legacy order.
pub fn validate_repositories(
    resolver: &impl RepositoryResolver,
    names: &[String],
    owner: &Owner,
    org_metadata_only: bool,
    settings: StartSettings,
) -> (Vec<Repository>, Vec<StartError>) {
    let mut repos = Vec::new();
    let mut errors = Vec::new();

    if org_metadata_only && !names.is_empty() {
        errors.push(StartError::InvalidValue { index: None });
        return (repos, errors);
    }

    for (i, name) in names.iter().enumerate() {
        let repo = resolver.find_for_owner(owner.id, name).or_else(|| resolver.find_by_name_with_owner(name));
        match repo {
            Some(r) if r.owner_login == owner.login && !ofac_restricted(&r, owner) => repos.push(r),
            _ => errors.push(StartError::InvalidValue { index: Some(i) }),
        }
    }

    if repos.is_empty() && !org_metadata_only {
        errors.push(StartError::MissingField);
    }

    if settings.enterprise && !settings.blob_storage_configured {
        errors.push(StartError::BlobStorageUnconfigured);
    }

    (repos, errors)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gitvault_repos::model::{AccountKind, NetworkId};

    fn repo(id: u64, owner: &str, name: &str, vis: Visibility) -> Repository {
        Repository {
            id: RepoId::new(id).unwrap(),
            owner_id: 1,
            owner_login: owner.into(),
            owner_kind: AccountKind::Organization,
            name: name.into(),
            description: None,
            homepage: None,
            visibility: vis,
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

    struct Repos(Vec<Repository>);
    impl RepositoryResolver for Repos {
        fn find_for_owner(&self, _owner_id: u64, name: &str) -> Option<Repository> {
            self.0.iter().find(|r| r.owner_login == "acme" && r.name == name).cloned()
        }
        fn find_by_name_with_owner(&self, nwo: &str) -> Option<Repository> {
            self.0.iter().find(|r| r.name_with_owner() == nwo).cloned()
        }
    }

    fn acme(restricted: bool) -> Owner {
        Owner { id: 1, login: "acme".into(), kind: OwnerKind::Organization, trade_restricted: restricted }
    }

    fn store() -> Repos {
        Repos(vec![
            repo(1, "acme", "widgets", Visibility::Public),
            repo(2, "acme", "secret", Visibility::Private),
            repo(3, "other", "thing", Visibility::Public),
        ])
    }

    #[test]
    fn accepts_name_and_name_with_owner() {
        let names = vec!["widgets".to_string(), "acme/secret".to_string()];
        let (repos, errors) = validate_repositories(&store(), &names, &acme(false), false, StartSettings::default());
        assert!(errors.is_empty());
        assert_eq!(repos.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), ["widgets", "secret"]);
    }

    #[test]
    fn foreign_and_unknown_repositories_are_invalid() {
        let names = vec!["other/thing".to_string(), "nope".to_string()];
        let (repos, errors) = validate_repositories(&store(), &names, &acme(false), false, StartSettings::default());
        assert!(repos.is_empty());
        assert_eq!(
            errors,
            [
                StartError::InvalidValue { index: Some(0) },
                StartError::InvalidValue { index: Some(1) },
                StartError::MissingField
            ]
        );
    }

    #[test]
    fn trade_restricted_owner_cannot_export_private() {
        let names = vec!["secret".to_string(), "widgets".to_string()];
        let (repos, errors) = validate_repositories(&store(), &names, &acme(true), false, StartSettings::default());
        assert_eq!(repos.len(), 1);
        assert_eq!(errors, [StartError::InvalidValue { index: Some(0) }]);
    }

    #[test]
    fn org_metadata_only_rejects_repositories() {
        let names = vec!["widgets".to_string()];
        let (_, errors) = validate_repositories(&store(), &names, &acme(false), true, StartSettings::default());
        assert_eq!(errors, [StartError::InvalidValue { index: None }]);
        let (repos, errors) = validate_repositories(&store(), &[], &acme(false), true, StartSettings::default());
        assert!(repos.is_empty() && errors.is_empty());
    }

    #[test]
    fn enterprise_needs_blob_storage() {
        let names = vec!["widgets".to_string()];
        let settings = StartSettings { enterprise: true, blob_storage_configured: false };
        let (_, errors) = validate_repositories(&store(), &names, &acme(false), false, settings);
        assert_eq!(errors, [StartError::BlobStorageUnconfigured]);
    }

    #[test]
    fn public_paths() {
        let m = Migration {
            id: 7,
            guid: "g".into(),
            owner: acme(false),
            creator_id: 1,
            state: MigrationState::Pending,
            options: ExportOptions::default(),
            repository_ids: vec![],
            file: None,
            created_at: 0,
            updated_at: 0,
        };
        assert_eq!(m.public_path(), "/orgs/acme/migrations/7");
        assert!(!m.has_archive_url());
        assert!(Migration::is_gei_migration_id("RM_abc"));
        assert!(!Migration::is_gei_migration_id("12"));
    }
}
