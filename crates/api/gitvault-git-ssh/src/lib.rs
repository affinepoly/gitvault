//! Git over SSH.
//!
//! An SSH server ([`SshServer`], on `russh`) that only serves git:
//!
//! | Command | Access | Legacy |
//! |---|---|---|
//! | `git-upload-pack '<owner>/<repo>.git'` | read | babeld + gitauth `read` |
//! | `git-receive-pack '<owner>/<repo>.git'` | write | babeld + gitauth `write`, then `/_commit_refs` |
//! | `git-lfs-authenticate <owner>/<repo>.git upload\|download` | write / read | `GitAuth::GitLFS` |
//!
//! - Authentication is by public key only, as user `git`: a registered,
//!   verified user key acts as its user (full access, like legacy SSH
//!   keys); a deploy key acts through
//!   [`DeployKeyGrant`](gitvault_git_http::access::DeployKeyGrant) (its own
//!   repository, read-only keys refused for pushes). The key is found by
//!   its SHA-256 fingerprint and the whole key is compared, as legacy
//!   `GitAuth::SSHKey#verify` does. Passwords, keyboard-interactive and
//!   certificates are refused.
//! - Commands are parsed strictly ([`command::GitCommand`]): no shell ever
//!   runs, only the three commands above, and repository paths are
//!   `owner/name` with an optional `.git` and leading `/`.
//! - Every check is the HTTP transport's: [`RepoGate`] (suspended accounts,
//!   the gitauth repository check) and [`PushReceiver`] (quarantine, the
//!   write path through `UpdateRefService`, per-ref report-status). The
//!   limits are the same [`GitHttpSettings`] and the slots the same
//!   [`GitGuards`](gitvault_git_http::GitGuards).
//! - Shells, PTYs, subsystems and port forwarding are refused.
//! - The host key comes from a file ([`host_key::HostKey`]); generating one
//!   is for development.
//!
//! [`RepoGate`]: gitvault_git_http::RepoGate
//! [`PushReceiver`]: gitvault_git_http::PushReceiver
//! [`GitHttpSettings`]: gitvault_git_http::GitHttpSettings

pub mod command;
pub mod host_key;
mod server;
mod session;

use std::future::Future;

use gitvault_core::ids::RepoId;
use gitvault_git_http::{GitHttpBackend, GitRepo};

pub use server::{SshServer, SshSettings};

/// Who a registered SSH key belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyOwner {
    /// A user's authentication key.
    User(u64),
    /// A repository's deploy key.
    Deploy {
        /// The repository.
        repo: RepoId,
        /// Whether pushes are refused.
        read_only: bool,
    },
}

/// A registered public key (`public_keys` row) as the SSH server needs it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegisteredKey {
    /// `public_keys.id`.
    pub id: u64,
    /// The owner.
    pub owner: KeyOwner,
    /// The stored key, `<algorithm> <base64>` (a comment is ignored).
    pub key: String,
    /// Whether the key is verified; unverified keys cannot authenticate.
    pub verified: bool,
}

impl RegisteredKey {
    /// Whether `offered` (`<algorithm> <base64>`) is this key.
    ///
    /// # Parameters:
    /// - `offered`: the key the client proved it holds, in OpenSSH form.
    pub fn matches(&self, offered: &str) -> bool {
        let mut stored = self.key.split_whitespace();
        let mut offered = offered.split_whitespace();
        matches!((stored.next(), stored.next(), offered.next(), offered.next()),
            (Some(a), Some(b), Some(c), Some(d)) if a == c && b == d)
    }
}

/// What the SSH server needs beyond the HTTP transport's backend.
pub trait SshBackend: GitHttpBackend {
    /// The registered key with this fingerprint (user or deploy key).
    ///
    /// # Parameters:
    /// - `fingerprint_sha256`: base64 SHA-256, without padding or prefix.
    ///
    /// # Returns
    /// The key, or `None` when no key has this fingerprint or the store
    /// cannot answer (the client is then refused).
    fn find_key<'a>(&'a self, fingerprint_sha256: &'a str) -> impl Future<Output = Option<RegisteredKey>> + Send + 'a;

    /// Records that the key authenticated (legacy `PublicKey#access!`).
    ///
    /// # Parameters:
    /// - `key`: the key that authenticated.
    fn key_used<'a>(&'a self, _key: &'a RegisteredKey) -> impl Future<Output = ()> + Send + 'a {
        std::future::ready(())
    }

    /// The `git-lfs-authenticate` answer: the LFS endpoint and a
    /// short-lived header that authorizes LFS batch requests for this key
    /// on this repository.
    ///
    /// # Parameters:
    /// - `repo`: the repository, already admitted for the operation.
    /// - `key`: the key that authenticated.
    /// - `upload`: `upload` (else `download`).
    ///
    /// # Returns
    /// The JSON document, or `None` when LFS is not available.
    fn lfs_authenticate<'a>(
        &'a self,
        repo: &'a GitRepo,
        key: &'a RegisteredKey,
        upload: bool,
    ) -> impl Future<Output = Option<String>> + Send + 'a;
}
