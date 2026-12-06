//! Receiving a push without moving refs.
//!
//! git's own receive-pack unpacks into a temporary object directory
//! (`tmp_objdir`, `GIT_QUARANTINE_PATH`), runs pre-receive, migrates the
//! objects and only then updates refs. Here the same quarantine is driven by
//! hand so that every ref update can go through gitvault-core's
//! `UpdateRefService` instead:
//!
//! 1. [`Quarantine::unpack`] runs `index-pack --stdin --fix-thin` with
//!    `GIT_OBJECT_DIRECTORY` pointing at the quarantine and the repository's
//!    object store as an alternate. `GIT_QUARANTINE_PATH` is set too, so git
//!    itself refuses any ref update in that environment.
//! 2. [`Quarantine::missing`] is the connectivity check (git's
//!    `check_connected`: `rev-list --objects --stdin --not --all`).
//! 3. The quarantine implements `RefReader` over repository + quarantine, so
//!    rules (fast-forward, merge commits, workflow files, status-check
//!    commits) can be evaluated before anything is migrated.
//!    [`Quarantine::dry_run`] adds a `RefStore` whose compare-and-swap writes
//!    nothing, for a dry run of the whole write path.
//! 4. [`Quarantine::migrate`] moves the objects into the repository, packs
//!    before their indexes, as `tmp_objdir_migrate` does. Dropping the
//!    quarantine without migrating deletes it.

use std::future::Future;
use std::path::{Path, PathBuf};

use gitvault_core::error::GitError;
use gitvault_core::ids::RepoId;
use gitvault_core::ports::{CommitInfo, RefEntry, RefReader, RefStore};
use gitvault_core::refs::{ObjectType, Oid, RefName, UpdateRef};
use gitvault_git::runner::{GitCommand, GitRunner, Output};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};

/// git's message when unpacking fails (`receive-pack`: `unpack_status`).
pub const UNPACK_FAILED: &str = "index-pack abnormal exit";
/// The unpack status for a packfile over the size limit (git: `receive.maxInputSize`).
pub const PACK_TOO_LARGE: &str = "pack exceeds maximum allowed size";

/// A temporary object directory for one push. See the module docs.
pub struct Quarantine {
    runner: GitRunner,
    repo: RepoId,
    git_dir: PathBuf,
    /// The repository's object directory.
    objects: PathBuf,
    dir: tempfile::TempDir,
}

impl Quarantine {
    pub(crate) async fn create(runner: GitRunner, repo: RepoId, git_dir: PathBuf) -> Result<Self, GitError> {
        let objects = git_dir.join("objects");
        let parent = objects.clone();
        let dir = blocking(move || {
            let dir = tempfile::Builder::new().prefix("tmp_objdir-incoming-").tempdir_in(&parent)?;
            std::fs::create_dir(dir.path().join("pack"))?;
            Ok(dir)
        })
        .await?;
        Ok(Self { runner, repo, git_dir, objects, dir })
    }

    pub fn repo(&self) -> RepoId {
        self.repo
    }

    /// The quarantine directory (tests and diagnostics).
    pub fn path(&self) -> &Path {
        self.dir.path()
    }

    /// A git command that sees repository + quarantine objects and may not
    /// update refs.
    fn cmd(&self) -> GitCommand<'_> {
        let q = self.dir.path().to_string_lossy().into_owned();
        self.runner
            .cmd(&self.git_dir)
            .env("GIT_OBJECT_DIRECTORY", &q)
            .env("GIT_ALTERNATE_OBJECT_DIRECTORIES", &self.objects.to_string_lossy())
            .env("GIT_QUARANTINE_PATH", &q)
    }

    async fn read<I, S>(&self, args: I) -> Result<Output, GitError>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<std::ffi::OsStr>,
    {
        self.cmd().args(args).run().await
    }

    /// Indexes a buffered `pack` into the quarantine; see
    /// [`Quarantine::unpack_stream`].
    ///
    /// # Parameters:
    /// - `pack`: the packfile bytes, possibly empty.
    ///
    /// # Errors
    /// The `unpack <reason>` text when git refuses the pack.
    pub async fn unpack(&self, pack: Vec<u8>) -> Result<(), String> {
        self.unpack_stream(&pack[..], u64::MAX).await
    }

    /// Streams a packfile into the quarantine through `index-pack`, never
    /// holding more than one read buffer of it in memory.
    ///
    /// # Parameters:
    /// - `pack`: the packfile stream (the rest of a receive-pack request).
    /// - `max_bytes`: the largest packfile accepted.
    ///
    /// # Note
    /// An empty stream (a push of deletes only) is a no-op. Objects are
    /// checked as git's `receive.fsckObjects` does (`--strict`, with the
    /// HFS+ and NTFS `.git` path checks), and git runs with an empty
    /// environment. The caller bounds the time it may take.
    ///
    /// # Errors
    /// The `unpack <reason>` text: [`PACK_TOO_LARGE`] past `max_bytes`,
    /// otherwise [`UNPACK_FAILED`].
    pub async fn unpack_stream<R: AsyncRead + Unpin>(&self, mut pack: R, max_bytes: u64) -> Result<(), String> {
        let failed = || UNPACK_FAILED.to_owned();
        let mut buf = vec![0u8; 64 * 1024];
        let mut n = pack.read(&mut buf).await.map_err(|_| failed())?;
        if n == 0 {
            return Ok(());
        }
        let mut cmd = self.cmd().clean_env().args(["-c", "core.protectHFS=true", "-c", "core.protectNTFS=true"]);
        cmd = cmd.args(["index-pack", "--stdin", "--fix-thin", "--strict"]);
        if max_bytes != u64::MAX {
            cmd = cmd.arg(format!("--max-input-size={max_bytes}"));
        }
        let mut child = cmd.spawn().await.map_err(|_| failed())?;
        let mut stdin = child.stdin.take().ok_or_else(failed)?;
        let mut stdout = child.stdout.take().ok_or_else(failed)?;
        let drain = tokio::spawn(async move { tokio::io::copy(&mut stdout, &mut tokio::io::sink()).await });
        let mut total = 0u64;
        let mut too_large = false;
        // index-pack stops reading at the end of the pack, which may come
        // before the end of the stream (an SSH client waits for the report
        // without closing its side): stop feeding as soon as git exits.
        while n > 0 {
            total += n as u64;
            if total > max_bytes {
                too_large = true;
                break;
            }
            if stdin.write_all(&buf[..n]).await.is_err() {
                // git stopped reading: its exit status says why.
                break;
            }
            n = tokio::select! {
                biased;
                _ = child.exited() => 0,
                r = pack.read(&mut buf) => r.map_err(|_| failed())?,
            };
        }
        if too_large {
            child.kill().await;
            return Err(PACK_TOO_LARGE.to_owned());
        }
        drop(stdin);
        let exit = child.wait().await.map_err(|_| failed())?;
        let _ = drain.await;
        if exit.success() {
            Ok(())
        } else if exit.stderr.contains("pack exceeds maximum allowed size") {
            Err(PACK_TOO_LARGE.to_owned())
        } else {
            Err(failed())
        }
    }

    /// The oids among `wanted` that are not fully connected: the object or
    /// something it reaches is in neither the repository nor the quarantine.
    pub async fn missing(&self, wanted: &[Oid]) -> Result<Vec<Oid>, GitError> {
        let mut missing = Vec::new();
        for oid in wanted {
            let out = self
                .cmd()
                .args(["rev-list", "--objects", "--quiet", "--stdin", "--not", "--all"])
                .stdin(format!("{}\n", oid.as_str()))
                .run()
                .await?;
            if !out.success() {
                missing.push(oid.clone());
            }
        }
        Ok(missing)
    }

    /// Moves the quarantined objects into the repository. Runs to completion
    /// once started (fundamental 05): a half-migrated pack must not be left
    /// behind by a dropped request.
    pub async fn migrate(self) -> Result<(), GitError> {
        let src = self.dir.path().to_owned();
        let dst = self.objects.clone();
        let task = tokio::task::spawn_blocking(move || migrate_dir(&src, &dst));
        let result = task.await.map_err(|e| GitError::Other(format!("object migration panicked: {e}")))?;
        result.map_err(|e| GitError::Other(format!("object migration failed: {e}")))
        // `self.dir` is dropped here and removes what is left (empty directories).
    }

    /// The write path's `RefStore` + `RefReader` for a dry run: reads see the
    /// quarantine, and the compare-and-swap writes nothing.
    pub fn dry_run(&self) -> DryRunRefs<'_> {
        DryRunRefs(self)
    }

    fn check_repo(&self, repo: RepoId) -> Result<(), GitError> {
        if repo == self.repo {
            Ok(())
        } else {
            Err(GitError::RepoNotFound)
        }
    }
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> std::io::Result<T> + Send + 'static) -> Result<T, GitError> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| GitError::Other(format!("blocking task failed: {e}")))?
        .map_err(|e| GitError::Other(format!("quarantine I/O failed: {e}")))
}

/// `tmp_objdir`'s `pack_copy_priority`: within `pack/`, `.keep` first, then
/// `.pack`, `.rev`, and `.idx` last, so readers never find an index whose
/// pack is missing.
fn copy_priority(rel: &Path) -> u8 {
    let name = rel.to_string_lossy();
    if !name.starts_with("pack") {
        return 0;
    }
    match rel.extension().and_then(|e| e.to_str()) {
        Some("keep") => 1,
        Some("pack") => 2,
        Some("rev") => 3,
        Some("idx") => 4,
        _ => 5,
    }
}

fn migrate_dir(src: &Path, dst: &Path) -> std::io::Result<()> {
    let mut files = Vec::new();
    collect(src, Path::new(""), &mut files)?;
    files.sort_by_key(|rel| (copy_priority(rel), rel.clone()));
    for rel in files {
        let to = dst.join(&rel);
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent)?;
        }
        // Objects are content-addressed: an existing file has the same content.
        if to.exists() {
            continue;
        }
        std::fs::rename(src.join(&rel), &to)?;
    }
    Ok(())
}

fn collect(root: &Path, rel: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for entry in std::fs::read_dir(root.join(rel))? {
        let entry = entry?;
        let path = rel.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            collect(root, &path, out)?;
        } else if !path.starts_with("info") {
            out.push(path);
        }
    }
    Ok(())
}

/// The `tree` and `parent` headers of a raw commit.
fn commit_info_from(raw: &str) -> Option<CommitInfo> {
    let head = raw.split("\n\n").next().unwrap_or("");
    let mut tree = None;
    let mut parents = Vec::new();
    for line in head.lines() {
        if let Some(t) = line.strip_prefix("tree ") {
            tree = Some(Oid::new(t)?);
        } else if let Some(p) = line.strip_prefix("parent ") {
            parents.push(Oid::new(p)?);
        }
    }
    Some(CommitInfo { tree: tree?, parents })
}

// The reads mirror `gitvault_git`'s `GitCli` implementation, with the
// quarantine environment added.
impl Quarantine {
    async fn current_ref(&self, name: &RefName) -> Result<Option<Oid>, GitError> {
        let out = self.read(["show-ref", "--verify", "--hash", name.as_str()]).await?;
        if out.success() {
            let raw = out.text();
            return Oid::new(raw.trim())
                .map(Some)
                .ok_or_else(|| GitError::Protocol(format!("unexpected show-ref output: {:?}", raw.trim())));
        }
        if out.stderr.contains("not a valid ref") {
            return Ok(None);
        }
        Err(GitError::Protocol(out.stderr))
    }

    async fn list(&self, repo: RepoId, prefix: &str) -> Result<Vec<RefEntry>, GitError> {
        self.check_repo(repo)?;
        let out = self.read(["for-each-ref", "--format=%(objectname)%00%(objecttype)%00%(refname)"]).await?.ok()?;
        let mut refs = Vec::new();
        for line in out.text().lines() {
            let mut parts = line.split('\0');
            let (Some(oid), Some(ty), Some(name)) = (parts.next(), parts.next(), parts.next()) else {
                return Err(GitError::Protocol(format!("unexpected for-each-ref line: {line:?}")));
            };
            if !name.starts_with(prefix) {
                continue;
            }
            let (Some(oid), Some(object_type), Ok(name)) = (Oid::new(oid), ObjectType::parse(ty), RefName::new(name))
            else {
                continue;
            };
            refs.push(RefEntry { name, oid, object_type });
        }
        Ok(refs)
    }

    async fn type_of(&self, repo: RepoId, oid: &Oid) -> Result<Option<ObjectType>, GitError> {
        self.check_repo(repo)?;
        let out = self.read(["cat-file", "-t", oid.as_str()]).await?;
        Ok(if out.success() { ObjectType::parse(out.text().trim()) } else { None })
    }

    async fn ancestor(&self, repo: RepoId, ancestor: &Oid, descendant: &Oid) -> Result<bool, GitError> {
        self.check_repo(repo)?;
        let out = self.read(["merge-base", "--is-ancestor", ancestor.as_str(), descendant.as_str()]).await?;
        Ok(out.success())
    }

    async fn merges(&self, repo: RepoId, new: &Oid, exclude: Option<&Oid>) -> Result<bool, GitError> {
        self.check_repo(repo)?;
        let mut args = vec!["rev-list".to_owned(), "--merges".into(), "--max-count=1".into(), "--end-of-options".into()];
        args.push(new.as_str().to_owned());
        if let Some(old) = exclude {
            args.push(format!("^{}", old.as_str()));
        }
        let out = self.read(&args).await?.ok()?;
        Ok(!out.text().trim().is_empty())
    }

    async fn files(&self, repo: RepoId, commitish: &Oid, dirs: &[&str]) -> Result<Vec<(String, Oid)>, GitError> {
        self.check_repo(repo)?;
        let peeled = format!("{}^{{tree}}", commitish.as_str());
        let out = self.read(["rev-parse", "--verify", "-q", "--end-of-options", &peeled]).await?;
        if !out.success() {
            return Ok(Vec::new());
        }
        let tree = out.text().trim().to_owned();
        let mut args = vec!["ls-tree".to_owned(), "-r".into(), "-z".into(), "--full-tree".into(), tree, "--".into()];
        args.extend(dirs.iter().map(|d| d.to_string()));
        let out = self.read(&args).await?.ok()?;
        let mut files = Vec::new();
        for entry in out.text().split('\0').filter(|e| !e.is_empty()) {
            let Some((meta, path)) = entry.split_once('\t') else {
                return Err(GitError::Protocol(format!("unexpected ls-tree entry: {entry:?}")));
            };
            let mut meta = meta.split(' ');
            let (_, Some("blob"), Some(oid)) = (meta.next(), meta.next(), meta.next()) else { continue };
            if !dirs.iter().any(|d| path.starts_with(d)) {
                continue;
            }
            let oid = Oid::new(oid).ok_or_else(|| GitError::Protocol(format!("unexpected ls-tree oid: {oid:?}")))?;
            files.push((path.to_owned(), oid));
        }
        Ok(files)
    }

    async fn blob(&self, repo: RepoId, commitish: &Oid, path: &str) -> Result<Option<Oid>, GitError> {
        self.check_repo(repo)?;
        let spec = format!("{}:{}", commitish.as_str(), path);
        let out = self.read(["rev-parse", "--verify", "-q", "--end-of-options", &spec]).await?;
        Ok(if out.success() { Oid::new(out.text().trim()) } else { None })
    }

    async fn commit(&self, repo: RepoId, oid: &Oid) -> Result<Option<CommitInfo>, GitError> {
        self.check_repo(repo)?;
        let out = self.read(["cat-file", "commit", oid.as_str()]).await?;
        if !out.success() {
            return Ok(None);
        }
        commit_info_from(&out.text())
            .map(Some)
            .ok_or_else(|| GitError::Protocol("unexpected commit object".into()))
    }
}

impl RefReader for Quarantine {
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

/// See [`Quarantine::dry_run`].
pub struct DryRunRefs<'q>(&'q Quarantine);

impl RefReader for DryRunRefs<'_> {
    fn list_refs<'a>(
        &'a self,
        repo: RepoId,
        prefix: &'a str,
    ) -> impl Future<Output = Result<Vec<RefEntry>, GitError>> + Send + 'a {
        self.0.list(repo, prefix)
    }

    fn object_type<'a>(
        &'a self,
        repo: RepoId,
        oid: &'a Oid,
    ) -> impl Future<Output = Result<Option<ObjectType>, GitError>> + Send + 'a {
        self.0.type_of(repo, oid)
    }

    fn is_ancestor<'a>(
        &'a self,
        repo: RepoId,
        ancestor: &'a Oid,
        descendant: &'a Oid,
    ) -> impl Future<Output = Result<bool, GitError>> + Send + 'a {
        self.0.ancestor(repo, ancestor, descendant)
    }

    fn contains_merge_commit<'a>(
        &'a self,
        repo: RepoId,
        new: &'a Oid,
        exclude: Option<&'a Oid>,
    ) -> impl Future<Output = Result<bool, GitError>> + Send + 'a {
        self.0.merges(repo, new, exclude)
    }

    fn files_under<'a>(
        &'a self,
        repo: RepoId,
        commitish: &'a Oid,
        dirs: &'a [&'a str],
    ) -> impl Future<Output = Result<Vec<(String, Oid)>, GitError>> + Send + 'a {
        self.0.files(repo, commitish, dirs)
    }

    fn blob_at<'a>(
        &'a self,
        repo: RepoId,
        commitish: &'a Oid,
        path: &'a str,
    ) -> impl Future<Output = Result<Option<Oid>, GitError>> + Send + 'a {
        self.0.blob(repo, commitish, path)
    }

    fn commit_info<'a>(
        &'a self,
        repo: RepoId,
        oid: &'a Oid,
    ) -> impl Future<Output = Result<Option<CommitInfo>, GitError>> + Send + 'a {
        self.0.commit(repo, oid)
    }
}

impl RefStore for DryRunRefs<'_> {
    async fn current(&self, repo: RepoId, name: &RefName) -> Result<Option<Oid>, GitError> {
        self.0.check_repo(repo)?;
        self.0.current_ref(name).await
    }

    /// Writes nothing. The real write happens later through the repository's
    /// own `RefStore`, which re-checks the precondition under the ref lock.
    async fn compare_and_swap(&self, cmd: &UpdateRef) -> Result<(), GitError> {
        self.0.check_repo(cmd.repo)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packs_migrate_before_indexes() {
        let mut v = [
            PathBuf::from("pack/pack-1.idx"),
            PathBuf::from("pack/pack-1.pack"),
            PathBuf::from("ab/cdef"),
            PathBuf::from("pack/pack-1.rev"),
        ];
        v.sort_by_key(|p| (copy_priority(p), p.clone()));
        let names: Vec<_> = v.iter().map(|p| p.to_string_lossy().into_owned()).collect();
        assert_eq!(names, ["ab/cdef", "pack/pack-1.pack", "pack/pack-1.rev", "pack/pack-1.idx"]);
    }

    #[test]
    fn commit_headers() {
        let raw = "tree 1111111111111111111111111111111111111111\nparent 2222222222222222222222222222222222222222\nauthor a <a> 1 +0000\n\nmsg\nparent x\n";
        let info = commit_info_from(raw).unwrap();
        assert_eq!(info.parents.len(), 1);
        assert!(commit_info_from("author x\n\n").is_none());
    }
}
