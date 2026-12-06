//! Repository operations: create, fork, rename (with redirects), save,
//! visibility, archive, delete, and name lookup through redirects.

use gitvault_core::RepoId;

use crate::model::{Account, Repository, Visibility};
use crate::name::{clean_description, normalize, validate_record, FieldError, NameFacts, RecordCheck};
use crate::store::{RepoStore, StoreError};

/// `CreateRepositoryOrchestration::DEFAULT_FAILURE_MESSAGE`
/// (create_repository_orchestration.rb:9).
pub const CREATE_FAILURE_MESSAGE: &str = "Repository creation failed.";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CreateError {
    /// An orchestration error (`o.errors[:repository]`): message only.
    Rejected(String),
    /// Model validation failed on save: legacy answers
    /// [`CREATE_FAILURE_MESSAGE`] with these errors
    /// (create_repository_orchestration.rb:250-259).
    Invalid(Vec<FieldError>),
    Store(StoreError),
}

/// Attributes for a new repository (`CreateRepositoryAttributes`).
#[derive(Clone, Debug, Default)]
pub struct NewRepo {
    pub name: Option<String>,
    pub description: Option<String>,
    pub homepage: Option<String>,
    pub visibility: Option<Visibility>,
    pub is_template: bool,
    pub has_issues: Option<bool>,
    pub has_projects: Option<bool>,
    pub has_wiki: Option<bool>,
}

async fn facts<S: RepoStore>(store: &S, repo: &Repository) -> Result<NameFacts, StoreError> {
    let taken = store
        .find_by_name(repo.owner_id, &repo.name)
        .await?
        .is_some_and(|r| r.id != repo.id);
    let retired = store.is_retired(&repo.owner_login, &repo.name).await?;
    Ok(NameFacts { taken, retired })
}

/// Orchestration visibility checks (create_repository_orchestration.rb:62-69).
fn internal_visibility_errors(owner: &Account, v: Visibility) -> Vec<String> {
    let mut errs = Vec::new();
    if v == Visibility::Internal {
        if !owner.is_org() {
            errs.push("Only organization-owned repositories can have internal visibility".to_owned());
        }
        if !owner.has_business {
            errs.push(
                "Only organizations associated with an enterprise can set visibility to internal".to_owned(),
            );
        }
    }
    errs
}

/// `RepositoryOrchestration.create_repository` followed by the save.
pub async fn create<S: RepoStore>(
    store: &S,
    owner: &Account,
    req: NewRepo,
    now: i64,
) -> Result<Repository, CreateError> {
    let visibility = req.visibility.unwrap_or(Visibility::Public);
    if let Some(first) = internal_visibility_errors(owner, visibility).into_iter().next() {
        // `o.errors[:repository].first`
        return Err(CreateError::Rejected(first));
    }
    let id = store.allocate_id().await.map_err(CreateError::Store)?;
    let network_id = store.allocate_network().await.map_err(CreateError::Store)?;
    let repo = Repository {
        id,
        owner_id: owner.id,
        owner_login: owner.login.clone(),
        owner_kind: owner.kind,
        name: normalize(req.name.as_deref().unwrap_or("")),
        description: clean_description(req.description),
        homepage: req.homepage,
        visibility,
        archived: false,
        locked: false,
        default_branch: owner.default_new_repo_branch.clone(),
        parent_id: None,
        network_id,
        active: true,
        is_template: req.is_template,
        has_issues: req.has_issues.unwrap_or(true),
        has_projects: req.has_projects.unwrap_or(true),
        has_wiki: req.has_wiki.unwrap_or(true),
        created_at: now,
        updated_at: now,
        pushed_at: None,
    };
    let f = facts(store, &repo).await.map_err(CreateError::Store)?;
    let errs = validate_record(
        &RecordCheck {
            creating: true,
            name: &repo.name,
            name_changed: true,
            description: repo.description.as_deref(),
            description_changed: repo.description.is_some(),
            validate_description_length: true,
            homepage: repo.homepage.as_deref(),
        },
        f,
    );
    if !errs.is_empty() {
        return Err(CreateError::Invalid(errs));
    }
    match store.insert(repo.clone()).await {
        Ok(()) => Ok(repo),
        Err(StoreError::NameTaken) => Err(CreateError::Invalid(vec![FieldError::new(
            "name",
            "already exists on this account",
        )])),
        Err(e) => Err(CreateError::Store(e)),
    }
}

/// Network root of a repository (`Repository#root`): follow `parent_id`.
pub async fn root<S: RepoStore>(store: &S, repo: &Repository) -> Result<Repository, StoreError> {
    let mut cur = repo.clone();
    for _ in 0..64 {
        match cur.parent_id {
            None => return Ok(cur),
            Some(p) => match store.get(p).await? {
                Some(parent) => cur = parent,
                None => return Ok(cur),
            },
        }
    }
    Ok(cur)
}

/// `matches_root_visibility?` (network_dependency.rb:264-266), only meaningful for forks.
pub async fn matches_root_visibility<S: RepoStore>(store: &S, repo: &Repository) -> Result<bool, StoreError> {
    let r = root(store, repo).await?;
    Ok(repo.visibility.is_public() == r.visibility.is_public())
}

/// Creates a fork row: same network as the parent, `parent_id` set, the
/// parent's visibility and default branch. Fork policy checks and the git
/// copy are not part of this unit.
pub async fn fork<S: RepoStore>(
    store: &S,
    parent: &Repository,
    owner: &Account,
    name: Option<&str>,
    now: i64,
) -> Result<Repository, CreateError> {
    let id = store.allocate_id().await.map_err(CreateError::Store)?;
    let repo = Repository {
        id,
        owner_id: owner.id,
        owner_login: owner.login.clone(),
        owner_kind: owner.kind,
        name: normalize(name.unwrap_or(&parent.name)),
        parent_id: Some(parent.id),
        network_id: parent.network_id,
        archived: false,
        locked: false,
        active: true,
        created_at: now,
        updated_at: now,
        pushed_at: parent.pushed_at,
        ..parent.clone()
    };
    let f = facts(store, &repo).await.map_err(CreateError::Store)?;
    let errs = validate_record(
        &RecordCheck {
            creating: true,
            name: &repo.name,
            name_changed: true,
            description: repo.description.as_deref(),
            description_changed: false,
            validate_description_length: true,
            homepage: repo.homepage.as_deref(),
        },
        f,
    );
    if !errs.is_empty() {
        return Err(CreateError::Invalid(errs));
    }
    store.insert(repo.clone()).await.map_err(|e| match e {
        StoreError::NameTaken => CreateError::Invalid(vec![FieldError::new("name", "already exists on this account")]),
        e => CreateError::Store(e),
    })?;
    Ok(repo)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SaveError {
    Invalid(Vec<FieldError>),
    Store(StoreError),
}

/// `repo.save` with the update validations. `before` is the stored row.
pub async fn save<S: RepoStore>(
    store: &S,
    before: &Repository,
    repo: &mut Repository,
    validate_description_length: bool,
    now: i64,
) -> Result<(), SaveError> {
    repo.description = clean_description(repo.description.take());
    let name_changed = before.name != repo.name;
    let f = facts(store, repo).await.map_err(SaveError::Store)?;
    let errs = validate_record(
        &RecordCheck {
            creating: false,
            name: &repo.name,
            name_changed,
            description: repo.description.as_deref(),
            description_changed: before.description != repo.description,
            validate_description_length,
            homepage: repo.homepage.as_deref(),
        },
        f,
    );
    if !errs.is_empty() {
        return Err(SaveError::Invalid(errs));
    }
    repo.updated_at = now;
    match store.update(repo.clone()).await {
        Ok(()) => Ok(()),
        Err(StoreError::NameTaken) => Err(SaveError::Invalid(vec![FieldError::new(
            "name",
            "already exists on this account",
        )])),
        Err(e) => Err(SaveError::Store(e)),
    }
}

/// `Repository#rename` (rename_dependency.rb) through
/// `RenameRepositoryOrchestration` (rename_repository_orchestration.rb):
/// `renamable?` validates the record under the new name; on success the row is
/// saved (with any other pending attribute changes), a redirect from the old
/// `owner/name` is created and redirects shadowed by the new name are removed.
///
/// Errors follow legacy: when the record itself is invalid its errors are
/// returned; otherwise orchestration errors (`same name`) are added to
/// `name` as one joined full message.
pub async fn rename<S: RepoStore>(
    store: &S,
    before: &Repository,
    repo: &mut Repository,
    new_name: &str,
    validate_description_length: bool,
    now: i64,
) -> Result<(), SaveError> {
    let normalized = normalize(new_name);
    if normalized == before.name {
        return Err(SaveError::Invalid(vec![FieldError::new("name", "same name")]));
    }
    let old_nwo = before.name_with_owner();
    repo.name = normalized;
    if let Err(e) = save(store, before, repo, validate_description_length, now).await {
        repo.name = before.name.clone();
        return Err(e);
    }
    store.add_redirect(&old_nwo, repo.id).await.map_err(SaveError::Store)?;
    store
        .delete_redirects(&repo.name_with_owner())
        .await
        .map_err(SaveError::Store)?;
    Ok(())
}

/// `set_visibility` / `toggle_visibility` (visibility_dependency.rb:88-120, 177-186).
/// Errors are the legacy `ArgumentError` messages.
pub async fn set_visibility<S: RepoStore>(
    store: &S,
    repo: &mut Repository,
    owner: &Account,
    visibility: Visibility,
    now: i64,
) -> Result<(), String> {
    if visibility == Visibility::Internal {
        if !owner.is_org() {
            return Err("Only organization-owned repositories can have internal visibility".into());
        }
        if !owner.has_business {
            return Err("Only organizations associated with an enterprise can set visibility to internal".into());
        }
    }
    if repo.visibility == visibility {
        return Ok(());
    }
    repo.visibility = visibility;
    repo.updated_at = now;
    update_stored(store, repo.id, |r| {
        r.visibility = visibility;
        r.updated_at = now;
    })
    .await
    .map_err(|e| format!("{e:?}"))
}

/// Changes one stored column without persisting other unsaved in-memory
/// changes of the caller's copy.
pub async fn update_stored<S: RepoStore>(
    store: &S,
    id: RepoId,
    f: impl FnOnce(&mut Repository),
) -> Result<(), StoreError> {
    let mut fresh = store.get(id).await?.ok_or(StoreError::NotFound)?;
    f(&mut fresh);
    store.update(fresh).await
}

/// `set_archived` / `unset_archived` (archived_dependency.rb:33-88).
pub async fn set_archived<S: RepoStore>(
    store: &S,
    repo: &mut Repository,
    archived: bool,
    now: i64,
) -> Result<(), StoreError> {
    if repo.archived == archived {
        return Ok(());
    }
    repo.archived = archived;
    repo.updated_at = now;
    update_stored(store, repo.id, |r| {
        r.archived = archived;
        r.updated_at = now;
    })
    .await
}

/// `unarchive_blocked?` (archived_dependency.rb:90-92).
pub fn unarchive_blocked(owner: &Account) -> bool {
    owner.is_org() && owner.archived
}

/// `Repository#remove`: soft delete (`active = false`). Disk cleanup runs
/// later in legacy (`synchronous: false`) and is not part of this unit.
pub async fn delete<S: RepoStore>(store: &S, repo: &Repository, now: i64) -> Result<(), StoreError> {
    let mut r = repo.clone();
    r.active = false;
    r.updated_at = now;
    store.update(r).await
}

/// Finds an active repository by owner and name, following rename redirects
/// (redirects to inactive repositories resolve to nothing,
/// repository_redirect.rb:5-13).
pub async fn find_by_nwo<S: RepoStore>(
    store: &S,
    owner: &Account,
    name: &str,
) -> Result<Option<Repository>, StoreError> {
    if let Some(r) = store.find_by_name(owner.id, name).await? {
        return Ok(Some(r));
    }
    let Some(id) = store.resolve_redirect(&format!("{}/{}", owner.login, name)).await? else {
        return Ok(None);
    };
    Ok(store.get(id).await?.filter(|r| r.active))
}

/// Id-based lookup that hides deleted rows (`find_repo!`).
pub async fn find_active<S: RepoStore>(store: &S, id: RepoId) -> Result<Option<Repository>, StoreError> {
    Ok(store.get(id).await?.filter(|r| r.active))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::MemRepoStore;

    fn new(name: &str) -> NewRepo {
        NewRepo { name: Some(name.into()), ..Default::default() }
    }

    #[tokio::test]
    async fn create_normalizes_and_rejects_duplicates_case_insensitively() {
        let s = MemRepoStore::new();
        let owner = Account::user(1, "octo");
        let r = create(&s, &owner, new("Hello World.git"), 10).await.unwrap();
        assert_eq!(r.name, "Hello-World");
        let err = create(&s, &owner, new("hello-world"), 11).await.unwrap_err();
        assert_eq!(
            err,
            CreateError::Invalid(vec![FieldError::new("name", "already exists on this account")])
        );
    }

    #[tokio::test]
    async fn internal_needs_org_with_business() {
        let s = MemRepoStore::new();
        let req = NewRepo { visibility: Some(Visibility::Internal), ..new("x") };
        let err = create(&s, &Account::user(1, "u"), req.clone(), 0).await.unwrap_err();
        assert_eq!(
            err,
            CreateError::Rejected("Only organization-owned repositories can have internal visibility".into())
        );
        let mut org = Account::org(2, "o");
        org.has_business = true;
        assert!(create(&s, &org, req, 0).await.is_ok());
    }

    #[tokio::test]
    async fn rename_adds_redirect_and_clears_shadowed() {
        let s = MemRepoStore::new();
        let owner = Account::user(1, "octo");
        let a = create(&s, &owner, new("a"), 0).await.unwrap();
        let mut r = a.clone();
        rename(&s, &a, &mut r, "b", false, 1).await.unwrap();
        assert_eq!(find_by_nwo(&s, &owner, "a").await.unwrap().unwrap().id, a.id);
        assert_eq!(find_by_nwo(&s, &owner, "b").await.unwrap().unwrap().name, "b");
        // Same name after normalization.
        let before = r.clone();
        let err = rename(&s, &before, &mut r, "b.git", false, 2).await.unwrap_err();
        assert_eq!(err, SaveError::Invalid(vec![FieldError::new("name", "same name")]));
        // A new repo named "a" shadows the redirect.
        let c = create(&s, &owner, new("c"), 3).await.unwrap();
        let mut c2 = c.clone();
        rename(&s, &c, &mut c2, "a", false, 4).await.unwrap();
        assert_eq!(find_by_nwo(&s, &owner, "a").await.unwrap().unwrap().id, c.id);
    }

    #[tokio::test]
    async fn retired_names_are_rejected() {
        let s = MemRepoStore::new();
        s.retire("octo", "old");
        let err = create(&s, &Account::user(1, "octo"), new("old"), 0).await.unwrap_err();
        assert_eq!(
            err,
            CreateError::Invalid(vec![FieldError::new("name", "has been retired and cannot be reused")])
        );
    }

    #[tokio::test]
    async fn forks_share_the_network_and_find_their_root() {
        let s = MemRepoStore::new();
        let parent = create(&s, &Account::user(1, "a"), new("p"), 0).await.unwrap();
        let f = fork(&s, &parent, &Account::user(2, "b"), None, 1).await.unwrap();
        assert_eq!(f.network_id, parent.network_id);
        assert_eq!(f.parent_id, Some(parent.id));
        assert_eq!(root(&s, &f).await.unwrap().id, parent.id);
        assert!(matches_root_visibility(&s, &f).await.unwrap());
    }

    #[tokio::test]
    async fn deleted_repos_are_hidden() {
        let s = MemRepoStore::new();
        let owner = Account::user(1, "octo");
        let r = create(&s, &owner, new("a"), 0).await.unwrap();
        delete(&s, &r, 1).await.unwrap();
        assert!(find_active(&s, r.id).await.unwrap().is_none());
        // The name is free again.
        assert!(create(&s, &owner, new("a"), 2).await.is_ok());
    }
}
