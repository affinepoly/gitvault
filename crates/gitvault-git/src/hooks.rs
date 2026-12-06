//! Custom pre-receive hooks, run as local executables.
//!
//! Legacy: `Repository#check_custom_hooks`
//! (`packages/refs/app/models/repository/refs_dependency.rb`) sends the line
//! `"<old> <new> <ref>"` to the configured hooks through gitrpc, and a non-zero
//! exit status fails the write with the hook's stdout followed by stderr.
//!
//! Here, the hooks for a repository are the executable files in
//! `<root>/<repo_id>/`, run in name order. The first failure stops the run.
//!
//! Choices that differ from, or are not fixed by, the legacy code:
//! - Exit status 127 rejects the write. Legacy treats 127 as a pass (its
//!   comment calls it a workaround for tests); rejecting is the safe direction.
//! - The input line ends with `\n`, as git's own pre-receive input does.
//! - A hook that runs longer than the timeout is killed and the write rejected.
//! - Hooks get a minimal environment: `PATH`, `LC_ALL=C`, `GIT_DIR` (the
//!   repository), `GITVAULT_REPO_ID`, and `GITVAULT_ACTOR_ID` when known. The
//!   legacy sockstat variables are not reproduced.
//! - Output is capped at `MAX_OUTPUT` bytes.

use std::future::Future;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use gitvault_core::auth::Principal;
use gitvault_core::error::GitError;
use gitvault_core::ports::{HookOutcome, PreReceiveHooks};
use gitvault_core::refs::UpdateRef;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::Command;

use crate::RepoLocator;

/// Largest hook output kept for the error message.
pub const MAX_OUTPUT: usize = 64 * 1024;

const HOOK_PATH: &str = "/usr/local/bin:/usr/bin:/bin";

pub struct ScriptHooks<L> {
    root: PathBuf,
    locator: L,
    timeout: Duration,
}

impl<L: RepoLocator> ScriptHooks<L> {
    pub fn new(root: impl Into<PathBuf>, locator: L, timeout: Duration) -> Self {
        Self { root: root.into(), locator, timeout }
    }

    /// Executable regular files in the repository's hook directory, by name.
    fn hooks_for(&self, repo_id: u64) -> Result<Vec<PathBuf>, GitError> {
        let dir = self.root.join(repo_id.to_string());
        let entries = match std::fs::read_dir(&dir) {
            Ok(e) => e,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(GitError::Other(format!("cannot read hook directory: {e}"))),
        };
        let mut hooks = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|e| GitError::Other(format!("cannot read hook directory: {e}")))?;
            let meta = entry.metadata().map_err(|e| GitError::Other(format!("cannot stat hook: {e}")))?;
            if meta.is_file() && meta.permissions().mode() & 0o111 != 0 {
                hooks.push(entry.path());
            }
        }
        hooks.sort();
        Ok(hooks)
    }

    async fn run_all(&self, cmd: &UpdateRef, principal: &Principal) -> Result<HookOutcome, GitError> {
        let hooks = self.hooks_for(cmd.repo.get())?;
        if hooks.is_empty() {
            return Ok(HookOutcome::Accepted);
        }
        let git_dir = self.locator.locate(cmd.repo).ok_or(GitError::RepoNotFound)?;
        let line = format!("{} {} {}\n", cmd.expected_old.as_str(), cmd.new.as_str(), cmd.name.as_str());
        for hook in hooks {
            if let HookOutcome::Rejected { output } = self.run_one(&hook, &git_dir, &line, cmd, principal).await? {
                return Ok(HookOutcome::Rejected { output });
            }
        }
        Ok(HookOutcome::Accepted)
    }

    async fn run_one(
        &self,
        hook: &Path,
        git_dir: &Path,
        line: &str,
        cmd: &UpdateRef,
        principal: &Principal,
    ) -> Result<HookOutcome, GitError> {
        let mut command = Command::new(hook);
        command
            .current_dir(git_dir)
            .env_clear()
            .env("PATH", HOOK_PATH)
            .env("LC_ALL", "C")
            .env("GIT_DIR", git_dir)
            .env("GITVAULT_REPO_ID", cmd.repo.get().to_string())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            // Nothing has been written yet, so a cancelled hook can be killed.
            .kill_on_drop(true);
        if let Principal::Actor { id } = principal {
            command.env("GITVAULT_ACTOR_ID", id.to_string());
        }
        // ETXTBSY: a concurrently forked process can briefly hold a just-written
        // hook open for writing. Retry a few times before giving up.
        let mut attempt = 0;
        let mut child = loop {
            match command.spawn() {
                Ok(child) => break child,
                Err(e) if e.raw_os_error() == Some(26) && attempt < 5 => {
                    attempt += 1;
                    tokio::time::sleep(Duration::from_millis(10 * attempt)).await;
                }
                Err(e) => return Err(GitError::Other(format!("cannot start hook: {e}"))),
            }
        };

        let mut stdin = child.stdin.take().expect("piped stdin");
        let mut stdout = child.stdout.take().expect("piped stdout");
        let mut stderr = child.stderr.take().expect("piped stderr");
        let input = line.to_owned();
        let work = async move {
            // A hook may exit without reading its input; a broken pipe is fine.
            let _ = stdin.write_all(input.as_bytes()).await;
            drop(stdin);
            let (mut out, mut err) = (Vec::new(), Vec::new());
            let (r1, r2, status) =
                tokio::join!(stdout.read_to_end(&mut out), stderr.read_to_end(&mut err), child.wait());
            r1.and(r2).map_err(|e| GitError::Other(format!("cannot read hook output: {e}")))?;
            let status = status.map_err(|e| GitError::Other(format!("hook did not finish: {e}")))?;
            Ok::<_, GitError>((status, out, err))
        };
        let (status, out, err) = match tokio::time::timeout(self.timeout, work).await {
            Ok(result) => result?,
            Err(_) => {
                return Ok(HookOutcome::Rejected {
                    output: format!("pre-receive hook timed out after {} seconds\n", self.timeout.as_secs()),
                })
            }
        };
        if status.success() {
            return Ok(HookOutcome::Accepted);
        }
        let mut output = out;
        output.extend_from_slice(&err);
        output.truncate(MAX_OUTPUT);
        Ok(HookOutcome::Rejected { output: String::from_utf8_lossy(&output).into_owned() })
    }
}

impl<L: RepoLocator> PreReceiveHooks for ScriptHooks<L> {
    fn run<'a>(
        &'a self,
        cmd: &'a UpdateRef,
        principal: &'a Principal,
    ) -> impl Future<Output = Result<HookOutcome, GitError>> + Send + 'a {
        self.run_all(cmd, principal)
    }
}
