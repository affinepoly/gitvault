//! [`GitCli`]: a locator plus a [`GitRunner`].

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use gitvault_core::error::GitError;
use gitvault_core::ids::RepoId;

use crate::locator::RepoLocator;
use crate::runner::{Cancel, GitRunner, GitVersion, Output};

/// The git CLI adapter. Implements `RefStore` and `RefReader` (in `refs`),
/// `objects::ObjectReader` and `compare::CompareReader`.
pub struct GitCli<L> {
    pub(crate) runner: GitRunner,
    pub(crate) locator: L,
}

impl<L: RepoLocator> GitCli<L> {
    /// Uses `git` from `PATH`.
    pub fn new(locator: L) -> Self {
        Self::with_binary("git", locator)
    }

    pub fn with_binary(git: impl Into<PathBuf>, locator: L) -> Self {
        Self { runner: GitRunner::new(git), locator }
    }

    /// Checks at startup that git is at least `runner::MIN_GIT_VERSION`
    /// (2.38, for `merge-tree --write-tree`) and returns its version.
    pub async fn check_version(&self) -> Result<GitVersion, GitError> {
        self.runner.check_version().await
    }

    pub(crate) fn repo_path(&self, repo: RepoId) -> Result<PathBuf, GitError> {
        self.locator.locate(repo).ok_or(GitError::RepoNotFound)
    }

    /// Runs a ref command. It is never killed once started, because a started
    /// ref update must finish (fundamental 05); reads share the path.
    pub(crate) async fn run<I, S>(&self, git_dir: &Path, args: I) -> Result<Output, GitError>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        self.runner.cmd(git_dir).args(args).cancel(Cancel::Finish).run().await
    }

    /// Runs a read-only command; dropping the request may stop it.
    pub(crate) async fn read<I, S>(&self, git_dir: &Path, args: I) -> Result<Output, GitError>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        self.runner.cmd(git_dir).args(args).run().await
    }
}
