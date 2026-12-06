//! Where the bare repository for a `RepoId` lives on this host.

use std::path::PathBuf;

use gitvault_core::ids::RepoId;

/// Finds the bare repository for a `RepoId` on this host.
pub trait RepoLocator: Send + Sync {
    fn locate(&self, repo: RepoId) -> Option<PathBuf>;

    /// Where a new repository would be created on this host. `None` (the
    /// default) means this locator cannot place new repositories, so
    /// creation fails closed.
    fn placement(&self, _repo: RepoId) -> Option<PathBuf> {
        None
    }
}

/// `<root>/<repo_id>.git`. This matches the last path segment of the legacy
/// layout (`lib/github/dgit/routing.rb`: `"#{nw_storage_path}/#{repo_id}.git"`).
/// The legacy network storage path needs the repository's network id, which
/// comes from the database; a locator for that layout will take a lookup.
#[derive(Clone, Debug)]
pub struct FlatLocator {
    root: PathBuf,
}

impl FlatLocator {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn path_for(&self, repo: RepoId) -> PathBuf {
        self.root.join(format!("{}.git", repo.get()))
    }
}

impl RepoLocator for FlatLocator {
    fn locate(&self, repo: RepoId) -> Option<PathBuf> {
        let path = self.path_for(repo);
        path.is_dir().then_some(path)
    }

    fn placement(&self, repo: RepoId) -> Option<PathBuf> {
        Some(self.path_for(repo))
    }
}
