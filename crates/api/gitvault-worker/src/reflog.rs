//! [`FileRefLog`]: the reconciler's `RefLog` port over git's reflog files.
//!
//! Git appends one line per ref update to `<git_dir>/logs/<ref>`:
//! `<old> <new> <name> <<email>> <unix-seconds> <tz>\t<message>`. This is
//! the format legacy parses in `LoggedPush.parse_reflog_line`
//! (`packages/git/app/models/logged_push.rb:64`, via `git push-log`).
//! Reading the file directly avoids a subprocess per item and works with the
//! files-backend layout only (not reftable).
//!
//! Bare repositories write a reflog only when `core.logAllRefUpdates` is
//! `always` or the log already exists; `gitvault-git` does not pass
//! `--create-reflog` yet (see the crate report). Without a log the
//! reconciler falls back to the ref's current value.
//!
//! Path safety: `RefName` follows `git check-ref-format`, which rejects `..`
//! components, so the joined path stays under `logs/`.

use std::future::Future;

use gitvault_core::error::GitError;
use gitvault_core::outbox::UnixMillis;
use gitvault_core::refs::{Oid, RefName};
use gitvault_core::RepoId;
use gitvault_git::RepoLocator;
use gitvault_jobs::reconcile::{RefLog, ReflogEntry};

pub struct FileRefLog<L> {
    locator: L,
}

impl<L: RepoLocator> FileRefLog<L> {
    pub fn new(locator: L) -> Self {
        Self { locator }
    }

    async fn read(&self, repo: RepoId, name: &RefName) -> Result<Option<Vec<ReflogEntry>>, GitError> {
        let dir = self.locator.locate(repo).ok_or(GitError::RepoNotFound)?;
        let path = dir.join("logs").join(name.as_str());
        match tokio::fs::read_to_string(&path).await {
            Ok(text) => Ok(Some(parse(&text))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(GitError::Other(format!("reading reflog: {}", e.kind()))),
        }
    }
}

/// Parses reflog lines, oldest first. Malformed lines are skipped.
pub fn parse(text: &str) -> Vec<ReflogEntry> {
    text.lines()
        .filter_map(|line| {
            let head = line.split('\t').next()?;
            let mut words = head.split(' ');
            let old = Oid::new(words.next()?)?;
            let new = Oid::new(words.next()?)?;
            let rest: Vec<&str> = words.collect();
            let secs: u64 = rest.get(rest.len().checked_sub(2)?)?.parse().ok()?;
            Some(ReflogEntry { old, new, at: UnixMillis(secs.saturating_mul(1000)) })
        })
        .collect()
}

impl<L: RepoLocator> RefLog for FileRefLog<L> {
    fn entries<'a>(
        &'a self,
        repo: RepoId,
        name: &'a RefName,
    ) -> impl Future<Output = Result<Option<Vec<ReflogEntry>>, GitError>> + Send + 'a {
        self.read(repo, name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_reflog_lines() {
        let z = "0".repeat(40);
        let a = "a".repeat(40);
        let text = format!(
            "{z} {a} GitVault <noreply@gitvault.example> 1700000000 +0000\tgitvault: update-ref\n\
             garbage line\n\
             {a} {z} Some One <s@x> 1700000100 -0700\n"
        );
        let entries = parse(&text);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].new.as_str(), a);
        assert_eq!(entries[0].at, UnixMillis(1_700_000_000_000));
        assert_eq!(entries[1].at, UnixMillis(1_700_000_100_000));
    }
}
