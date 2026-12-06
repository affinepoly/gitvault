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
use gitvault_repos::store::AccountLookup;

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

    /// The login, and the stealth address `{id}+{login}@users.noreply.{host}`
    /// (`StealthEmail`, `lib/github/config.rb:1630-1634`): a user's private
    /// addresses are never written into commits.
    fn git_author(&self, principal: &Principal) -> GitIdentity {
        let id = principal.actor_id().unwrap_or(0);
        let login = self.core.accounts.by_id(id).map(|a| a.login.clone()).unwrap_or_else(|| format!("user-{id}"));
        GitIdentity { email: format!("{id}+{login}@{}", stealth_host(&self.core.config.web_base)), name: login }
    }

    fn now(&self) -> i64 {
        Full::now(self)
    }
}

/// `users.noreply.` and the web host without scheme or port.
fn stealth_host(web_base: &str) -> String {
    let host = web_base.split("://").nth(1).unwrap_or(web_base);
    let host = host.split('/').next().unwrap_or(host);
    let host = host.rsplit_once(':').filter(|(_, p)| p.chars().all(|c| c.is_ascii_digit())).map_or(host, |(h, _)| h);
    format!("users.noreply.{host}")
}

#[cfg(test)]
mod tests {
    #[test]
    fn stealth_host_drops_scheme_port_and_path() {
        assert_eq!(super::stealth_host("https://gitvault.example:8443/x"), "users.noreply.gitvault.example");
        assert_eq!(super::stealth_host("http://localhost"), "users.noreply.localhost");
    }
}
