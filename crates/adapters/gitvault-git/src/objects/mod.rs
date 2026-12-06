//! Git object reads through the git CLI: commits, tags, trees, blobs, history
//! and diffs. Backs the read endpoints ported from `app/api/git_commits.rb`,
//! `git_trees.rb`, `git_blobs.rb`, `git_tags.rb`, `repository_commits.rb` and
//! `repository_contents.rb`.
//!
//! Safety: no request value is ever passed where git could read it as an
//! option. Object ids are `Oid`s (hex only). Revisions from users go through
//! [`valid_rev`] and always follow `--end-of-options`. Paths are never passed
//! as pathspecs except to `rev-list`, which runs with `--literal-pathspecs`
//! after `--`; tree lookups use `<oid>:<dir>` object names and match the last
//! component in Rust.
//!
//! The port trait [`ObjectReader`] lives here, not in `gitvault-core`, so the
//! API crate depends on this crate for it.

pub mod parse;

use std::future::Future;
use std::path::Path;
use std::process::Stdio;

use gitvault_core::error::GitError;
use gitvault_core::ids::RepoId;
use gitvault_core::refs::{ObjectType, Oid};
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

use crate::{GitCli, RepoLocator, SCRUBBED_ENV};

/// Legacy `Api::GitTrees::MAX_TREE_LIMIT` (7 MB of `ls-tree` output) for
/// recursive tree listings.
pub const MAX_TREE_BYTES: usize = 7 * 1024 * 1024;
/// Legacy `tree_entries(..., limit: 100_000)` for non-recursive listings.
pub const MAX_TREE_ENTRIES: usize = 100_000;

/// A name, email and time from a commit or tag header.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitActor {
    pub name: String,
    pub email: String,
    /// Seconds since the epoch.
    pub time: i64,
    /// Offset as written, such as `+0100`.
    pub tz: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Commit {
    pub oid: Oid,
    pub tree: Oid,
    pub parents: Vec<Oid>,
    pub author: GitActor,
    pub committer: GitActor,
    /// Raw message, including its trailing newline.
    pub message: String,
    /// The `gpgsig` header (continuation lines unfolded), if signed.
    pub signature: Option<String>,
    /// The signed payload: the raw object without the signature header.
    pub payload: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tag {
    pub oid: Oid,
    pub name: String,
    pub target: Oid,
    pub target_type: ObjectType,
    /// Some old tags have no tagger.
    pub tagger: Option<GitActor>,
    /// Message without the trailing signature block.
    pub message: String,
    pub signature: Option<String>,
    pub payload: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TreeEntry {
    /// Six-digit mode as git prints it, such as `100644` or `040000`.
    pub mode: String,
    pub object_type: ObjectType,
    pub oid: Oid,
    /// Path relative to the listed tree (full path when recursive).
    pub path: String,
    /// Blob size; `None` for trees and submodules.
    pub size: Option<u64>,
}

impl TreeEntry {
    pub fn is_submodule(&self) -> bool {
        self.object_type == ObjectType::Commit
    }
    pub fn is_symlink(&self) -> bool {
        self.mode == "120000"
    }
    pub fn name(&self) -> &str {
        self.path.rsplit('/').next().unwrap_or(&self.path)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TreeListing {
    pub entries: Vec<TreeEntry>,
    pub truncated: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Blob {
    pub oid: Oid,
    pub size: u64,
    /// Empty when the blob was larger than the read limit.
    pub data: Vec<u8>,
}

/// The result of reading an object as a given type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Lookup<T> {
    Found(T),
    Missing,
    /// The object exists but has this other type.
    WrongType(ObjectType),
}

impl<T> Lookup<T> {
    pub fn found(self) -> Option<T> {
        match self {
            Lookup::Found(t) => Some(t),
            _ => None,
        }
    }
}

/// History filters for `repos/list-commits`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LogQuery {
    /// Limit to commits touching this path (literal, not a pattern).
    pub path: Option<String>,
    /// Passed to git as `--since=` / `--until=` (one argument each).
    pub since: Option<String>,
    pub until: Option<String>,
    /// Fixed-string match against the author / committer header.
    pub author: Option<String>,
    pub committer: Option<String>,
    pub skip: usize,
    pub max_count: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffStatus {
    Added,
    Removed,
    Modified,
    Renamed,
    Copied,
    Changed,
}

impl DiffStatus {
    pub fn label(self) -> &'static str {
        match self {
            Self::Added => "added",
            Self::Removed => "removed",
            Self::Modified => "modified",
            Self::Renamed => "renamed",
            Self::Copied => "copied",
            Self::Changed => "changed",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffEntry {
    pub status: DiffStatus,
    pub path: String,
    pub old_path: Option<String>,
    pub old_mode: String,
    pub new_mode: String,
    pub old_oid: String,
    pub new_oid: String,
    pub additions: u64,
    pub deletions: u64,
    pub binary: bool,
    /// Hunks from the first `@@`; `None` for binary or mode-only changes.
    pub patch: Option<String>,
}

impl DiffEntry {
    pub fn is_submodule(&self) -> bool {
        self.old_mode == "160000" || self.new_mode == "160000"
    }
}

/// Read-only access to git objects.
pub trait ObjectReader: Send + Sync {
    /// Resolves a ref name, full or abbreviated oid to an object id. `None` if
    /// it does not resolve or `rev` fails [`valid_rev`].
    fn resolve<'a>(&'a self, repo: RepoId, rev: &'a str) -> impl Future<Output = Result<Option<Oid>, GitError>> + Send + 'a;

    /// Type and size of an object.
    fn object_info<'a>(
        &'a self,
        repo: RepoId,
        oid: &'a Oid,
    ) -> impl Future<Output = Result<Option<(ObjectType, u64)>, GitError>> + Send + 'a;

    fn read_commit<'a>(&'a self, repo: RepoId, oid: &'a Oid) -> impl Future<Output = Result<Lookup<Commit>, GitError>> + Send + 'a;

    /// Several commits in one `cat-file --batch`. Missing or non-commit ids are skipped.
    fn read_commits<'a>(&'a self, repo: RepoId, oids: &'a [Oid]) -> impl Future<Output = Result<Vec<Commit>, GitError>> + Send + 'a;

    fn read_tag<'a>(&'a self, repo: RepoId, oid: &'a Oid) -> impl Future<Output = Result<Lookup<Tag>, GitError>> + Send + 'a;

    /// Reads a blob. When its size exceeds `max_read`, `data` is left empty.
    fn read_blob<'a>(
        &'a self,
        repo: RepoId,
        oid: &'a Oid,
        max_read: u64,
    ) -> impl Future<Output = Result<Lookup<Blob>, GitError>> + Send + 'a;

    /// Lists a tree, or a commit's root tree. Recursive listings include trees
    /// and stop after [`MAX_TREE_BYTES`] of output; flat ones after
    /// [`MAX_TREE_ENTRIES`] entries. Other object types are `WrongType`.
    fn list_tree<'a>(
        &'a self,
        repo: RepoId,
        oid: &'a Oid,
        recursive: bool,
    ) -> impl Future<Output = Result<Lookup<TreeListing>, GitError>> + Send + 'a;

    /// The entry at `path` (normalized, no leading or trailing `/`) in a
    /// commit's tree. An empty path is the root tree (mode `040000`).
    fn entry_at<'a>(
        &'a self,
        repo: RepoId,
        commit: &'a Oid,
        path: &'a str,
    ) -> impl Future<Output = Result<Option<TreeEntry>, GitError>> + Send + 'a;

    /// Commit ids reachable from `start`, newest first, after filters.
    fn log<'a>(&'a self, repo: RepoId, start: &'a Oid, q: &'a LogQuery) -> impl Future<Output = Result<Vec<Oid>, GitError>> + Send + 'a;

    /// Number of commits matching `q`, ignoring `skip` and `max_count`.
    fn count<'a>(&'a self, repo: RepoId, start: &'a Oid, q: &'a LogQuery) -> impl Future<Output = Result<u64, GitError>> + Send + 'a;

    /// Changes of a commit against its first parent (or the empty tree).
    fn diff<'a>(&'a self, repo: RepoId, commit: &'a Commit) -> impl Future<Output = Result<Vec<DiffEntry>, GitError>> + Send + 'a;
}

/// Accepts ref names and hex ids; rejects revision syntax (`~ ^ : @{ ..`),
/// leading `-`, control characters and anything else git could interpret.
pub fn valid_rev(rev: &str) -> bool {
    !rev.is_empty()
        && rev.len() <= 1024
        && !rev.starts_with('-')
        && !rev.starts_with('/')
        && !rev.ends_with('/')
        && !rev.ends_with('.')
        && !rev.ends_with(".lock")
        && !rev.contains("..")
        && !rev.contains("@{")
        && !rev.contains("//")
        && rev != "@"
        && !rev
            .bytes()
            .any(|b| b < 0x20 || b == 0x7f || matches!(b, b' ' | b'~' | b'^' | b':' | b'?' | b'*' | b'[' | b'\\'))
}

/// Normalizes a repository path: drops empty components (leading, trailing
/// or doubled `/`). `None` for `.` or `..` components or NUL bytes.
pub fn normalize_path(path: &str) -> Option<String> {
    let mut parts = Vec::new();
    for p in path.split('/') {
        match p {
            "" => {}
            "." | ".." => return None,
            p if p.contains('\0') => return None,
            p => parts.push(p),
        }
    }
    Some(parts.join("/"))
}

struct Bytes {
    success: bool,
    stdout: Vec<u8>,
    stderr: String,
}

const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";

impl<L: RepoLocator> GitCli<L> {
    async fn run_bytes(&self, git_dir: &Path, args: &[&str], stdin: Option<&[u8]>) -> Result<Bytes, GitError> {
        let mut cmd = Command::new(&self.git);
        cmd.arg("--git-dir")
            .arg(git_dir)
            .arg("--literal-pathspecs")
            .args(args)
            .stdin(if stdin.is_some() { Stdio::piped() } else { Stdio::null() })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("LC_ALL", "C")
            // Reads have no side effects, so a dropped request may stop git.
            .kill_on_drop(true);
        for var in SCRUBBED_ENV {
            cmd.env_remove(var);
        }
        let mut child = cmd
            .spawn()
            .map_err(|e| GitError::Other(format!("failed to run git: {e}")))?;
        if let Some(input) = stdin {
            let mut pipe = child.stdin.take().expect("stdin is piped");
            let input = input.to_vec();
            // Write concurrently with reading so large outputs cannot deadlock.
            tokio::spawn(async move {
                let _ = pipe.write_all(&input).await;
            });
        }
        let out = child
            .wait_with_output()
            .await
            .map_err(|e| GitError::Other(format!("failed to run git: {e}")))?;
        Ok(Bytes {
            success: out.status.success(),
            stdout: out.stdout,
            stderr: String::from_utf8_lossy(&out.stderr).trim().to_owned(),
        })
    }

    /// `cat-file --batch` for the given object names. Each result is
    /// `(name, Some((type, body)))` or `(name, None)` when missing.
    async fn batch(&self, git_dir: &Path, names: &[&str]) -> Result<Vec<Option<(ObjectType, Vec<u8>)>>, GitError> {
        let mut input = Vec::new();
        for n in names {
            input.extend_from_slice(n.as_bytes());
            input.push(b'\n');
        }
        let out = self.run_bytes(git_dir, &["cat-file", "--batch"], Some(&input)).await?;
        if !out.success {
            return Err(GitError::Protocol(out.stderr));
        }
        let mut res = Vec::with_capacity(names.len());
        let mut buf = &out.stdout[..];
        for _ in names {
            let nl = buf
                .iter()
                .position(|&b| b == b'\n')
                .ok_or_else(|| GitError::Protocol("truncated cat-file output".into()))?;
            let header = String::from_utf8_lossy(&buf[..nl]).into_owned();
            buf = &buf[nl + 1..];
            let parts: Vec<&str> = header.split(' ').collect();
            if parts.len() == 3 {
                let ty = ObjectType::parse(parts[1])
                    .ok_or_else(|| GitError::Protocol(format!("unexpected cat-file header: {header:?}")))?;
                let size: usize = parts[2]
                    .parse()
                    .map_err(|_| GitError::Protocol(format!("unexpected cat-file header: {header:?}")))?;
                if buf.len() < size + 1 {
                    return Err(GitError::Protocol("truncated cat-file output".into()));
                }
                res.push(Some((ty, buf[..size].to_vec())));
                buf = &buf[size + 1..];
            } else {
                // "<name> missing" or "<name> ambiguous"
                res.push(None);
            }
        }
        Ok(res)
    }

    async fn info(&self, git_dir: &Path, name: &str) -> Result<Option<(ObjectType, u64)>, GitError> {
        let out = self
            .run_bytes(git_dir, &["cat-file", "--batch-check"], Some(format!("{name}\n").as_bytes()))
            .await?;
        if !out.success {
            return Err(GitError::Protocol(out.stderr));
        }
        let line = String::from_utf8_lossy(&out.stdout).into_owned();
        let parts: Vec<&str> = line.trim_end().split(' ').collect();
        if parts.len() != 3 {
            return Ok(None);
        }
        Ok(ObjectType::parse(parts[1]).zip(parts[2].parse().ok()))
    }

    async fn obj_resolve(&self, repo: RepoId, rev: &str) -> Result<Option<Oid>, GitError> {
        if !valid_rev(rev) {
            return Ok(None);
        }
        let git_dir = self.repo_path(repo)?;
        let spec = format!("{rev}^{{object}}");
        let out = self
            .run_bytes(&git_dir, &["rev-parse", "--verify", "--quiet", "--end-of-options", &spec], None)
            .await?;
        if !out.success {
            return Ok(None);
        }
        Ok(Oid::new(String::from_utf8_lossy(&out.stdout).trim()))
    }

    async fn obj_info(&self, repo: RepoId, oid: &Oid) -> Result<Option<(ObjectType, u64)>, GitError> {
        let git_dir = self.repo_path(repo)?;
        self.info(&git_dir, oid.as_str()).await
    }

    async fn typed(&self, repo: RepoId, oid: &Oid, want: ObjectType) -> Result<Lookup<Vec<u8>>, GitError> {
        let git_dir = self.repo_path(repo)?;
        Ok(match self.batch(&git_dir, &[oid.as_str()]).await?.pop().flatten() {
            None => Lookup::Missing,
            Some((ty, body)) if ty == want => Lookup::Found(body),
            Some((ty, _)) => Lookup::WrongType(ty),
        })
    }

    async fn obj_commit(&self, repo: RepoId, oid: &Oid) -> Result<Lookup<Commit>, GitError> {
        Ok(match self.typed(repo, oid, ObjectType::Commit).await? {
            Lookup::Found(body) => Lookup::Found(
                parse::parse_commit(oid.clone(), &String::from_utf8_lossy(&body))
                    .ok_or_else(|| GitError::Protocol(format!("malformed commit {}", oid.as_str())))?,
            ),
            Lookup::Missing => Lookup::Missing,
            Lookup::WrongType(t) => Lookup::WrongType(t),
        })
    }

    async fn obj_commits(&self, repo: RepoId, oids: &[Oid]) -> Result<Vec<Commit>, GitError> {
        if oids.is_empty() {
            return Ok(Vec::new());
        }
        let git_dir = self.repo_path(repo)?;
        let names: Vec<&str> = oids.iter().map(Oid::as_str).collect();
        let mut out = Vec::with_capacity(oids.len());
        for (oid, obj) in oids.iter().zip(self.batch(&git_dir, &names).await?) {
            if let Some((ObjectType::Commit, body)) = obj {
                if let Some(c) = parse::parse_commit(oid.clone(), &String::from_utf8_lossy(&body)) {
                    out.push(c);
                }
            }
        }
        Ok(out)
    }

    async fn obj_tag(&self, repo: RepoId, oid: &Oid) -> Result<Lookup<Tag>, GitError> {
        Ok(match self.typed(repo, oid, ObjectType::Tag).await? {
            Lookup::Found(body) => Lookup::Found(
                parse::parse_tag(oid.clone(), &String::from_utf8_lossy(&body))
                    .ok_or_else(|| GitError::Protocol(format!("malformed tag {}", oid.as_str())))?,
            ),
            Lookup::Missing => Lookup::Missing,
            Lookup::WrongType(t) => Lookup::WrongType(t),
        })
    }

    async fn obj_blob(&self, repo: RepoId, oid: &Oid, max_read: u64) -> Result<Lookup<Blob>, GitError> {
        let git_dir = self.repo_path(repo)?;
        let Some((ty, size)) = self.info(&git_dir, oid.as_str()).await? else {
            return Ok(Lookup::Missing);
        };
        if ty != ObjectType::Blob {
            return Ok(Lookup::WrongType(ty));
        }
        if size > max_read {
            return Ok(Lookup::Found(Blob { oid: oid.clone(), size, data: Vec::new() }));
        }
        Ok(match self.typed(repo, oid, ObjectType::Blob).await? {
            Lookup::Found(data) => Lookup::Found(Blob { oid: oid.clone(), size, data }),
            Lookup::Missing => Lookup::Missing,
            Lookup::WrongType(t) => Lookup::WrongType(t),
        })
    }

    async fn obj_tree(&self, repo: RepoId, oid: &Oid, recursive: bool) -> Result<Lookup<TreeListing>, GitError> {
        let git_dir = self.repo_path(repo)?;
        match self.info(&git_dir, oid.as_str()).await? {
            None => return Ok(Lookup::Missing),
            Some((ObjectType::Tree | ObjectType::Commit, _)) => {}
            Some((t, _)) => return Ok(Lookup::WrongType(t)),
        }
        let spec = format!("{}^{{tree}}", oid.as_str());
        let mut args = vec!["ls-tree", "-l", "-z"];
        if recursive {
            args.extend(["-r", "-t"]);
        }
        args.extend(["--end-of-options", &spec]);
        let out = self.run_bytes(&git_dir, &args, None).await?;
        if !out.success {
            return Err(GitError::Protocol(out.stderr));
        }
        Ok(Lookup::Found(listing(&out.stdout, recursive)))
    }

    async fn obj_entry_at(&self, repo: RepoId, commit: &Oid, path: &str) -> Result<Option<TreeEntry>, GitError> {
        let git_dir = self.repo_path(repo)?;
        if path.is_empty() {
            let spec = format!("{}^{{tree}}", commit.as_str());
            let out = self
                .run_bytes(&git_dir, &["rev-parse", "--verify", "--quiet", "--end-of-options", &spec], None)
                .await?;
            let oid = out
                .success
                .then(|| Oid::new(String::from_utf8_lossy(&out.stdout).trim()))
                .flatten();
            return Ok(oid.map(|oid| TreeEntry {
                mode: "040000".into(),
                object_type: ObjectType::Tree,
                oid,
                path: String::new(),
                size: None,
            }));
        }
        let (dir, name) = path.rsplit_once('/').unwrap_or(("", path));
        // `<commit>:<dir>` names the directory literally; `^{tree}` for the root.
        let spec = if dir.is_empty() {
            format!("{}^{{tree}}", commit.as_str())
        } else {
            format!("{}:{}", commit.as_str(), dir)
        };
        let out = self
            .run_bytes(&git_dir, &["ls-tree", "-l", "-z", "--end-of-options", &spec], None)
            .await?;
        if !out.success {
            // The directory does not exist or is not a tree.
            return Ok(None);
        }
        Ok(out
            .stdout
            .split(|&b| b == 0)
            .filter_map(|r| parse::parse_ls_tree_record(&String::from_utf8_lossy(r)))
            .find(|e| e.path == name)
            .map(|mut e| {
                e.path = path.to_owned();
                e
            }))
    }

    fn log_args(start: &Oid, q: &LogQuery, count: bool) -> Vec<String> {
        let mut args = vec!["rev-list".to_owned()];
        if count {
            args.push("--count".into());
        } else {
            if q.skip > 0 {
                args.push(format!("--skip={}", q.skip));
            }
            args.push(format!("--max-count={}", q.max_count));
        }
        if let Some(s) = &q.since {
            args.push(format!("--since={s}"));
        }
        if let Some(u) = &q.until {
            args.push(format!("--until={u}"));
        }
        if q.author.is_some() || q.committer.is_some() {
            args.push("--fixed-strings".into());
        }
        if let Some(a) = &q.author {
            args.push(format!("--author={a}"));
        }
        if let Some(c) = &q.committer {
            args.push(format!("--committer={c}"));
        }
        args.push("--end-of-options".into());
        args.push(start.as_str().to_owned());
        args.push("--".into());
        if let Some(p) = &q.path {
            if !p.is_empty() {
                args.push(p.clone());
            }
        }
        args
    }

    async fn obj_log(&self, repo: RepoId, start: &Oid, q: &LogQuery) -> Result<Vec<Oid>, GitError> {
        let git_dir = self.repo_path(repo)?;
        let args = Self::log_args(start, q, false);
        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
        let out = self.run_bytes(&git_dir, &refs, None).await?;
        if !out.success {
            return Err(GitError::Protocol(out.stderr));
        }
        Ok(String::from_utf8_lossy(&out.stdout).lines().filter_map(Oid::new).collect())
    }

    async fn obj_count(&self, repo: RepoId, start: &Oid, q: &LogQuery) -> Result<u64, GitError> {
        let git_dir = self.repo_path(repo)?;
        let args = Self::log_args(start, q, true);
        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
        let out = self.run_bytes(&git_dir, &refs, None).await?;
        if !out.success {
            return Err(GitError::Protocol(out.stderr));
        }
        String::from_utf8_lossy(&out.stdout)
            .trim()
            .parse()
            .map_err(|_| GitError::Protocol("unexpected rev-list --count output".into()))
    }

    async fn obj_diff(&self, repo: RepoId, commit: &Commit) -> Result<Vec<DiffEntry>, GitError> {
        let git_dir = self.repo_path(repo)?;
        let base = commit.parents.first().map_or(EMPTY_TREE, Oid::as_str);
        let new = commit.oid.as_str();
        let raw = self
            .run_bytes(
                &git_dir,
                &["diff-tree", "-r", "-z", "--raw", "--numstat", "-M", "--end-of-options", base, new],
                None,
            )
            .await?;
        if !raw.success {
            return Err(GitError::Protocol(raw.stderr));
        }
        let mut entries = parse::parse_diff_raw_numstat(&raw.stdout);
        let patch = self
            .run_bytes(
                &git_dir,
                &["diff-tree", "-r", "-p", "-M", "--no-color", "--no-ext-diff", "--end-of-options", base, new],
                None,
            )
            .await?;
        if !patch.success {
            return Err(GitError::Protocol(patch.stderr));
        }
        let patches = parse::split_patches(&String::from_utf8_lossy(&patch.stdout));
        if patches.len() == entries.len() {
            for (e, p) in entries.iter_mut().zip(patches) {
                if !e.binary {
                    e.patch = p;
                }
            }
        }
        Ok(entries)
    }
}

fn listing(out: &[u8], recursive: bool) -> TreeListing {
    let mut entries = Vec::new();
    let mut bytes = 0usize;
    let mut truncated = false;
    for rec in out.split(|&b| b == 0).filter(|r| !r.is_empty()) {
        if recursive {
            bytes += rec.len() + 1;
            if bytes > MAX_TREE_BYTES {
                truncated = true;
                break;
            }
        } else if entries.len() >= MAX_TREE_ENTRIES {
            truncated = true;
            break;
        }
        if let Some(e) = parse::parse_ls_tree_record(&String::from_utf8_lossy(rec)) {
            entries.push(e);
        }
    }
    TreeListing { entries, truncated }
}

impl<L: RepoLocator> ObjectReader for GitCli<L> {
    fn resolve<'a>(&'a self, repo: RepoId, rev: &'a str) -> impl Future<Output = Result<Option<Oid>, GitError>> + Send + 'a {
        self.obj_resolve(repo, rev)
    }
    fn object_info<'a>(
        &'a self,
        repo: RepoId,
        oid: &'a Oid,
    ) -> impl Future<Output = Result<Option<(ObjectType, u64)>, GitError>> + Send + 'a {
        self.obj_info(repo, oid)
    }
    fn read_commit<'a>(&'a self, repo: RepoId, oid: &'a Oid) -> impl Future<Output = Result<Lookup<Commit>, GitError>> + Send + 'a {
        self.obj_commit(repo, oid)
    }
    fn read_commits<'a>(&'a self, repo: RepoId, oids: &'a [Oid]) -> impl Future<Output = Result<Vec<Commit>, GitError>> + Send + 'a {
        self.obj_commits(repo, oids)
    }
    fn read_tag<'a>(&'a self, repo: RepoId, oid: &'a Oid) -> impl Future<Output = Result<Lookup<Tag>, GitError>> + Send + 'a {
        self.obj_tag(repo, oid)
    }
    fn read_blob<'a>(
        &'a self,
        repo: RepoId,
        oid: &'a Oid,
        max_read: u64,
    ) -> impl Future<Output = Result<Lookup<Blob>, GitError>> + Send + 'a {
        self.obj_blob(repo, oid, max_read)
    }
    fn list_tree<'a>(
        &'a self,
        repo: RepoId,
        oid: &'a Oid,
        recursive: bool,
    ) -> impl Future<Output = Result<Lookup<TreeListing>, GitError>> + Send + 'a {
        self.obj_tree(repo, oid, recursive)
    }
    fn entry_at<'a>(
        &'a self,
        repo: RepoId,
        commit: &'a Oid,
        path: &'a str,
    ) -> impl Future<Output = Result<Option<TreeEntry>, GitError>> + Send + 'a {
        self.obj_entry_at(repo, commit, path)
    }
    fn log<'a>(&'a self, repo: RepoId, start: &'a Oid, q: &'a LogQuery) -> impl Future<Output = Result<Vec<Oid>, GitError>> + Send + 'a {
        self.obj_log(repo, start, q)
    }
    fn count<'a>(&'a self, repo: RepoId, start: &'a Oid, q: &'a LogQuery) -> impl Future<Output = Result<u64, GitError>> + Send + 'a {
        self.obj_count(repo, start, q)
    }
    fn diff<'a>(&'a self, repo: RepoId, commit: &'a Commit) -> impl Future<Output = Result<Vec<DiffEntry>, GitError>> + Send + 'a {
        self.obj_diff(repo, commit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn revs_reject_options_and_revision_syntax() {
        for bad in ["", "-x", "--upload-pack=x", "a..b", "HEAD~1", "a^", "a:b", "a@{1}", "a b", "x\n", "@", "a/"] {
            assert!(!valid_rev(bad), "{bad:?}");
        }
        for ok in ["main", "feature/x", "refs/heads/main", "v1.0", "abc123"] {
            assert!(valid_rev(ok), "{ok:?}");
        }
    }

    #[test]
    fn paths_normalize() {
        assert_eq!(normalize_path("/a//b/").as_deref(), Some("a/b"));
        assert_eq!(normalize_path("").as_deref(), Some(""));
        assert_eq!(normalize_path("a/../b"), None);
    }
}
