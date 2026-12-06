//! In-memory adapters for the ports.

use std::collections::{HashMap, HashSet};
use std::future::{ready, Future};
use std::sync::Mutex;

use gitvault_core::error::StorageError;
use gitvault_core::ids::RepoId;
use gitvault_repos::model::Repository;

use crate::export::facts::*;
use crate::import::resource::MigratableResource;
use crate::migration::{FileState, Migration, MigrationFile, NewMigration, Owner, OwnerKind};
use crate::ports::*;
use crate::state::MigrationState;
use crate::tar::Entry;

type R<T> = Result<T, StorageError>;

#[derive(Default)]
pub struct MemMigrationStore {
    rows: Mutex<Vec<Migration>>,
}

impl MemMigrationStore {
    pub fn all(&self) -> Vec<Migration> {
        self.rows.lock().unwrap().clone()
    }
    /// Replaces or adds a row as is (tests).
    pub fn put(&self, m: Migration) {
        let mut rows = self.rows.lock().unwrap();
        rows.retain(|r| r.id != m.id);
        rows.push(m);
    }
}

impl MigrationStore for MemMigrationStore {
    fn insert(&self, new: NewMigration) -> impl Future<Output = R<Migration>> + Send + '_ {
        let mut rows = self.rows.lock().unwrap();
        let id = rows.iter().map(|r| r.id).max().unwrap_or(0) + 1;
        let m = Migration {
            id,
            guid: new.guid,
            owner: new.owner,
            creator_id: new.creator_id,
            state: MigrationState::Pending,
            options: new.options,
            repository_ids: new.repository_ids,
            file: None,
            created_at: new.now,
            updated_at: new.now,
        };
        rows.push(m.clone());
        ready(Ok(m))
    }

    fn get(&self, owner_id: u64, id: u64) -> impl Future<Output = R<Option<Migration>>> + Send + '_ {
        ready(Ok(self.rows.lock().unwrap().iter().find(|m| m.owner.id == owner_id && m.id == id).cloned()))
    }

    fn get_by_guid<'a>(&'a self, guid: &'a str) -> impl Future<Output = R<Option<Migration>>> + Send + 'a {
        ready(Ok(self.rows.lock().unwrap().iter().find(|m| m.guid == guid).cloned()))
    }

    fn list_for_owner(&self, owner_id: u64) -> impl Future<Output = R<Vec<Migration>>> + Send + '_ {
        let mut rows: Vec<Migration> = self.rows.lock().unwrap().iter().filter(|m| m.owner.id == owner_id).cloned().collect();
        rows.sort_by(|a, b| b.created_at.cmp(&a.created_at).then(b.id.cmp(&a.id)));
        ready(Ok(rows))
    }

    fn update<'a>(&'a self, m: &'a Migration) -> impl Future<Output = R<()>> + Send + 'a {
        let mut rows = self.rows.lock().unwrap();
        let res = match rows.iter_mut().find(|r| r.id == m.id) {
            Some(r) => {
                *r = m.clone();
                Ok(())
            }
            None => Err(StorageError::Other("migration not found".into())),
        };
        ready(res)
    }
}

/// Repositories with a migration lock flag.
#[derive(Default)]
pub struct MemMigrationRepos {
    repos: Mutex<Vec<Repository>>,
    locked: Mutex<HashSet<RepoId>>,
}

impl MemMigrationRepos {
    pub fn insert(&self, r: Repository) {
        self.repos.lock().unwrap().push(r);
    }
    pub fn is_locked(&self, id: RepoId) -> bool {
        self.locked.lock().unwrap().contains(&id)
    }
}

impl MigrationRepos for MemMigrationRepos {
    fn get(&self, id: RepoId) -> impl Future<Output = R<Option<Repository>>> + Send + '_ {
        ready(Ok(self.repos.lock().unwrap().iter().find(|r| r.id == id).cloned()))
    }
    fn find_for_owner<'a>(&'a self, owner_id: u64, name: &'a str) -> impl Future<Output = R<Option<Repository>>> + Send + 'a {
        let lower = name.to_lowercase();
        ready(Ok(self.repos.lock().unwrap().iter().find(|r| r.owner_id == owner_id && r.name.to_lowercase() == lower).cloned()))
    }
    fn find_by_name_with_owner<'a>(&'a self, nwo: &'a str) -> impl Future<Output = R<Option<Repository>>> + Send + 'a {
        let lower = nwo.to_lowercase();
        ready(Ok(self.repos.lock().unwrap().iter().find(|r| r.name_with_owner().to_lowercase() == lower).cloned()))
    }
    fn lock_for_migration(&self, id: RepoId) -> impl Future<Output = R<()>> + Send + '_ {
        self.locked.lock().unwrap().insert(id);
        ready(Ok(()))
    }
    fn locked_on_migration(&self, id: RepoId) -> impl Future<Output = R<bool>> + Send + '_ {
        ready(Ok(self.is_locked(id)))
    }
    fn unlock_excluding_descendants(&self, id: RepoId) -> impl Future<Output = R<()>> + Send + '_ {
        self.locked.lock().unwrap().remove(&id);
        ready(Ok(()))
    }
}

/// Archives in memory; download URLs are `<base>/<guid>?actor=<id>`.
pub struct MemArchives {
    pub url_base: String,
    blobs: Mutex<HashMap<String, Vec<u8>>>,
    downloads: Mutex<Vec<String>>,
    destroyed: Mutex<Vec<String>>,
    next: Mutex<u64>,
}

impl MemArchives {
    pub fn new(url_base: &str) -> Self {
        Self {
            url_base: url_base.into(),
            blobs: Mutex::default(),
            downloads: Mutex::default(),
            destroyed: Mutex::default(),
            next: Mutex::new(0),
        }
    }
    pub fn downloads(&self) -> Vec<String> {
        self.downloads.lock().unwrap().clone()
    }
    pub fn destroyed(&self) -> Vec<String> {
        self.destroyed.lock().unwrap().clone()
    }
}

impl ArchiveStorage for MemArchives {
    fn store<'a>(&'a self, migration: &'a Migration, name: &'a str, bytes: Vec<u8>, uploader_id: u64) -> impl Future<Output = R<MigrationFile>> + Send + 'a {
        let mut n = self.next.lock().unwrap();
        *n += 1;
        let guid = format!("{}-{}", migration.guid, *n);
        let file = MigrationFile {
            id: *n,
            guid: guid.clone(),
            name: name.into(),
            content_type: "application/x-gzip".into(),
            size: bytes.len() as u64,
            state: FileState::Uploaded,
            uploader_id,
        };
        self.blobs.lock().unwrap().insert(guid, bytes);
        ready(Ok(file))
    }
    fn record_download<'a>(&'a self, file: &'a MigrationFile) -> impl Future<Output = R<()>> + Send + 'a {
        self.downloads.lock().unwrap().push(file.guid.clone());
        ready(Ok(()))
    }
    fn download_url<'a>(&'a self, file: &'a MigrationFile, actor_id: u64) -> impl Future<Output = R<String>> + Send + 'a {
        ready(Ok(format!("{}/{}?actor={actor_id}", self.url_base, file.guid)))
    }
    fn destroy<'a>(&'a self, file: &'a MigrationFile) -> impl Future<Output = R<()>> + Send + 'a {
        self.blobs.lock().unwrap().remove(&file.guid);
        self.destroyed.lock().unwrap().push(file.guid.clone());
        ready(Ok(()))
    }
    fn read<'a>(&'a self, file: &'a MigrationFile) -> impl Future<Output = R<Option<Vec<u8>>>> + Send + 'a {
        ready(Ok(self.blobs.lock().unwrap().get(&file.guid).cloned()))
    }
}

/// Records enqueued jobs.
#[derive(Default)]
pub struct MemJobs {
    pub exports: Mutex<Vec<u64>>,
    pub destroys: Mutex<Vec<u64>>,
}

impl MigrationJobs for MemJobs {
    fn enqueue_export<'a>(&'a self, migration: &'a Migration) -> impl Future<Output = R<()>> + Send + 'a {
        self.exports.lock().unwrap().push(migration.id);
        ready(Ok(()))
    }
    fn enqueue_destroy_file<'a>(&'a self, migration: &'a Migration) -> impl Future<Output = R<()>> + Send + 'a {
        self.destroys.lock().unwrap().push(migration.id);
        ready(Ok(()))
    }
}

/// An export source over plain collections.
#[derive(Default, Clone)]
pub struct MemExportSource {
    pub users: Vec<UserFacts>,
    pub organizations: Vec<OrganizationFacts>,
    pub repositories: Vec<RepositoryFacts>,
    pub teams: Vec<TeamFacts>,
    pub protected_branches: Vec<ProtectedBranchFacts>,
    pub milestones: Vec<MilestoneFacts>,
    pub issues: Vec<IssueFacts>,
    pub pull_requests: Vec<PullRequestFacts>,
    pub reviews: Vec<ReviewFacts>,
    pub issue_comments: Vec<IssueCommentFacts>,
    pub releases: Vec<ReleaseFacts>,
    pub attachments: Vec<(RepoId, AttachmentFacts)>,
    pub git: Vec<(RepoId, bool, Vec<Entry>)>,
    pub assets: HashMap<String, Vec<u8>>,
    /// `(actor, owner)` pairs that may administer the owner.
    pub admins: Vec<(u64, u64)>,
}

impl ExportSource for MemExportSource {
    fn user(&self, id: u64) -> impl Future<Output = R<Option<UserFacts>>> + Send + '_ {
        ready(Ok(self.users.iter().find(|u| u.id == id).cloned()))
    }
    fn organization(&self, id: u64) -> impl Future<Output = R<Option<OrganizationFacts>>> + Send + '_ {
        ready(Ok(self.organizations.iter().find(|o| o.id == id).cloned()))
    }
    fn repository(&self, id: RepoId) -> impl Future<Output = R<Option<RepositoryFacts>>> + Send + '_ {
        ready(Ok(self.repositories.iter().find(|r| r.repo.id == id).cloned()))
    }
    fn teams(&self, org_id: u64) -> impl Future<Output = R<Vec<TeamFacts>>> + Send + '_ {
        ready(Ok(self.teams.iter().filter(|t| t.org_id == org_id).cloned().collect()))
    }
    fn protected_branches(&self, repo: RepoId) -> impl Future<Output = R<Vec<ProtectedBranchFacts>>> + Send + '_ {
        ready(Ok(self.protected_branches.iter().filter(|p| p.repo == Some(repo)).cloned().collect()))
    }
    fn milestones(&self, repo: RepoId) -> impl Future<Output = R<Vec<MilestoneFacts>>> + Send + '_ {
        ready(Ok(self.milestones.iter().filter(|m| m.repo == repo).cloned().collect()))
    }
    fn issues(&self, repo: RepoId) -> impl Future<Output = R<Vec<IssueFacts>>> + Send + '_ {
        ready(Ok(self.issues.iter().filter(|i| i.repo == repo && i.pull_request_id.is_none()).cloned().collect()))
    }
    fn pull_requests(&self, repo: RepoId) -> impl Future<Output = R<Vec<PullRequestFacts>>> + Send + '_ {
        ready(Ok(self.pull_requests.iter().filter(|p| p.issue.repo == repo).cloned().collect()))
    }
    fn reviews(&self, repo: RepoId) -> impl Future<Output = R<Vec<ReviewFacts>>> + Send + '_ {
        let prs: HashSet<u64> = self.pull_requests.iter().filter(|p| p.issue.repo == repo).map(|p| p.id).collect();
        ready(Ok(self.reviews.iter().filter(|r| prs.contains(&r.pull_request_id)).cloned().collect()))
    }
    fn issue_comments(&self, repo: RepoId) -> impl Future<Output = R<Vec<IssueCommentFacts>>> + Send + '_ {
        let issues: HashSet<u64> = self
            .issues
            .iter()
            .filter(|i| i.repo == repo)
            .map(|i| i.id)
            .chain(self.pull_requests.iter().filter(|p| p.issue.repo == repo).map(|p| p.issue.id))
            .collect();
        ready(Ok(self.issue_comments.iter().filter(|c| issues.contains(&c.issue_id)).cloned().collect()))
    }
    fn releases(&self, repo: RepoId) -> impl Future<Output = R<Vec<ReleaseFacts>>> + Send + '_ {
        ready(Ok(self.releases.iter().filter(|r| r.repo == repo).cloned().collect()))
    }
    fn attachments(&self, repo: RepoId) -> impl Future<Output = R<Vec<AttachmentFacts>>> + Send + '_ {
        ready(Ok(self.attachments.iter().filter(|(r, _)| *r == repo).map(|(_, a)| a.clone()).collect()))
    }
    fn git_files(&self, repo: RepoId, wiki: bool) -> impl Future<Output = R<Vec<Entry>>> + Send + '_ {
        ready(Ok(self.git.iter().filter(|(r, w, _)| *r == repo && *w == wiki).flat_map(|(_, _, e)| e.clone()).collect()))
    }
    fn asset<'a>(&'a self, guid: &'a str) -> impl Future<Output = R<Option<Vec<u8>>>> + Send + 'a {
        ready(Ok(self.assets.get(guid).cloned()))
    }
    fn can_admin<'a>(&'a self, actor_id: u64, owner: &'a Owner) -> impl Future<Output = R<bool>> + Send + 'a {
        let own = owner.kind == OwnerKind::User && owner.id == actor_id;
        ready(Ok(own || self.admins.contains(&(actor_id, owner.id))))
    }
}

/// Records the resources it was asked to import.
#[derive(Default)]
pub struct MemImportExecutor {
    pub runs: Mutex<Vec<(String, usize)>>,
}

impl ImportExecutor for MemImportExecutor {
    fn import<'a>(
        &'a self,
        guid: &'a str,
        resources: &'a [MigratableResource],
        _archive: &'a [Entry],
    ) -> impl Future<Output = Result<ImportOutcome, crate::error::MigrationError>> + Send + 'a {
        self.runs.lock().unwrap().push((guid.into(), resources.len()));
        ready(Ok(ImportOutcome { imported: resources.len(), failed: 0 }))
    }
}
