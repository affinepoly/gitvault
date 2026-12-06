//! [`PagesFiles`] over `gitvault-git`'s object reader.

use gitvault_core::error::{GitError, StorageError};
use gitvault_core::ids::RepoId;
use gitvault_core::refs::{ObjectType, Oid};
use gitvault_git::objects::{Lookup, ObjectReader};

use crate::ports::PagesFiles;

/// Reads blobs no larger than this (CNAME files are one line).
pub const MAX_FILE_BYTES: u64 = 1024 * 1024;

/// Git reads for Pages through [`ObjectReader`].
pub struct GitPagesFiles<O> {
    pub objects: O,
}

fn storage(e: GitError) -> StorageError {
    StorageError::Other(format!("git: {e:?}"))
}

impl<O: ObjectReader> GitPagesFiles<O> {
    async fn tip(&self, repo: RepoId, branch: &str) -> Result<Option<Oid>, StorageError> {
        let rev = format!("refs/heads/{branch}");
        match self.objects.resolve(repo, &rev).await {
            Ok(o) => Ok(o),
            Err(GitError::RepoNotFound) => Ok(None),
            Err(e) => Err(storage(e)),
        }
    }
}

impl<O: ObjectReader> PagesFiles for GitPagesFiles<O> {
    async fn branch_exists(&self, repo: RepoId, branch: &str) -> Result<bool, StorageError> {
        Ok(self.tip(repo, branch).await?.is_some())
    }

    async fn read_file(&self, repo: RepoId, branch: &str, path: &str) -> Result<Option<Vec<u8>>, StorageError> {
        let Some(tip) = self.tip(repo, branch).await? else { return Ok(None) };
        let Some(entry) = self.objects.entry_at(repo, &tip, path).await.map_err(storage)? else { return Ok(None) };
        if entry.object_type != ObjectType::Blob {
            return Ok(None);
        }
        match self.objects.read_blob(repo, &entry.oid, MAX_FILE_BYTES).await.map_err(storage)? {
            Lookup::Found(b) => Ok(Some(b.data)),
            _ => Ok(None),
        }
    }

    async fn commit_exists(&self, repo: RepoId, sha: &str) -> Result<bool, StorageError> {
        let Some(oid) = Oid::new(sha) else { return Ok(false) };
        match self.objects.read_commit(repo, &oid).await {
            Ok(Lookup::Found(_)) => Ok(true),
            Ok(_) | Err(GitError::RepoNotFound) => Ok(false),
            Err(e) => Err(storage(e)),
        }
    }

    async fn branch_tip(&self, repo: RepoId, branch: &str) -> Result<Option<String>, StorageError> {
        Ok(self.tip(repo, branch).await?.map(|o| o.as_str().to_owned()))
    }
}
