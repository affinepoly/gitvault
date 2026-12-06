//! Ports. Every git write lands through `gitvault_core::service::UpdateRefService`;
//! these ports only read objects, write unreferenced objects, and keep the
//! `repository_wikis` rows.

use std::future::Future;

use gitvault_core::error::{GitError, StorageError};
use gitvault_core::ids::RepoId;
use gitvault_core::refs::Oid;

/// `Unsullied::Wiki::DEFAULT_REF`. Wikis always write `master`, whatever the
/// parent repository's default branch.
pub const DEFAULT_REF: &str = "refs/heads/master";

/// The parent repository and its separate `<nwo>.wiki.git` repository. The
/// wiki has its own `RepoId` so refs, objects and the ref log stay apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct WikiRepo {
    pub parent: RepoId,
    pub wiki: RepoId,
}

/// A `repository_wikis` row (`RepositoryWiki`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepositoryWiki {
    pub repo: WikiRepo,
    /// `increment_cache_version!` on every write.
    pub cache_version: u64,
    /// `update_column(:pushed_at, Time.now)` on every write.
    pub pushed_at: Option<i64>,
}

/// The `repository_wikis` table and the parent facts the audit reads.
pub trait WikiStore: Send + Sync {
    /// `RepositoryWiki.find_by(repository:)`.
    fn find(&self, parent: RepoId) -> impl Future<Output = Result<Option<RepositoryWiki>, StorageError>> + Send + '_;

    /// `RepositoryWiki.create!`: allocates the wiki repository id.
    fn create(&self, parent: RepoId) -> impl Future<Output = Result<RepositoryWiki, StorageError>> + Send + '_;

    /// `repo_wiki.destroy` (initialization rollback).
    fn destroy(&self, parent: RepoId) -> impl Future<Output = Result<(), StorageError>> + Send + '_;

    /// `bump_wiki_caches`: cache version up, `pushed_at` now.
    fn bump(&self, parent: RepoId, now: i64) -> impl Future<Output = Result<(), StorageError>> + Send + '_;

    /// For `POST /internal/wikis/audits`: the repositories among `ids` that
    /// exist, in id order, with `repositories.active` and whether a wiki row
    /// exists.
    fn audit<'a>(&'a self, ids: &'a [u64]) -> impl Future<Output = Result<Vec<AuditRow>, StorageError>> + Send + 'a;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AuditRow {
    pub repository_id: u64,
    pub active: bool,
    pub has_wiki: bool,
}

/// One blob in the wiki tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WikiFile {
    pub path: String,
    pub oid: Oid,
}

/// A commit in a page's history (`Page#versions`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WikiCommit {
    pub oid: Oid,
    pub message: String,
    pub author_name: String,
    pub author_email: String,
    pub time: i64,
}

/// Reads of the wiki repository. The adapter over `gitvault_git` is
/// [`crate::git::GitWikiReader`].
pub trait WikiReader: Send + Sync {
    /// Every blob of the commit's tree, recursively, at most `limit`
    /// (`MAX_WIKI_FILES`) entries (`read_wiki_pages`).
    fn files<'a>(
        &'a self,
        wiki: RepoId,
        commit: &'a Oid,
        limit: usize,
    ) -> impl Future<Output = Result<Vec<WikiFile>, GitError>> + Send + 'a;

    /// A blob's bytes, `None` when missing.
    fn read<'a>(&'a self, wiki: RepoId, blob: &'a Oid) -> impl Future<Output = Result<Option<Vec<u8>>, GitError>> + Send + 'a;

    /// Commits touching `path` from `start`, newest first.
    fn history<'a>(
        &'a self,
        wiki: RepoId,
        start: &'a Oid,
        path: &'a str,
        skip: usize,
        max: usize,
    ) -> impl Future<Output = Result<Vec<WikiCommit>, GitError>> + Send + 'a;
}

/// The committer of a wiki change (`user.git_author_name`, `git_author_email`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitIdentity {
    pub name: String,
    pub email: String,
    pub time: i64,
}

/// One path change: `Some(data)` writes, `None` deletes.
pub type TreeChange = (String, Option<Vec<u8>>);

/// `rpc.create_tree_changes(parents, info, files)`: writes blobs, trees and
/// a commit and returns its id. It moves no ref; the caller then updates
/// `refs/heads/master` through `UpdateRefService`.
pub trait WikiObjectWriter: Send + Sync {
    fn create_tree_changes<'a>(
        &'a self,
        wiki: RepoId,
        parent: Option<&'a Oid>,
        message: &'a str,
        committer: &'a CommitIdentity,
        changes: &'a [TreeChange],
    ) -> impl Future<Output = Result<Oid, GitError>> + Send + 'a;

    /// `setup_git_repository`: creates the empty wiki repository on disk.
    fn init<'a>(&'a self, wiki: RepoId) -> impl Future<Output = Result<(), GitError>> + Send + 'a;
}
