//! Users as git authors: the identity of commits made on a user's behalf
//! (contents writes, git data commits and tags, pull request merges) and
//! the account a commit email belongs to (`author` / `committer` of commit
//! bodies). The rules are `gitvault_users::commit_identity`; this module
//! reads the accounts, emails and profiles they need.
//!
//! The noreply host is `users.noreply.<web host>` (`GitVault.stealth_email_host_name`),
//! from the configured web base.

use std::sync::Arc;

use gitvault_api_accounts::AccountDetails;
use gitvault_repos::model::AccountKind;
use gitvault_repos::store::AccountLookup;
use gitvault_users::commit_identity::{
    git_author_email, git_author_name, parse_stealth_email, stealth_email_host, StealthRef,
};

use crate::mount::people::accounts::Details;
use crate::mount::people::users::CoreUsers;
use crate::state::{Core, Full};

/// What the identity rules read. Clones share the rows.
#[derive(Clone)]
pub struct Identities {
    core: Arc<Core>,
    users: CoreUsers,
    details: Details,
}

impl Identities {
    pub fn new(core: Arc<Core>, users: CoreUsers, details: Details) -> Self {
        Self { core, users, details }
    }

    pub fn core(&self) -> &Arc<Core> {
        &self.core
    }

    /// The application's.
    pub fn of(full: &Full) -> Self {
        Self::new(full.core.clone(), full.people.accounts.users.store.clone(), full.people.accounts.details.clone())
    }

    /// `GitVault.stealth_email_host_name`.
    pub fn stealth_host(&self) -> String {
        stealth_email_host(&self.core.config.web_base)
    }

    /// `User.find_by_email` (author_emails_dependency.rb:16-31, and the
    /// batched `find_by_emails`): `{id}+{login}@<noreply host>` names the
    /// user (not an organization) with that id, `{login}@<noreply host>` the
    /// account with that login, and any other address the user who added it
    /// (verified or not, compared case-insensitively). Bots are not modelled.
    pub fn user_for_email(&self, email: &str) -> Option<u64> {
        let email = email.trim();
        if email.is_empty() {
            return None;
        }
        match parse_stealth_email(email, &self.stealth_host()) {
            Some(StealthRef::Id(id)) => {
                self.core.accounts.by_id(id).filter(|a| a.kind != AccountKind::Organization).map(|a| a.id)
            }
            Some(StealthRef::Login(login)) => self.core.accounts.by_login(&login).map(|a| a.id),
            None => self
                .users
                .all_emails_now()
                .into_iter()
                .find(|e| e.email.eq_ignore_ascii_case(email))
                .map(|e| e.user_id.0)
                .filter(|id| self.core.accounts.by_id(*id).is_some()),
        }
    }

    /// `(git_author_name, git_author_email)` of a user: the profile name
    /// (else the login) and the primary email, or the noreply address when
    /// the primary email is private or missing. `None` for an unknown id.
    pub fn git_author(&self, user: u64) -> Option<(String, String)> {
        let account = self.core.accounts.by_id(user)?;
        let profile = self.details.profile(user);
        let name = git_author_name(profile.as_ref().and_then(|p| p.name.as_deref()), &account.login);
        let email = git_author_email(user, &account.login, &self.users.emails_now(user), &self.stealth_host());
        Some((name, email))
    }
}
