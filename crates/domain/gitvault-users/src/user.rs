//! The `User` account and its type, suspension, and spam flags.

use crate::error::SuspensionError;

/// `users.id`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct UserId(pub u64);

/// Seconds since the Unix epoch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Timestamp(pub i64);

/// The single-table-inheritance `users.type` column. Every account, including
/// organizations and bots, is a row in `users`:
/// - `Organization < User` (`packages/orgs/app/models/organization.rb:13`)
/// - `Bot < User` (`packages/apps/app/models/bot.rb:11`)
/// - `ProgrammaticAccessBot < User` (`packages/programmatic_access/app/models/programmatic_access_bot.rb:4`)
/// - `Mannequin < User` (`packages/import_export/app/models/mannequin.rb:12`)
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AccountType {
    User,
    Organization,
    Bot,
    ProgrammaticAccessBot,
    Mannequin,
}

impl AccountType {
    /// `user.rb:2821-2843`, `organization.rb:522`, `mannequin.rb:138-156`.
    pub fn is_organization(self) -> bool {
        self == Self::Organization
    }

    /// `User#user?` (user.rb:2826) is overridden only by subclasses that are not people.
    pub fn is_user(self) -> bool {
        self == Self::User
    }

    /// `Botable#bot?` (`packages/apps/app/models/botable.rb:112-114`), included by
    /// both `Bot` and `ProgrammaticAccessBot`.
    pub fn is_bot(self) -> bool {
        matches!(self, Self::Bot | Self::ProgrammaticAccessBot)
    }

    pub fn is_mannequin(self) -> bool {
        self == Self::Mannequin
    }

    /// The login suffix that namespaces bot logins (`bot.rb:24`,
    /// `programmatic_access_bot.rb:7`).
    pub fn bot_login_suffix(self) -> Option<&'static str> {
        match self {
            Self::Bot => Some("[bot]"),
            Self::ProgrammaticAccessBot => Some("[api]"),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct User {
    pub id: UserId,
    pub login: String,
    pub account_type: AccountType,
    /// Enterprise managed user (EMU); selects the EMU login format (user.rb:259, 870-885).
    pub enterprise_managed: bool,
    /// `users.suspended_at`; suspended iff present (`suspension_dependency.rb:12-14`).
    pub suspended_at: Option<Timestamp>,
    /// `users.spammy`.
    pub spammy: bool,
    /// `users.spammy_reason`. Drives `hammy?`.
    pub spammy_reason: Option<String>,
    /// Site admin / staff; affects `suspendable?` and visibility.
    pub site_admin: bool,
    pub employee: bool,
    /// `users.created_at`; `None` when the store does not record it.
    pub created_at: Option<Timestamp>,
    /// `users.updated_at`.
    pub updated_at: Option<Timestamp>,
}

impl User {
    pub fn new(id: UserId, login: impl Into<String>, account_type: AccountType) -> Self {
        Self {
            id,
            login: login.into(),
            account_type,
            enterprise_managed: false,
            suspended_at: None,
            spammy: false,
            spammy_reason: None,
            site_admin: false,
            employee: false,
            created_at: None,
            updated_at: None,
        }
    }

    /// `suspension_dependency.rb:12-14`.
    pub fn is_suspended(&self) -> bool {
        self.suspended_at.is_some()
    }

    /// `hammy?`: the account was explicitly cleared of spam
    /// (`packages/health/app/models/spam/markable_as_spammy.rb:53-55`).
    pub fn is_hammy(&self) -> bool {
        self.spammy_reason.as_deref().unwrap_or("").starts_with("Not spammy")
    }

    /// Whether stafftools may offer to suspend this account
    /// (`suspension_dependency.rb:19-25`, user/org branch).
    pub fn is_suspendable(&self) -> bool {
        !self.account_type.is_organization() && !self.site_admin && !self.employee
    }

    /// Checks the preconditions of `suspend` and sets `suspended_at`
    /// (`suspension_dependency.rb:55-65, 84`). Side effects (session revocation,
    /// billing, notifications) are not ported.
    pub fn suspend(&mut self, reason: &str, hard_flag: bool, now: Timestamp) -> Result<(), SuspensionError> {
        if reason.trim().is_empty() {
            return Err(SuspensionError::ReasonRequired);
        }
        if self.is_hammy() && !hard_flag {
            return Err(SuspensionError::Hammy);
        }
        self.suspended_at = Some(now);
        Ok(())
    }

    /// `suspension_dependency.rb:186-197`. The seat-limit check is not ported.
    pub fn unsuspend(&mut self, reason: &str) -> Result<(), SuspensionError> {
        if reason.trim().is_empty() {
            return Err(SuspensionError::UnsuspendReasonRequired);
        }
        self.suspended_at = None;
        Ok(())
    }

    /// `User#hide_from_user?` (user.rb:4118-4144), without the organization
    /// membership exemption (user.rb:4125-4130), which needs the orgs domain.
    /// `viewer` is `None` for anonymous. `suspended_users_visible` is
    /// `GitVault.suspended_users_visible?`.
    pub fn hidden_from(&self, viewer: Option<&User>, suspended_users_visible: bool) -> bool {
        if !(self.spammy || self.is_suspended()) {
            return false;
        }
        if viewer.is_some_and(|v| v.site_admin) {
            return false;
        }
        let is_self = viewer.is_some_and(|v| v.id == self.id);
        if self.spammy && !is_self {
            return true;
        }
        if suspended_users_visible && self.is_suspended() {
            return false;
        }
        if viewer.is_none() {
            return true;
        }
        !is_self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn user() -> User {
        User::new(UserId(1), "octo", AccountType::User)
    }

    #[test]
    fn account_type_predicates() {
        assert!(AccountType::Bot.is_bot());
        assert!(AccountType::ProgrammaticAccessBot.is_bot());
        assert!(!AccountType::Mannequin.is_bot());
        assert!(AccountType::Organization.is_organization());
        assert!(!AccountType::Organization.is_user());
        assert_eq!(AccountType::Bot.bot_login_suffix(), Some("[bot]"));
    }

    #[test]
    fn suspend_requires_reason() {
        let mut u = user();
        assert_eq!(u.suspend("  ", false, Timestamp(5)), Err(SuspensionError::ReasonRequired));
        assert!(!u.is_suspended());
        u.suspend("tos", false, Timestamp(5)).unwrap();
        assert_eq!(u.suspended_at, Some(Timestamp(5)));
        assert_eq!(u.unsuspend(""), Err(SuspensionError::UnsuspendReasonRequired));
        u.unsuspend("appeal").unwrap();
        assert!(!u.is_suspended());
    }

    #[test]
    fn hammy_needs_hard_flag() {
        let mut u = user();
        u.spammy_reason = Some("Not spammy: reviewed".into());
        assert_eq!(u.suspend("x", false, Timestamp(1)), Err(SuspensionError::Hammy));
        u.suspend("x", true, Timestamp(1)).unwrap();
    }

    #[test]
    fn suspendable() {
        let mut u = user();
        assert!(u.is_suspendable());
        u.employee = true;
        assert!(!u.is_suspendable());
        assert!(!User::new(UserId(2), "org", AccountType::Organization).is_suspendable());
    }

    #[test]
    fn visibility() {
        let mut u = user();
        let other = User::new(UserId(2), "other", AccountType::User);
        let mut admin = User::new(UserId(3), "admin", AccountType::User);
        admin.site_admin = true;
        assert!(!u.hidden_from(None, false));
        u.spammy = true;
        assert!(u.hidden_from(None, false));
        assert!(u.hidden_from(Some(&other), false));
        assert!(!u.hidden_from(Some(&u.clone()), false));
        assert!(!u.hidden_from(Some(&admin), false));
        u.spammy = false;
        u.suspended_at = Some(Timestamp(1));
        assert!(!u.hidden_from(Some(&other), true));
        assert!(u.hidden_from(Some(&other), false));
        assert!(u.hidden_from(None, false));
    }
}
