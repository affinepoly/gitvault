//! [`DiffSource`] over `gitvault_git::compare::CompareReader` (the git CLI
//! adapter implements it).

use gitvault_core::error::GitError;
use gitvault_core::ids::RepoId;
use gitvault_core::refs::Oid;
use gitvault_git::compare::CompareReader;
use gitvault_review_comments::diff::{Diff, DiffEntry};
use gitvault_review_comments::ports::DiffSource;

/// Files per diff. Legacy loads one entry by path with
/// `maximize_single_entry_limits!`; this reads the whole diff up to the
/// legacy file limit.
pub const MAX_FILES: usize = 3000;

pub struct GitDiffs<C>(pub C);

impl<C: CompareReader> DiffSource for GitDiffs<C> {
    async fn merge_base(&self, repo: RepoId, base: &Oid, head: &Oid) -> Result<Option<Oid>, GitError> {
        self.0.merge_base(repo, base, head).await
    }

    async fn commits(&self, repo: RepoId, base: &Oid, head: &Oid) -> Result<Vec<Oid>, GitError> {
        self.0.rev_list(repo, base, head).await
    }

    async fn diff(&self, repo: RepoId, base: &Oid, head: &Oid) -> Result<Diff, GitError> {
        let files = self.0.diff_files(repo, base, head, MAX_FILES).await?;
        let entries = files
            .into_iter()
            .map(|f| DiffEntry::from_patch(f.path, f.old_path, f.patch.as_deref()))
            .collect();
        Ok(Diff { base: base.clone(), head: head.clone(), entries })
    }
}
