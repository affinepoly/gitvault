//! Git reads for the branch and compare endpoints: revision resolution,
//! merge-base, ahead/behind counts, the commit list of a comparison, commit
//! summaries and the file list of a diff.
//!
//! Legacy sources (`/work/decoded`):
//! - `packages/commits/app/models/github/comparison.rb` (`relationship`,
//!   `async_rev_list`, `async_commit_oids`, `async_merge_base`)
//! - `lib/github/diff.rb` (`DEFAULT_MAX_FILES = 300`)
//!
//! Like the rest of this crate, no request value can be read as a git option:
//! revisions pass [`valid_rev`] and always follow `--end-of-options`, and oids
//! are hex-only `Oid`s.

use std::future::Future;

use gitvault_core::error::GitError;
use gitvault_core::ids::RepoId;
use gitvault_core::refs::Oid;

use crate::{GitCli, RepoLocator};

/// Legacy `GitVault::Diff::DEFAULT_MAX_FILES`.
pub const DEFAULT_MAX_FILES: usize = 300;

/// A name, email and time (seconds since the epoch) from a commit header.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Signature {
    pub name: String,
    pub email: String,
    pub time: i64,
}

/// What the commit hashes of the branch and compare responses need.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitSummary {
    pub oid: Oid,
    pub tree: Oid,
    pub parents: Vec<Oid>,
    pub author: Signature,
    pub committer: Signature,
    /// The message with trailing whitespace removed (legacy `Commit#message`).
    pub message: String,
    /// Whether the commit carries a `gpgsig` header.
    pub signed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileStatus {
    Added,
    Removed,
    Modified,
    Renamed,
    Copied,
    Changed,
}

impl FileStatus {
    /// Legacy `DiffEntry#status_label`.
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

/// One file of a diff.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileChange {
    pub path: String,
    /// The old path for renames and copies.
    pub old_path: Option<String>,
    pub status: FileStatus,
    /// Blob after the change, or before it for removals.
    pub blob: Option<Oid>,
    pub additions: u64,
    pub deletions: u64,
    /// The hunks (from the first `@@` line), absent for binary files and
    /// changes without content.
    pub patch: Option<String>,
}

/// Read port for comparisons. Lives here, like `objects::ObjectReader`.
pub trait CompareReader: Send + Sync {
    /// Resolves a user revision (branch, tag, full or abbreviated sha) to a
    /// commit. `None` when it does not resolve or is not a commit-ish.
    fn resolve_commit<'a>(
        &'a self,
        repo: RepoId,
        rev: &'a str,
    ) -> impl Future<Output = Result<Option<Oid>, GitError>> + Send + 'a;

    /// The best common ancestor, or `None` for unrelated histories.
    fn merge_base<'a>(
        &'a self,
        repo: RepoId,
        base: &'a Oid,
        head: &'a Oid,
    ) -> impl Future<Output = Result<Option<Oid>, GitError>> + Send + 'a;

    /// `(ahead, behind)`: commits only in `head`, and only in `base`.
    fn ahead_behind<'a>(
        &'a self,
        repo: RepoId,
        base: &'a Oid,
        head: &'a Oid,
    ) -> impl Future<Output = Result<(u64, u64), GitError>> + Send + 'a;

    /// Commits reachable from `head` and not from `base`, oldest first
    /// (legacy `rev_list(head, exclude_oids: base, reverse: true)`).
    fn rev_list<'a>(
        &'a self,
        repo: RepoId,
        base: &'a Oid,
        head: &'a Oid,
    ) -> impl Future<Output = Result<Vec<Oid>, GitError>> + Send + 'a;

    /// Summaries in the order given. Missing or non-commit oids are skipped.
    fn commit_summaries<'a>(
        &'a self,
        repo: RepoId,
        oids: &'a [Oid],
    ) -> impl Future<Output = Result<Vec<CommitSummary>, GitError>> + Send + 'a;

    /// The files changed from `from` to `to`, with rename detection, at most
    /// `max_files` entries.
    fn diff_files<'a>(
        &'a self,
        repo: RepoId,
        from: &'a Oid,
        to: &'a Oid,
        max_files: usize,
    ) -> impl Future<Output = Result<Vec<FileChange>, GitError>> + Send + 'a;
}

/// A revision that is safe to pass to git after `--end-of-options`: no leading
/// `-`, no whitespace or control characters, and none of the revision-syntax
/// characters (`..`, `^`, `~`, `:`, `@{`) that would let a ref name select
/// something else.
pub fn valid_rev(rev: &str) -> bool {
    !rev.is_empty()
        && rev.len() <= 1024
        && !rev.starts_with('-')
        && !rev.contains("..")
        && !rev.contains("@{")
        && !rev
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || matches!(c, '^' | '~' | ':' | '?' | '*' | '[' | '\\'))
}

/// `Name <email> 1700000000 +0000` from an author or committer header.
fn parse_signature(v: &str) -> Signature {
    let (name, rest) = v.split_once(" <").unwrap_or((v, ""));
    let (email, rest) = rest.split_once('>').unwrap_or((rest, ""));
    let time = rest.split_whitespace().next().and_then(|t| t.parse().ok()).unwrap_or(0);
    Signature { name: name.to_owned(), email: email.to_owned(), time }
}

/// Parses a raw commit object.
fn parse_commit(oid: Oid, body: &[u8]) -> Result<CommitSummary, GitError> {
    let text = String::from_utf8_lossy(body);
    let (headers, message) = text.split_once("\n\n").unwrap_or((&text, ""));
    let mut tree = None;
    let mut parents = Vec::new();
    let mut author = None;
    let mut committer = None;
    let mut signed = false;
    for line in headers.lines() {
        let Some((key, value)) = line.split_once(' ') else { continue };
        match key {
            "tree" => tree = Oid::new(value),
            "parent" => parents.extend(Oid::new(value)),
            "author" => author = Some(parse_signature(value)),
            "committer" => committer = Some(parse_signature(value)),
            "gpgsig" | "gpgsig-sha256" => signed = true,
            _ => {}
        }
    }
    let bad = || GitError::Protocol(format!("malformed commit {}", oid.as_str()));
    Ok(CommitSummary {
        tree: tree.ok_or_else(bad)?,
        parents,
        author: author.ok_or_else(bad)?,
        committer: committer.ok_or_else(bad)?,
        message: message.trim_end().to_owned(),
        signed,
        oid,
    })
}

impl<L: RepoLocator> GitCli<L> {
    async fn cmp_resolve(&self, repo: RepoId, rev: &str) -> Result<Option<Oid>, GitError> {
        if !valid_rev(rev) {
            return Ok(None);
        }
        let git_dir = self.repo_path(repo)?;
        let spec = format!("{rev}^{{commit}}");
        let out = self
            .run(&git_dir, ["rev-parse", "--verify", "--quiet", "--end-of-options", spec.as_str()])
            .await?;
        if !out.success {
            return Ok(None);
        }
        Ok(Oid::new(out.stdout.trim()))
    }

    async fn cmp_merge_base(&self, repo: RepoId, base: &Oid, head: &Oid) -> Result<Option<Oid>, GitError> {
        let git_dir = self.repo_path(repo)?;
        let out = self.run(&git_dir, ["merge-base", base.as_str(), head.as_str()]).await?;
        if !out.success {
            // Exit 1 with no output: no common ancestor.
            if out.stderr.is_empty() {
                return Ok(None);
            }
            return Err(GitError::Protocol(out.stderr));
        }
        Ok(Oid::new(out.stdout.trim()))
    }

    async fn cmp_ahead_behind(&self, repo: RepoId, base: &Oid, head: &Oid) -> Result<(u64, u64), GitError> {
        let git_dir = self.repo_path(repo)?;
        let range = format!("{}...{}", base.as_str(), head.as_str());
        let out = self
            .run(&git_dir, ["rev-list", "--left-right", "--count", "--end-of-options", range.as_str()])
            .await?;
        if !out.success {
            return Err(GitError::Protocol(out.stderr));
        }
        let mut it = out.stdout.split_whitespace().map(str::parse::<u64>);
        match (it.next(), it.next()) {
            // Left side is base-only (behind), right side head-only (ahead).
            (Some(Ok(behind)), Some(Ok(ahead))) => Ok((ahead, behind)),
            _ => Err(GitError::Protocol(format!("unexpected rev-list --count output: {:?}", out.stdout))),
        }
    }

    async fn cmp_rev_list(&self, repo: RepoId, base: &Oid, head: &Oid) -> Result<Vec<Oid>, GitError> {
        let git_dir = self.repo_path(repo)?;
        let exclude = format!("^{}", base.as_str());
        let out = self
            .run(&git_dir, ["rev-list", "--reverse", "--end-of-options", head.as_str(), exclude.as_str()])
            .await?;
        if !out.success {
            return Err(GitError::Protocol(out.stderr));
        }
        Ok(out.stdout.lines().filter_map(|l| Oid::new(l.trim())).collect())
    }

    async fn cmp_summaries(&self, repo: RepoId, oids: &[Oid]) -> Result<Vec<CommitSummary>, GitError> {
        if oids.is_empty() {
            return Ok(Vec::new());
        }
        let git_dir = self.repo_path(repo)?;
        let mut input = Vec::new();
        for o in oids {
            input.extend_from_slice(o.as_str().as_bytes());
            input.push(b'\n');
        }
        let out = self.cat_file_batch(&git_dir, &input).await?;
        let mut commits = Vec::with_capacity(oids.len());
        let mut buf = &out[..];
        for oid in oids {
            let nl = buf
                .iter()
                .position(|&b| b == b'\n')
                .ok_or_else(|| GitError::Protocol("truncated cat-file output".into()))?;
            let header = String::from_utf8_lossy(&buf[..nl]).into_owned();
            buf = &buf[nl + 1..];
            let parts: Vec<&str> = header.split(' ').collect();
            if parts.len() != 3 {
                // "<oid> missing"
                continue;
            }
            let size: usize = parts[2]
                .parse()
                .map_err(|_| GitError::Protocol(format!("unexpected cat-file header: {header:?}")))?;
            if buf.len() < size + 1 {
                return Err(GitError::Protocol("truncated cat-file output".into()));
            }
            let body = &buf[..size];
            buf = &buf[size + 1..];
            if parts[1] == "commit" {
                commits.push(parse_commit(oid.clone(), body)?);
            }
        }
        Ok(commits)
    }

    /// `git cat-file --batch` with `input` on stdin.
    async fn cat_file_batch(&self, git_dir: &std::path::Path, input: &[u8]) -> Result<Vec<u8>, GitError> {
        use std::process::Stdio;
        use tokio::io::AsyncWriteExt;
        let mut cmd = tokio::process::Command::new(&self.git);
        cmd.arg("--git-dir")
            .arg(git_dir)
            .args(["cat-file", "--batch"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("LC_ALL", "C")
            .kill_on_drop(true);
        for var in crate::SCRUBBED_ENV {
            cmd.env_remove(var);
        }
        let mut child = cmd.spawn().map_err(|e| GitError::Other(format!("failed to run git: {e}")))?;
        let mut pipe = child.stdin.take().expect("stdin is piped");
        let input = input.to_vec();
        // Write concurrently with reading so large outputs cannot deadlock.
        tokio::spawn(async move {
            let _ = pipe.write_all(&input).await;
        });
        let out = child
            .wait_with_output()
            .await
            .map_err(|e| GitError::Other(format!("failed to run git: {e}")))?;
        if !out.status.success() {
            return Err(GitError::Protocol(String::from_utf8_lossy(&out.stderr).trim().to_owned()));
        }
        Ok(out.stdout)
    }

    async fn cmp_diff(&self, repo: RepoId, from: &Oid, to: &Oid, max_files: usize) -> Result<Vec<FileChange>, GitError> {
        let git_dir = self.repo_path(repo)?;
        let (a, b) = (from.as_str(), to.as_str());
        let raw = self
            .run(&git_dir, ["diff-tree", "-r", "-z", "-M", "--no-commit-id", "--abbrev=40", "--raw", a, b])
            .await?;
        if !raw.success {
            return Err(GitError::Protocol(raw.stderr));
        }
        let num = self.run(&git_dir, ["diff-tree", "-r", "-z", "-M", "--no-commit-id", "--numstat", a, b]).await?;
        if !num.success {
            return Err(GitError::Protocol(num.stderr));
        }
        let patch = self.run(&git_dir, ["diff-tree", "-r", "-M", "--no-commit-id", "-p", "--no-color", a, b]).await?;
        if !patch.success {
            return Err(GitError::Protocol(patch.stderr));
        }
        let mut files = parse_raw_z(&raw.stdout)?;
        let stats = parse_numstat_z(&num.stdout)?;
        let patches = split_patches(&patch.stdout);
        for (i, f) in files.iter_mut().enumerate() {
            if let Some(&(add, del)) = stats.get(i) {
                f.additions = add.unwrap_or(0);
                f.deletions = del.unwrap_or(0);
                if add.is_none() {
                    // Binary: no patch.
                    continue;
                }
            }
            f.patch = patches.get(i).cloned().flatten();
        }
        files.truncate(max_files);
        Ok(files)
    }
}

/// `diff-tree -z --raw`: `:<mode> <mode> <sha> <sha> <status>\0<path>\0[<path>\0]`.
fn parse_raw_z(out: &str) -> Result<Vec<FileChange>, GitError> {
    let bad = || GitError::Protocol(format!("unexpected diff-tree output: {out:?}"));
    let mut parts = out.split('\0');
    let mut files = Vec::new();
    while let Some(meta) = parts.next() {
        let meta = meta.trim_start_matches('\n');
        if meta.is_empty() {
            continue;
        }
        let fields: Vec<&str> = meta.trim_start_matches(':').split(' ').collect();
        if fields.len() != 5 {
            return Err(bad());
        }
        let (old_sha, new_sha, st) = (fields[2], fields[3], fields[4]);
        let status = match st.as_bytes().first() {
            Some(b'A') => FileStatus::Added,
            Some(b'D') => FileStatus::Removed,
            Some(b'M') => FileStatus::Modified,
            Some(b'R') => FileStatus::Renamed,
            Some(b'C') => FileStatus::Copied,
            Some(_) => FileStatus::Changed,
            None => return Err(bad()),
        };
        let first = parts.next().ok_or_else(bad)?.to_owned();
        let (path, old_path) = if matches!(status, FileStatus::Renamed | FileStatus::Copied) {
            (parts.next().ok_or_else(bad)?.to_owned(), Some(first))
        } else {
            (first, None)
        };
        let blob = if status == FileStatus::Removed { Oid::new(old_sha) } else { Oid::new(new_sha) };
        files.push(FileChange { path, old_path, status, blob, additions: 0, deletions: 0, patch: None });
    }
    Ok(files)
}

/// `diff-tree -z --numstat`: `<add>\t<del>\t<path>\0` or, for renames,
/// `<add>\t<del>\t\0<old>\0<new>\0`. Binary files show `-`.
#[allow(clippy::type_complexity)]
fn parse_numstat_z(out: &str) -> Result<Vec<(Option<u64>, Option<u64>)>, GitError> {
    let mut parts = out.split('\0');
    let mut stats = Vec::new();
    while let Some(rec) = parts.next() {
        let rec = rec.trim_start_matches('\n');
        if rec.is_empty() {
            continue;
        }
        let mut f = rec.splitn(3, '\t');
        let (Some(a), Some(d), Some(path)) = (f.next(), f.next(), f.next()) else {
            return Err(GitError::Protocol(format!("unexpected numstat record: {rec:?}")));
        };
        if path.is_empty() {
            // Rename: two more NUL-terminated paths follow.
            parts.next();
            parts.next();
        }
        stats.push((a.parse().ok(), d.parse().ok()));
    }
    Ok(stats)
}

/// Splits `diff-tree -p` output into one hunk text per file, in order. Files
/// without hunks (mode changes, binary, empty) get `None`.
fn split_patches(out: &str) -> Vec<Option<String>> {
    let mut patches = Vec::new();
    let mut current: Option<(bool, String)> = None;
    for line in out.split_inclusive('\n') {
        if line.starts_with("diff --git ") {
            if let Some((_, text)) = current.take() {
                patches.push(finish_patch(text));
            }
            current = Some((false, String::new()));
            continue;
        }
        if let Some((in_hunks, text)) = current.as_mut() {
            if !*in_hunks && line.starts_with("@@") {
                *in_hunks = true;
            }
            if *in_hunks {
                text.push_str(line);
            }
        }
    }
    if let Some((_, text)) = current {
        patches.push(finish_patch(text));
    }
    patches
}

fn finish_patch(text: String) -> Option<String> {
    let t = text.strip_suffix('\n').unwrap_or(&text);
    (!t.is_empty()).then(|| t.to_owned())
}

impl<L: RepoLocator> CompareReader for GitCli<L> {
    fn resolve_commit<'a>(
        &'a self,
        repo: RepoId,
        rev: &'a str,
    ) -> impl Future<Output = Result<Option<Oid>, GitError>> + Send + 'a {
        self.cmp_resolve(repo, rev)
    }

    fn merge_base<'a>(
        &'a self,
        repo: RepoId,
        base: &'a Oid,
        head: &'a Oid,
    ) -> impl Future<Output = Result<Option<Oid>, GitError>> + Send + 'a {
        self.cmp_merge_base(repo, base, head)
    }

    fn ahead_behind<'a>(
        &'a self,
        repo: RepoId,
        base: &'a Oid,
        head: &'a Oid,
    ) -> impl Future<Output = Result<(u64, u64), GitError>> + Send + 'a {
        self.cmp_ahead_behind(repo, base, head)
    }

    fn rev_list<'a>(
        &'a self,
        repo: RepoId,
        base: &'a Oid,
        head: &'a Oid,
    ) -> impl Future<Output = Result<Vec<Oid>, GitError>> + Send + 'a {
        self.cmp_rev_list(repo, base, head)
    }

    fn commit_summaries<'a>(
        &'a self,
        repo: RepoId,
        oids: &'a [Oid],
    ) -> impl Future<Output = Result<Vec<CommitSummary>, GitError>> + Send + 'a {
        self.cmp_summaries(repo, oids)
    }

    fn diff_files<'a>(
        &'a self,
        repo: RepoId,
        from: &'a Oid,
        to: &'a Oid,
        max_files: usize,
    ) -> impl Future<Output = Result<Vec<FileChange>, GitError>> + Send + 'a {
        self.cmp_diff(repo, from, to, max_files)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::FlatLocator;
    use std::path::Path;
    use std::process::Command;

    fn git(dir: &Path, args: &[&str], stdin: Option<&str>) -> String {
        use std::io::Write;
        let mut child = Command::new("git")
            .arg("--git-dir")
            .arg(dir)
            .args(args)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_AUTHOR_NAME", "A U")
            .env("GIT_AUTHOR_EMAIL", "a@example.invalid")
            .env("GIT_AUTHOR_DATE", "1700000000 +0000")
            .env("GIT_COMMITTER_NAME", "C U")
            .env("GIT_COMMITTER_EMAIL", "c@example.invalid")
            .env("GIT_COMMITTER_DATE", "1700000100 +0000")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(stdin.unwrap_or("").as_bytes()).unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success(), "git {args:?}");
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    }

    #[test]
    fn revs_reject_options_and_syntax() {
        assert!(valid_rev("main"));
        assert!(valid_rev("feature/x"));
        for bad in ["", "-x", "a..b", "a^", "a~1", "HEAD@{1}", "a:b", "a b"] {
            assert!(!valid_rev(bad), "{bad}");
        }
    }

    #[tokio::test]
    async fn ahead_behind_merge_base_and_diff() {
        let tmp = tempfile::tempdir().unwrap();
        let loc = FlatLocator::new(tmp.path());
        let id = RepoId::new(1).unwrap();
        let dir = loc.path_for(id);
        assert!(Command::new("git").args(["init", "--bare", "-q"]).arg(&dir).status().unwrap().success());
        let b1 = git(&dir, &["hash-object", "-w", "--stdin"], Some("one\n"));
        let b2 = git(&dir, &["hash-object", "-w", "--stdin"], Some("one\ntwo\n"));
        let t1 = git(&dir, &["mktree"], Some(&format!("100644 blob {b1}\ta.txt\n")));
        let t2 = git(&dir, &["mktree"], Some(&format!("100644 blob {b2}\ta.txt\n100644 blob {b1}\tb.txt\n")));
        let c0 = git(&dir, &["commit-tree", &t1, "-m", "c0"], None);
        let c1 = git(&dir, &["commit-tree", &t2, "-p", &c0, "-m", "c1\n\nbody\n"], None);
        let c2 = git(&dir, &["commit-tree", &t1, "-p", &c0, "-m", "c2"], None);
        git(&dir, &["update-ref", "refs/heads/main", &c1], None);

        let cli = GitCli::new(loc);
        let o = |s: &str| Oid::new(s).unwrap();
        assert_eq!(cli.resolve_commit(id, "main").await.unwrap(), Some(o(&c1)));
        assert_eq!(cli.resolve_commit(id, "nope").await.unwrap(), None);
        assert_eq!(cli.resolve_commit(id, &c2[..10]).await.unwrap(), Some(o(&c2)));
        assert_eq!(cli.merge_base(id, &o(&c2), &o(&c1)).await.unwrap(), Some(o(&c0)));
        assert_eq!(cli.ahead_behind(id, &o(&c2), &o(&c1)).await.unwrap(), (1, 1));
        assert_eq!(cli.ahead_behind(id, &o(&c0), &o(&c1)).await.unwrap(), (1, 0));
        assert_eq!(cli.rev_list(id, &o(&c0), &o(&c1)).await.unwrap(), vec![o(&c1)]);

        let s = cli.commit_summaries(id, &[o(&c1), o(&c0)]).await.unwrap();
        assert_eq!(s.len(), 2);
        assert_eq!(s[0].message, "c1\n\nbody");
        assert_eq!(s[0].parents, vec![o(&c0)]);
        assert_eq!(s[0].author.time, 1_700_000_000);
        assert_eq!(s[0].committer.name, "C U");

        let files = cli.diff_files(id, &o(&c0), &o(&c1), 300).await.unwrap();
        assert_eq!(files.len(), 2);
        assert_eq!(files[0].path, "a.txt");
        assert_eq!(files[0].status, FileStatus::Modified);
        assert_eq!((files[0].additions, files[0].deletions), (1, 0));
        assert_eq!(files[0].patch.as_deref(), Some("@@ -1 +1,2 @@\n one\n+two"));
        assert_eq!(files[1].status, FileStatus::Added);
        assert_eq!(cli.diff_files(id, &o(&c0), &o(&c1), 1).await.unwrap().len(), 1);
    }
}
