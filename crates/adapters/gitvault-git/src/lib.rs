//! Git implementation of `gitvault_core::ports::RefStore`, using the git CLI.
//!
//! The compare-and-swap is `git update-ref <ref> <new> <old>`: git verifies the
//! old value while holding the ref lock, so the atomicity comes from git, not
//! from this crate. A zero old oid means "the ref must not exist" (create), and
//! deletes use `update-ref -d <ref> <old>`.
//!
//! Scope: one host. The legacy system commits refs on every replica through a
//! three-phase commit (`GitVault::DGit.update_refs_coordinator` in
//! `lib/git_auth/commit_refs.rb`). Replication is a separate adapter that will
//! wrap this one.
//!
//! Commands run through `tokio::process`, so no blocking call runs inside async
//! code (fundamental 05). Ref names and oids are validated types, and `RefName`
//! rejects a leading `-`, so neither can be read as a git option.

use std::ffi::OsStr;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::process::Stdio;

use gitvault_core::error::GitError;
use gitvault_core::ids::RepoId;
use gitvault_core::ports::{CommitInfo, RefEntry, RefReader, RefStore};
use gitvault_core::refs::{ObjectType, Oid, RefName, UpdateRef};
use tokio::process::Command;

/// Finds the bare repository for a `RepoId` on this host.
pub trait RepoLocator: Send + Sync {
    fn locate(&self, repo: RepoId) -> Option<PathBuf>;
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
}

/// Message recorded in the ref log for every update made by this adapter.
const REFLOG_MESSAGE: &str = "gitvault: update-ref";

/// Environment variables that would point git at another repository or object
/// store. They are removed so the `--git-dir` argument is the only input.
const SCRUBBED_ENV: &[&str] = &[
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_NAMESPACE",
    "GIT_CEILING_DIRECTORIES",
];

pub mod compare;
pub mod hooks;
pub mod merge;
pub mod objects;

pub struct GitCli<L> {
    git: PathBuf,
    locator: L,
}

struct Output {
    success: bool,
    stdout: String,
    stderr: String,
}

impl<L: RepoLocator> GitCli<L> {
    /// Uses `git` from `PATH`.
    pub fn new(locator: L) -> Self {
        Self::with_binary("git", locator)
    }

    pub fn with_binary(git: impl Into<PathBuf>, locator: L) -> Self {
        Self { git: git.into(), locator }
    }

    fn repo_path(&self, repo: RepoId) -> Result<PathBuf, GitError> {
        self.locator.locate(repo).ok_or(GitError::RepoNotFound)
    }

    async fn run<I, S>(&self, git_dir: &Path, args: I) -> Result<Output, GitError>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        let mut cmd = Command::new(&self.git);
        cmd.arg("--git-dir")
            .arg(git_dir)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            // Ignore system and user config so behavior depends only on the repository.
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("LC_ALL", "C")
            .kill_on_drop(false); // a started ref update must finish (fundamental 05)
        for var in SCRUBBED_ENV {
            cmd.env_remove(var);
        }
        let out = cmd
            .output()
            .await
            .map_err(|e| GitError::Other(format!("failed to run git: {e}")))?;
        Ok(Output {
            success: out.status.success(),
            stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&out.stderr).trim().to_owned(),
        })
    }

    async fn read_ref(&self, git_dir: &Path, name: &RefName) -> Result<Option<Oid>, GitError> {
        // `show-ref --verify` matches the full name exactly; `for-each-ref` would
        // also match `refs/heads/main/...` when `main` itself does not exist.
        let out = self.run(git_dir, ["show-ref", "--verify", "--hash", name.as_str()]).await?;
        if out.success {
            let raw = out.stdout.trim();
            return Oid::new(raw)
                .map(Some)
                .ok_or_else(|| GitError::Protocol(format!("unexpected show-ref output: {raw:?}")));
        }
        if out.stderr.contains("not a valid ref") {
            return Ok(None);
        }
        Err(GitError::Protocol(out.stderr))
    }

    async fn cas(&self, cmd: &UpdateRef) -> Result<(), GitError> {
        let git_dir = self.repo_path(cmd.repo)?;
        let name = cmd.name.as_str();
        let out = if cmd.is_delete() {
            self.run(&git_dir, ["update-ref", "-m", REFLOG_MESSAGE, "-d", name, cmd.expected_old.as_str()])
                .await?
        } else {
            self.run(
                &git_dir,
                ["update-ref", "-m", REFLOG_MESSAGE, name, cmd.new.as_str(), cmd.expected_old.as_str()],
            )
            .await?
        };
        if out.success {
            return Ok(());
        }

        // git's failure text varies by version, so decide by re-reading the ref:
        // if it is not where the caller expected, the precondition failed.
        let actual = self.read_ref(&git_dir, &cmd.name).await?;
        let expected = if cmd.is_create() { None } else { Some(cmd.expected_old.clone()) };
        if actual != expected {
            return Err(GitError::RefMoved { actual });
        }
        // The precondition held, so the failure is something else. A held
        // `<ref>.lock` means a concurrent writer that has not finished yet.
        if is_lock_contention(&out.stderr) {
            return Err(GitError::Locked);
        }
        Err(GitError::Protocol(out.stderr))
    }
}

impl<L: RepoLocator> GitCli<L> {
    async fn list(&self, repo: RepoId, prefix: &str) -> Result<Vec<RefEntry>, GitError> {
        let git_dir = self.repo_path(repo)?;
        // NUL-separated fields: ref names may contain spaces. `for-each-ref`
        // sorts by refname by default. Prefix filtering is done here because
        // git's patterns match whole path components, while the legacy API
        // matches a plain string prefix.
        let out = self
            .run(&git_dir, ["for-each-ref", "--format=%(objectname)%00%(objecttype)%00%(refname)"])
            .await?;
        if !out.success {
            return Err(GitError::Protocol(out.stderr));
        }
        let mut refs = Vec::new();
        for line in out.stdout.lines() {
            let mut parts = line.split('\0');
            let (Some(oid), Some(ty), Some(name)) = (parts.next(), parts.next(), parts.next()) else {
                return Err(GitError::Protocol(format!("unexpected for-each-ref line: {line:?}")));
            };
            if !name.starts_with(prefix) {
                continue;
            }
            // A ref git accepts but our validator rejects is skipped rather than
            // failing the whole listing.
            let (Some(oid), Some(object_type), Ok(name)) = (Oid::new(oid), ObjectType::parse(ty), RefName::new(name))
            else {
                continue;
            };
            refs.push(RefEntry { name, oid, object_type });
        }
        Ok(refs)
    }

    async fn type_of(&self, repo: RepoId, oid: &Oid) -> Result<Option<ObjectType>, GitError> {
        let git_dir = self.repo_path(repo)?;
        let out = self.run(&git_dir, ["cat-file", "-t", oid.as_str()]).await?;
        if out.success {
            return ObjectType::parse(out.stdout.trim())
                .map(Some)
                .ok_or_else(|| GitError::Protocol(format!("unexpected cat-file type: {:?}", out.stdout.trim())));
        }
        // `cat-file -t` exits non-zero for a missing object.
        Ok(None)
    }

    async fn merges(&self, repo: RepoId, new: &Oid, exclude: Option<&Oid>) -> Result<bool, GitError> {
        let git_dir = self.repo_path(repo)?;
        let mut args = vec!["rev-list".to_owned(), "--merges".into(), "--max-count=1".into(), new.as_str().to_owned()];
        if let Some(old) = exclude {
            args.push(format!("^{}", old.as_str()));
        }
        // `--end-of-options` keeps the revisions from being read as options.
        args.insert(3, "--end-of-options".into());
        let out = self.run(&git_dir, &args).await?;
        if !out.success {
            return Err(GitError::Protocol(out.stderr));
        }
        Ok(!out.stdout.trim().is_empty())
    }

    /// `git cat-file commit <oid>`: the tree and parent headers. A missing
    /// object or a non-commit reads as `None`.
    async fn commit(&self, repo: RepoId, oid: &Oid) -> Result<Option<CommitInfo>, GitError> {
        let git_dir = self.repo_path(repo)?;
        let out = self.run(&git_dir, ["cat-file", "commit", oid.as_str()]).await?;
        if !out.success {
            return Ok(None);
        }
        parse_commit_headers(&out.stdout).map(Some)
    }

    async fn ancestor(&self, repo: RepoId, ancestor: &Oid, descendant: &Oid) -> Result<bool, GitError> {
        let git_dir = self.repo_path(repo)?;
        let out = self
            .run(&git_dir, ["merge-base", "--is-ancestor", ancestor.as_str(), descendant.as_str()])
            .await?;
        // Exit 0: ancestor. Exit 1: not an ancestor. Other failures (missing or
        // non-commit objects) also mean "not a fast-forward".
        Ok(out.success)
    }

    /// Legacy `read_tree_diff(null_oid, peeled, paths: dirs)` keeps the new
    /// side of each entry: here, every blob of the peeled tree under `dirs`.
    async fn files(&self, repo: RepoId, commitish: &Oid, dirs: &[&str]) -> Result<Vec<(String, Oid)>, GitError> {
        let git_dir = self.repo_path(repo)?;
        // Peel to a tree (`safe_peel_to_commit`): a blob or a missing object
        // yields nothing, as legacy diffs against the null oid then.
        let peeled = format!("{}^{{tree}}", commitish.as_str());
        let out = self.run(&git_dir, ["rev-parse", "--verify", "-q", "--end-of-options", &peeled]).await?;
        if !out.success {
            return Ok(Vec::new());
        }
        let tree = out.stdout.trim().to_owned();
        let mut args = vec!["ls-tree".to_owned(), "-r".into(), "-z".into(), "--full-tree".into(), tree, "--".into()];
        args.extend(dirs.iter().map(|d| d.to_string()));
        let out = self.run(&git_dir, &args).await?;
        if !out.success {
            return Err(GitError::Protocol(out.stderr));
        }
        let mut files = Vec::new();
        for entry in out.stdout.split('\0').filter(|e| !e.is_empty()) {
            // `<mode> SP <type> SP <oid> TAB <path>`
            let Some((meta, path)) = entry.split_once('\t') else {
                return Err(GitError::Protocol(format!("unexpected ls-tree entry: {entry:?}")));
            };
            let mut meta = meta.split(' ');
            let (_, Some("blob"), Some(oid)) = (meta.next(), meta.next(), meta.next()) else { continue };
            // ls-tree pathspecs match whole components; keep the legacy string prefix test.
            if !dirs.iter().any(|d| path.starts_with(d)) {
                continue;
            }
            let Some(oid) = Oid::new(oid) else {
                return Err(GitError::Protocol(format!("unexpected ls-tree oid: {oid:?}")));
            };
            files.push((path.to_owned(), oid));
        }
        Ok(files)
    }

    async fn blob(&self, repo: RepoId, commitish: &Oid, path: &str) -> Result<Option<Oid>, GitError> {
        let git_dir = self.repo_path(repo)?;
        let spec = format!("{}:{}", commitish.as_str(), path);
        let out = self.run(&git_dir, ["rev-parse", "--verify", "-q", "--end-of-options", &spec]).await?;
        // Missing paths and objects are skipped (`read_blob_oids(skip_bad: true)`).
        Ok(if out.success { Oid::new(out.stdout.trim()) } else { None })
    }
}

/// The `tree` and `parent` headers of a raw commit object.
fn parse_commit_headers(raw: &str) -> Result<CommitInfo, GitError> {
    let bad = |what: &str| GitError::Protocol(format!("unexpected commit object: {what}"));
    let mut tree = None;
    let mut parents = Vec::new();
    for line in raw.lines() {
        if line.is_empty() {
            break;
        }
        if let Some(t) = line.strip_prefix("tree ") {
            tree = Some(Oid::new(t).ok_or_else(|| bad(line))?);
        } else if let Some(p) = line.strip_prefix("parent ") {
            parents.push(Oid::new(p).ok_or_else(|| bad(line))?);
        }
    }
    Ok(CommitInfo { tree: tree.ok_or_else(|| bad("no tree header"))?, parents })
}

/// git reports a held ref lock as "Unable to create '<path>.lock': File exists"
/// (with `LC_ALL=C`, which `run` sets).
fn is_lock_contention(stderr: &str) -> bool {
    stderr.contains(".lock") && (stderr.contains("File exists") || stderr.contains("Unable to create"))
}

impl<L: RepoLocator> RefReader for GitCli<L> {
    fn list_refs<'a>(
        &'a self,
        repo: RepoId,
        prefix: &'a str,
    ) -> impl Future<Output = Result<Vec<RefEntry>, GitError>> + Send + 'a {
        self.list(repo, prefix)
    }

    fn object_type<'a>(
        &'a self,
        repo: RepoId,
        oid: &'a Oid,
    ) -> impl Future<Output = Result<Option<ObjectType>, GitError>> + Send + 'a {
        self.type_of(repo, oid)
    }

    fn is_ancestor<'a>(
        &'a self,
        repo: RepoId,
        ancestor: &'a Oid,
        descendant: &'a Oid,
    ) -> impl Future<Output = Result<bool, GitError>> + Send + 'a {
        self.ancestor(repo, ancestor, descendant)
    }

    fn contains_merge_commit<'a>(
        &'a self,
        repo: RepoId,
        new: &'a Oid,
        exclude: Option<&'a Oid>,
    ) -> impl Future<Output = Result<bool, GitError>> + Send + 'a {
        self.merges(repo, new, exclude)
    }

    fn files_under<'a>(
        &'a self,
        repo: RepoId,
        commitish: &'a Oid,
        dirs: &'a [&'a str],
    ) -> impl Future<Output = Result<Vec<(String, Oid)>, GitError>> + Send + 'a {
        self.files(repo, commitish, dirs)
    }

    fn blob_at<'a>(
        &'a self,
        repo: RepoId,
        commitish: &'a Oid,
        path: &'a str,
    ) -> impl Future<Output = Result<Option<Oid>, GitError>> + Send + 'a {
        self.blob(repo, commitish, path)
    }

    fn commit_info<'a>(
        &'a self,
        repo: RepoId,
        oid: &'a Oid,
    ) -> impl Future<Output = Result<Option<CommitInfo>, GitError>> + Send + 'a {
        self.commit(repo, oid)
    }
}

impl<L: RepoLocator> RefStore for GitCli<L> {
    async fn current(&self, repo: RepoId, name: &RefName) -> Result<Option<Oid>, GitError> {
        let git_dir = self.repo_path(repo)?;
        self.read_ref(&git_dir, name).await
    }

    fn compare_and_swap<'a>(
        &'a self,
        cmd: &'a UpdateRef,
    ) -> impl Future<Output = Result<(), GitError>> + Send + 'a {
        self.cas(cmd)
    }
}
