//! [`GitArchiver`]: the [`ArchiveGenerator`] port on `git archive` and
//! `git describe`, run through `gitvault_git::runner::GitRunner`.
//!
//! Legacy hands the archive to codeload, which runs `git archive` on the
//! file server (`ArchiveCommand#to_hash`, `archive_command.rb:119`); the
//! description comes from `spokes_api.describe` (`legacy_archive_command.rb:35`).

use gitvault_core::error::GitError;
use gitvault_core::ids::RepoId;
use gitvault_core::refs::Oid;
use gitvault_git::runner::GitRunner;
use gitvault_git::RepoLocator;

use crate::archive::ArchiveFormat;
use crate::ArchiveGenerator;

/// Largest archive buffered in memory, by default (256 MiB).
pub const DEFAULT_MAX_ARCHIVE_BYTES: usize = 256 * 1024 * 1024;

pub struct GitArchiver<L> {
    runner: GitRunner,
    locator: L,
    max_bytes: usize,
}

impl<L: RepoLocator> GitArchiver<L> {
    /// Uses `git` from `PATH`.
    pub fn new(locator: L) -> Self {
        Self { runner: GitRunner::new("git"), locator, max_bytes: DEFAULT_MAX_ARCHIVE_BYTES }
    }

    pub fn with_runner(runner: GitRunner, locator: L, max_bytes: usize) -> Self {
        Self { runner, locator, max_bytes }
    }
}

/// `git describe` would read anything that looks like an option.
fn safe_rev(rev: &str) -> bool {
    !rev.is_empty() && !rev.starts_with('-') && !rev.contains('\0')
}

impl<L: RepoLocator> ArchiveGenerator for GitArchiver<L> {
    async fn archive(&self, repo: RepoId, format: ArchiveFormat, prefix: &str, commit: &Oid) -> Result<Vec<u8>, GitError> {
        {
            let dir = self.locator.locate(repo).ok_or(GitError::RepoNotFound)?;
            let out = self
                .runner
                .cmd(&dir)
                .arg("archive")
                .arg(format!("--format={}", format.git_format()))
                .arg(format!("--prefix={prefix}/"))
                .arg(commit.as_str())
                .max_output(self.max_bytes)
                .run()
                .await?
                .ok()?;
            Ok(out.stdout)
        }
    }

    async fn describe(&self, repo: RepoId, commitish: &str, abbrev: usize) -> Result<Option<String>, GitError> {
        {
            if !safe_rev(commitish) {
                return Ok(None);
            }
            let dir = self.locator.locate(repo).ok_or(GitError::RepoNotFound)?;
            let out = self
                .runner
                .cmd(&dir)
                .arg("describe")
                .arg("--tags")
                .arg(format!("--abbrev={abbrev}"))
                .arg("--end-of-options")
                .arg(commitish)
                .max_output(4096)
                .run()
                .await?;
            // No tag reachable, or a bad name: legacy rescues to nil.
            if !out.success() {
                return Ok(None);
            }
            let s = out.text().trim().to_owned();
            Ok((!s.is_empty()).then_some(s))
        }
    }
}
