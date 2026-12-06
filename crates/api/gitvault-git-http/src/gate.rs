//! [`RepoGate`]: who may fetch from or push to a repository, for every
//! transport (HTTP and SSH): the account checks, then the gitauth
//! repository check ([`access::check`]).

use gitvault_core::auth::Principal;

use crate::access::{self, Failure, GitAction};
use crate::{GitHttpBackend, GitRepo};

/// Admits a principal to a repository.
pub struct RepoGate<'a, B> {
    backend: &'a B,
}

impl<'a, B: GitHttpBackend> RepoGate<'a, B> {
    /// A gate over `backend`'s stores.
    ///
    /// # Parameters:
    /// - `backend`: the git host's backend.
    pub fn new(backend: &'a B) -> Self {
        Self { backend }
    }

    /// Checks that `principal` may perform `action` on `owner/name`.
    ///
    /// # Parameters:
    /// - `principal`: who is asking (already authenticated).
    /// - `owner`: the owner login from the path.
    /// - `name`: the repository name from the path, with or without `.git`.
    /// - `action`: fetch or push.
    ///
    /// # Note
    /// A suspended account is refused before the repository is looked up
    /// (legacy checks `:suspended` before any repository status).
    ///
    /// # Returns
    /// Ok() and the repository when admitted.
    ///
    /// # Errors
    /// The legacy [`Failure`] otherwise.
    pub async fn admit(&self, principal: &Principal, owner: &str, name: &str, action: GitAction) -> Result<GitRepo, Failure> {
        let b = self.backend;
        if let Some(id) = principal.person_id() {
            if b.suspended(id).await {
                return Err(Failure::Suspended);
            }
        }
        let name = name.strip_suffix(".git").unwrap_or(name);
        let found = b.resolve(owner, name).await;
        let web = &b.settings().web_base;
        match access::check(b.authz(), principal, found.as_ref(), action, None, web) {
            Ok(()) => {}
            // Only this message names the member; look the login up for it.
            Err(Failure::AccessDeniedToUser { .. }) => {
                let login = match principal.actor_id() {
                    Some(id) => b.login(id).await,
                    None => None,
                };
                access::check(b.authz(), principal, found.as_ref(), action, login.as_deref(), web)?;
            }
            Err(f) => return Err(f),
        }
        found.ok_or(Failure::NotFound { anonymous: matches!(principal, Principal::Anonymous) })
    }
}
