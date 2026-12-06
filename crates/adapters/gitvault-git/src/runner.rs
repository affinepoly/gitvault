//! The one place this crate starts `git`.
//!
//! Every git command goes through [`GitRunner`], so they all get the same
//! environment, output capture and error mapping:
//! - system and user config are ignored (`GIT_CONFIG_NOSYSTEM`,
//!   `GIT_CONFIG_GLOBAL=/dev/null`), prompts are off and `LC_ALL=C` keeps
//!   messages stable for the few places that match on them;
//! - variables that could point git at another repository, object store or
//!   identity are removed, so `--git-dir` is the only repository input;
//! - [`Cancel`] decides whether dropping the request kills git. Writes such as
//!   `update-ref` must run to completion once started (fundamental 05); reads
//!   may be stopped.
//!
//! No call here blocks: everything runs through `tokio::process`.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use gitvault_core::error::GitError;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::{Child, Command};

/// Environment variables removed before running git. They would select
/// another repository or object store, or override commit identities.
pub(crate) const SCRUBBED_ENV: &[&str] = &[
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_NAMESPACE",
    "GIT_CEILING_DIRECTORIES",
    "GIT_AUTHOR_NAME",
    "GIT_AUTHOR_EMAIL",
    "GIT_AUTHOR_DATE",
    "GIT_COMMITTER_NAME",
    "GIT_COMMITTER_EMAIL",
    "GIT_COMMITTER_DATE",
];

/// Variables set for every git command.
const FIXED_ENV: &[(&str, &str)] = &[
    ("GIT_CONFIG_NOSYSTEM", "1"),
    ("GIT_CONFIG_GLOBAL", "/dev/null"),
    ("GIT_TERMINAL_PROMPT", "0"),
    ("LC_ALL", "C"),
];

/// What happens to a running command when its future is dropped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cancel {
    /// Kill git. For reads, which have no side effects.
    Kill,
    /// Let git finish. For writes: a started ref update must complete.
    Finish,
}

/// Captured result of a git command.
#[derive(Clone, Debug)]
pub struct Output {
    /// Exit code; `None` when git was ended by a signal.
    pub code: Option<i32>,
    pub stdout: Vec<u8>,
    /// Lossy UTF-8, trimmed.
    pub stderr: String,
}

impl Output {
    pub fn success(&self) -> bool {
        self.code == Some(0)
    }

    /// Stdout as (lossy) UTF-8.
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.stdout).into_owned()
    }

    /// `Ok(self)` on exit 0, otherwise `GitError::Protocol(stderr)`.
    pub fn ok(self) -> Result<Self, GitError> {
        if self.success() {
            Ok(self)
        } else {
            Err(GitError::Protocol(self.stderr))
        }
    }
}

/// A git version such as `2.39.5`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct GitVersion {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
}

/// `merge-tree --write-tree`, used by `merge`, needs git 2.38.
pub const MIN_GIT_VERSION: GitVersion = GitVersion { major: 2, minor: 38, patch: 0 };

impl GitVersion {
    /// Parses `git version` output: `git version 2.39.5`, also with suffixes
    /// such as `2.39.5.windows.1` or ` (Apple Git-143)`.
    pub fn parse(out: &str) -> Option<Self> {
        let v = out.trim().strip_prefix("git version ")?.split_whitespace().next()?;
        let mut nums = v.split('.').map(|p| p.parse::<u32>().ok());
        let major = nums.next()??;
        let minor = nums.next()??;
        let patch = nums.next().flatten().unwrap_or(0);
        Some(Self { major, minor, patch })
    }
}

impl std::fmt::Display for GitVersion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

/// Runs git with a fixed binary and a scrubbed environment.
#[derive(Clone, Debug)]
pub struct GitRunner {
    git: PathBuf,
}

impl GitRunner {
    pub fn new(git: impl Into<PathBuf>) -> Self {
        Self { git: git.into() }
    }

    pub fn binary(&self) -> &Path {
        &self.git
    }

    /// The installed git version; an error if it is older than
    /// [`MIN_GIT_VERSION`] or cannot be determined. Meant for startup.
    pub async fn check_version(&self) -> Result<GitVersion, GitError> {
        let out = self.global().arg("version").max_output(4096).run().await?.ok()?;
        let text = out.text();
        let v = GitVersion::parse(&text)
            .ok_or_else(|| GitError::Other(format!("cannot parse git version: {:?}", text.trim())))?;
        if v < MIN_GIT_VERSION {
            return Err(GitError::Other(format!("git {v} is too old; gitvault needs {MIN_GIT_VERSION} or newer")));
        }
        Ok(v)
    }

    /// A command against the bare repository at `git_dir`.
    pub fn cmd(&self, git_dir: &Path) -> GitCommand<'_> {
        let mut c = self.global();
        c.git_dir = Some(git_dir.to_owned());
        c
    }

    /// A command not tied to a repository (such as `git version`).
    pub fn global(&self) -> GitCommand<'_> {
        GitCommand {
            runner: self,
            git_dir: None,
            literal_pathspecs: false,
            args: Vec::new(),
            env: Vec::new(),
            stdin: None,
            cancel: Cancel::Kill,
            max_output: None,
        }
    }
}

/// One git invocation, built up and then [`run`](GitCommand::run).
#[must_use]
pub struct GitCommand<'r> {
    runner: &'r GitRunner,
    git_dir: Option<PathBuf>,
    literal_pathspecs: bool,
    args: Vec<OsString>,
    env: Vec<(String, String)>,
    stdin: Option<Vec<u8>>,
    cancel: Cancel,
    max_output: Option<usize>,
}

impl GitCommand<'_> {
    pub fn arg(mut self, arg: impl AsRef<OsStr>) -> Self {
        self.args.push(arg.as_ref().to_owned());
        self
    }

    pub fn args<I, S>(mut self, args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        self.args.extend(args.into_iter().map(|a| a.as_ref().to_owned()));
        self
    }

    /// Adds `--literal-pathspecs` before the subcommand.
    pub fn literal_pathspecs(mut self) -> Self {
        self.literal_pathspecs = true;
        self
    }

    /// Sets an extra variable, applied after scrubbing (commit identities).
    pub fn env(mut self, key: &str, value: &str) -> Self {
        self.env.push((key.to_owned(), value.to_owned()));
        self
    }

    pub fn stdin(mut self, input: impl Into<Vec<u8>>) -> Self {
        self.stdin = Some(input.into());
        self
    }

    /// Default: [`Cancel::Kill`].
    pub fn cancel(mut self, cancel: Cancel) -> Self {
        self.cancel = cancel;
        self
    }

    /// Fails with `GitError::Other` when stdout grows past `bytes`.
    pub fn max_output(mut self, bytes: usize) -> Self {
        self.max_output = Some(bytes);
        self
    }

    pub async fn run(self) -> Result<Output, GitError> {
        let mut cmd = Command::new(&self.runner.git);
        if let Some(dir) = &self.git_dir {
            cmd.arg("--git-dir").arg(dir);
        }
        if self.literal_pathspecs {
            cmd.arg("--literal-pathspecs");
        }
        cmd.args(&self.args)
            .stdin(if self.stdin.is_some() { Stdio::piped() } else { Stdio::null() })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(self.cancel == Cancel::Kill);
        scrub_git_env(&mut cmd);
        for (k, v) in &self.env {
            cmd.env(k, v);
        }
        let mut child = spawn(&mut cmd).await.map_err(|e| GitError::Other(format!("failed to run git: {e}")))?;
        if let Some(input) = self.stdin {
            let mut pipe = child.stdin.take().expect("stdin is piped");
            // Write concurrently with reading so large outputs cannot deadlock.
            // git may exit without reading everything; a broken pipe is fine.
            tokio::spawn(async move {
                let _ = pipe.write_all(&input).await;
            });
        }
        let mut stdout = child.stdout.take().expect("stdout is piped");
        let mut stderr = child.stderr.take().expect("stderr is piped");
        let cap = self.max_output;
        let read_out = async move {
            let mut buf = Vec::new();
            match cap {
                // Read one byte past the cap to detect overflow, then drop the
                // pipe so git stops on EPIPE instead of blocking.
                Some(cap) => (&mut stdout).take(cap as u64 + 1).read_to_end(&mut buf).await?,
                None => stdout.read_to_end(&mut buf).await?,
            };
            drop(stdout);
            Ok::<_, std::io::Error>(buf)
        };
        let mut err = Vec::new();
        let (out, e, status) = tokio::join!(read_out, stderr.read_to_end(&mut err), child.wait());
        let io = |e: std::io::Error| GitError::Other(format!("failed to run git: {e}"));
        let out = out.map_err(io)?;
        e.map_err(io)?;
        let status = status.map_err(io)?;
        if let Some(cap) = cap {
            if out.len() > cap {
                return Err(GitError::Other(format!("git output exceeded {cap} bytes")));
            }
        }
        Ok(Output { code: status.code(), stdout: out, stderr: String::from_utf8_lossy(&err).trim().to_owned() })
    }
}

/// Applies the fixed variables and removes the scrubbed ones.
fn scrub_git_env(cmd: &mut Command) {
    for (k, v) in FIXED_ENV {
        cmd.env(k, v);
    }
    for var in SCRUBBED_ENV {
        cmd.env_remove(var);
    }
}

/// Spawns `cmd`, retrying on ETXTBSY: a concurrently forked process can
/// briefly hold a just-written executable open for writing.
pub(crate) async fn spawn(cmd: &mut Command) -> std::io::Result<Child> {
    const ETXTBSY: i32 = 26;
    let mut attempt = 0;
    loop {
        match cmd.spawn() {
            Ok(child) => return Ok(child),
            Err(e) if e.raw_os_error() == Some(ETXTBSY) && attempt < 5 => {
                attempt += 1;
                tokio::time::sleep(Duration::from_millis(10 * attempt)).await;
            }
            Err(e) => return Err(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn output_cap_is_enforced() {
        let r = GitRunner::new("git");
        let out = r.global().arg("version").run().await.unwrap();
        assert!(out.success() && out.text().starts_with("git version"));
        let err = r.global().arg("version").max_output(4).run().await.unwrap_err();
        assert!(matches!(err, GitError::Other(m) if m.contains("exceeded")));
    }

    #[test]
    fn version_parsing() {
        let v = GitVersion::parse;
        assert_eq!(v("git version 2.39.5\n"), Some(GitVersion { major: 2, minor: 39, patch: 5 }));
        assert_eq!(v("git version 2.38.0.windows.1"), Some(GitVersion { major: 2, minor: 38, patch: 0 }));
        assert_eq!(v("git version 2.37.1 (Apple Git-137.1)"), Some(GitVersion { major: 2, minor: 37, patch: 1 }));
        assert_eq!(v("git version 2.40"), Some(GitVersion { major: 2, minor: 40, patch: 0 }));
        assert_eq!(v("hg 6.0"), None);
    }

    fn fake_git(dir: &Path, version: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join("git");
        std::fs::write(&path, format!("#!/bin/sh\necho 'git version {version}'\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    #[tokio::test]
    async fn version_check_requires_2_38() {
        assert!(GitRunner::new("git").check_version().await.unwrap() >= MIN_GIT_VERSION);
        let tmp = tempfile::tempdir().unwrap();
        let old = GitRunner::new(fake_git(tmp.path(), "2.37.9"));
        assert!(matches!(old.check_version().await, Err(GitError::Other(m)) if m.contains("too old")));
        let newer = tmp.path().join("newer");
        std::fs::create_dir(&newer).unwrap();
        let ok = GitRunner::new(fake_git(&newer, "2.38.0"));
        assert_eq!(ok.check_version().await.unwrap(), MIN_GIT_VERSION);
    }

    #[tokio::test]
    async fn missing_binary_is_other_error() {
        let err = GitRunner::new("/nonexistent/git").global().arg("version").run().await.unwrap_err();
        assert!(matches!(err, GitError::Other(_)));
    }
}
