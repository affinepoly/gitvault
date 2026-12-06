//! `gitvault-api-contents`: file create/update/delete, git blob, tree,
//! commit and tag creation, and `repos/merge`.
//!
//! Objects are written by `gitvault_git_write::GitWriter` over the core
//! git adapter's locator, so they land in the repositories the core reads.
//! Every ref move goes through the core `UpdateRefService` of [`Full`],
//! whose protections and rulesets are the API-configured ones (see
//! `mount::protection`).

use std::sync::Arc;

use gitvault_api_contents::{ContentsBackend, GitIdentity};
use gitvault_core::auth::Principal;
use gitvault_git::FlatLocator;
use gitvault_git_write::GitWriter;

use crate::identity::Identities;
use crate::state::{Core, Full};

pub struct Stores {
    pub writer: GitWriter<FlatLocator>,
}

impl Stores {
    pub fn new(core: &Arc<Core>) -> Self {
        Self { writer: GitWriter::new(core.git.locator().clone()) }
    }
}

impl ContentsBackend for Full {
    type Writer = GitWriter<FlatLocator>;

    fn writer(&self) -> &Self::Writer {
        &self.repo.contents.writer
    }

    /// `current_user.git_author_name` / `git_author_email` ([`Identities`]):
    /// the profile name (else the login) and the primary email, or the
    /// noreply address when the primary email is private or missing
    /// (`set_commit_metadata`, repository_contents.rb:464-468).
    fn git_author(&self, principal: &Principal) -> GitIdentity {
        let id = principal.actor_id().unwrap_or(0);
        let (name, email) = Identities::of(self).git_author(id).unwrap_or_else(|| {
            let host = Identities::of(self).stealth_host();
            (format!("user-{id}"), format!("{id}+user-{id}@{host}"))
        });
        GitIdentity { name, email }
    }

    fn now(&self) -> i64 {
        Full::now(self)
    }
}
