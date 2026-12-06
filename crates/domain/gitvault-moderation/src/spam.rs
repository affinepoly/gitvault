//! How spammy accounts are hidden. Spam detection itself (`check_for_spam`,
//! packages/health) is not here; only the visibility policy other APIs apply.

use crate::{Account, AccountId, Settings};

/// Visibility rules for spammy accounts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpamPolicy {
    pub spamminess_check_enabled: bool,
}

impl From<Settings> for SpamPolicy {
    fn from(s: Settings) -> Self {
        Self { spamminess_check_enabled: s.spamminess_check_enabled }
    }
}

/// The viewer as the spam rules see it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Viewer {
    pub id: AccountId,
    pub site_admin: bool,
}

impl SpamPolicy {
    /// `User.filter_spam_for(viewer)` (packages/health/app/models/user/spam_dependency.rb:26-35):
    /// with the check enabled, staff see everyone; others see non-spammy
    /// accounts and themselves.
    pub fn visible_to(&self, account: &Account, viewer: Option<Viewer>) -> bool {
        if !self.spamminess_check_enabled || !account.spammy {
            return true;
        }
        match viewer {
            Some(v) => v.site_admin || v.id == account.id,
            None => false,
        }
    }

    /// `filter_spam_for` over a list, keeping order.
    pub fn filter_for<'a>(&self, accounts: impl IntoIterator<Item = &'a Account>, viewer: Option<Viewer>) -> Vec<&'a Account> {
        accounts.into_iter().filter(|a| self.visible_to(a, viewer)).collect()
    }

    /// `not_spammy` (spam_dependency.rb:25): spammy accounts left out
    /// regardless of viewer or settings. Used by the block lists
    /// (app/api/user_blocking.rb:16,86) and the block checks (:29,98).
    pub fn not_spammy(account: &Account) -> bool {
        !account.spammy
    }

    /// `GET /user/{id}` (app/api/users.rb:239-241): a spammy profile needs
    /// `read_spammy_state` (`user_self_reader` or `site_admin`,
    /// config/access_control/users_access.rb:330-333); otherwise 404.
    pub fn profile_visible(&self, account: &Account, viewer: Option<Viewer>) -> bool {
        self.visible_to(account, viewer)
    }

    /// `spammy_or_blocking(viewer)` (ignore_dependency.rb:22-35): which of
    /// the given accounts to drop for a viewer. `blocks_viewer` says whether
    /// the account blocks the viewer. The viewer is never dropped for being
    /// spammy; staff status is not considered here.
    pub fn spammy_or_blocking(&self, account: &Account, viewer: Option<AccountId>, blocks_viewer: bool) -> bool {
        let spammy = self.spamminess_check_enabled && account.spammy && viewer != Some(account.id);
        spammy || (viewer.is_some() && blocks_viewer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::AccountKind;

    #[test]
    fn visibility() {
        let p = SpamPolicy { spamminess_check_enabled: true };
        let mut s = Account::new(5, "s", AccountKind::User);
        s.spammy = true;
        let other = Viewer { id: AccountId(1), site_admin: false };
        assert!(!p.visible_to(&s, None));
        assert!(!p.visible_to(&s, Some(other)));
        assert!(p.visible_to(&s, Some(Viewer { id: AccountId(5), site_admin: false })));
        assert!(p.visible_to(&s, Some(Viewer { id: AccountId(1), site_admin: true })));
        assert!(SpamPolicy { spamminess_check_enabled: false }.visible_to(&s, None));
        assert!(p.spammy_or_blocking(&s, Some(AccountId(1)), false));
        assert!(!p.spammy_or_blocking(&s, Some(AccountId(5)), false));
    }
}
