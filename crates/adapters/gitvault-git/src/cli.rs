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

    /// Creates `fork`'s bare git directory and copies `parent`'s branches
    /// and tags into it (legacy `clone_fork`, `BRANCH_MODE_ALL_BRANCHES`),
    /// or only `default_branch` (`BRANCH_MODE_DEFAULT_BRANCH`). The copy is
    /// a local `git fetch`, so the fork holds every object it references and
    /// shares no storage with the parent. The fetch writes the fork's refs
    /// directly, not through `UpdateRefService`: the repository is new and
    /// has no protections, hooks or readers yet (legacy's spokes copy is
    /// likewise below the ref update path). Like [`GitCli::init_bare`], an
    /// existing path is an error; a failed copy removes the directory it
    /// created.
    pub async fn fork_into(
        &self,
        parent: RepoId,
        fork: RepoId,
        default_branch: &str,
        default_branch_only: bool,
    ) -> Result<(), GitError> {
        let source = self.repo_path(parent)?;
        let target = self.locator.placement(fork).ok_or(GitError::RepoNotFound)?;
        self.init_bare(fork, default_branch).await?;
        let branch = format!("+refs/heads/{default_branch}:refs/heads/{default_branch}");
        let mut args: Vec<&OsStr> = vec!["fetch".as_ref(), "--quiet".as_ref(), "--no-write-fetch-head".as_ref()];
        args.push("--no-tags".as_ref());
        args.push("--end-of-options".as_ref());
        args.push(source.as_os_str());
        if default_branch_only {
            args.push(branch.as_ref());
        } else {
            args.push("+refs/heads/*:refs/heads/*".as_ref());
            args.push("+refs/tags/*:refs/tags/*".as_ref());
        }
        let copied = match self.run(&target, args).await {
            Ok(out) => out.ok().map(|_| ()),
            Err(e) => Err(e),
        };
        if copied.is_err() {
            let _ = std::fs::remove_dir_all(&target);
        }
        copied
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

    fn git(dir: &Path, args: &[&str]) -> String {
        let out = std::process::Command::new("git")
            .arg("--git-dir")
            .arg(dir)
            .args(args)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_AUTHOR_NAME", "a")
            .env("GIT_AUTHOR_EMAIL", "a@example.invalid")
            .env("GIT_COMMITTER_NAME", "a")
            .env("GIT_COMMITTER_EMAIL", "a@example.invalid")
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    }

    #[tokio::test]
    async fn fork_into_copies_branches_and_tags() {
        let tmp = tempfile::tempdir().unwrap();
        let git_cli = GitCli::new(FlatLocator::new(tmp.path()));
        let parent = RepoId::new(1).unwrap();
        git_cli.init_bare(parent, "main").await.unwrap();
        let p = tmp.path().join("1.git");
        let tree = git(&p, &["mktree"]);
        let c = git(&p, &["commit-tree", &tree, "-m", "c"]);
        git(&p, &["update-ref", "refs/heads/main", &c]);
        git(&p, &["update-ref", "refs/heads/dev", &c]);
        git(&p, &["update-ref", "refs/tags/v1", &c]);
        git(&p, &["update-ref", "refs/pull/1/head", &c]);

        git_cli.fork_into(parent, RepoId::new(2).unwrap(), "main", false).await.unwrap();
        let refs = git(&tmp.path().join("2.git"), &["for-each-ref", "--format=%(refname)"]);
        assert_eq!(refs, "refs/heads/dev\nrefs/heads/main\nrefs/tags/v1");

        git_cli.fork_into(parent, RepoId::new(3).unwrap(), "main", true).await.unwrap();
        let refs = git(&tmp.path().join("3.git"), &["for-each-ref", "--format=%(refname)"]);
        assert_eq!(refs, "refs/heads/main");

        // An existing fork directory is never overwritten.
        assert!(git_cli.fork_into(parent, RepoId::new(2).unwrap(), "main", false).await.is_err());
        // A missing parent leaves nothing behind.
        assert!(git_cli.fork_into(RepoId::new(9).unwrap(), RepoId::new(4).unwrap(), "main", false).await.is_err());
        assert!(!tmp.path().join("4.git").exists());
    }
}
