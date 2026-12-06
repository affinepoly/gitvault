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

    /// Where this adapter finds repositories, for adapters that need the
    /// same placement (the merger).
    pub fn locator(&self) -> &L {
        &self.locator
    }

    /// Checks at startup that git is at least `runner::MIN_GIT_VERSION`
    /// (2.38, for `merge-tree --write-tree`) and returns its version.
    pub async fn check_version(&self) -> Result<GitVersion, GitError> {
        self.runner.check_version().await
    }

    /// Creates the repository's bare git directory with `default_branch` as
    /// its unborn HEAD (legacy `Repository#setup_git_repository`, which runs
    /// `GitRPC#init` before the repository is ready for writes). An existing
    /// path is an error, so a repository this call did not create is never
    /// touched. Moves no refs.
    pub async fn init_bare(&self, repo: RepoId, default_branch: &str) -> Result<(), GitError> {
        let path = self.locator.placement(repo).ok_or(GitError::RepoNotFound)?;
        if path.exists() {
            return Err(GitError::Other(format!("{} already exists", path.display())));
        }
        if !crate::rev::valid_rev(default_branch) {
            return Err(GitError::Other("invalid default branch".into()));
        }
        self.run(&path, ["init", "--bare", "-q", &format!("--initial-branch={default_branch}")]).await?.ok()?;
        Ok(())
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::FlatLocator;

    #[tokio::test]
    async fn init_bare_creates_an_empty_repository_once() {
        let tmp = tempfile::tempdir().unwrap();
        let git = GitCli::new(FlatLocator::new(tmp.path()));
        let id = RepoId::new(7).unwrap();
        git.init_bare(id, "main").await.unwrap();
        let dir = tmp.path().join("7.git");
        assert!(dir.join("HEAD").is_file());
        let head = std::fs::read_to_string(dir.join("HEAD")).unwrap();
        assert_eq!(head.trim(), "ref: refs/heads/main");
        // An existing repository is never re-initialised.
        assert!(git.init_bare(id, "main").await.is_err());
        assert!(git.init_bare(RepoId::new(8).unwrap(), "-x").await.is_err());
        assert!(!tmp.path().join("8.git").exists());
    }
}
