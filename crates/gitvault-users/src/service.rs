//! `UsersService`: validation plus the store, in legacy validation order.
//!
//! Authorization (fundamental 07) is not applied here: callers must check that
//! the principal may act on the account before calling. See the crate gaps.

use gitvault_core::StorageError;

use crate::email::{rules, validate_new_email, EmailId, EmailPolicy, UserEmail};
use crate::error::{EmailError, LoginError, UsersError};
use crate::login::{validate_login, LoginContext, LoginPolicy};
use crate::store::{NewUser, UserStore};
use crate::user::{Timestamp, User, UserId};

pub struct UsersService<S> {
    pub store: S,
    pub login_policy: LoginPolicy,
    pub email_policy: EmailPolicy,
}

impl<S: UserStore + Sync> UsersService<S> {
    pub fn new(store: S, login_policy: LoginPolicy, email_policy: EmailPolicy) -> Self {
        Self { store, login_policy, email_policy }
    }

    /// Validates the login (user.rb:250-262) and inserts the account. A login
    /// taken case-insensitively yields `LoginError::NotUnique`, appended after
    /// the other errors as legacy does (user.rb:262).
    pub async fn create_user(&self, new: NewUser, actor_is_employee: bool, now: Timestamp) -> Result<User, UsersError> {
        let ctx = LoginContext { account_type: new.account_type, enterprise_managed: new.enterprise_managed, actor_is_employee };
        let reserved = self.store.reserved_login(&new.login).await?;
        let mut errors = validate_login(&new.login, &ctx, &self.login_policy, reserved.as_ref(), now);
        if self.store.find_by_login(&new.login).await?.is_some() {
            errors.push(LoginError::NotUnique);
        }
        if !errors.is_empty() {
            return Err(UsersError::Login(errors));
        }
        self.store.create_user(&new).await.map_err(|e| match e {
            StorageError::Conflict { .. } => UsersError::Login(vec![LoginError::NotUnique]),
            other => other.into(),
        })
    }

    async fn user(&self, id: UserId) -> Result<User, UsersError> {
        self.store.get(id).await?.ok_or(UsersError::NotFound)
    }

    /// Adds an unverified, role-less email after the address rules
    /// (user_email.rb:63-83). Rewrite choice, not traced to legacy: if the user
    /// has no primary email yet, the new one gets the primary role.
    /// (`set_initial_primary_email`, user.rb:284, 1795-1800, only caches the
    /// first email; the signup path that assigns the role was not ported.)
    pub async fn add_email(&self, user: UserId, raw: &str) -> Result<UserEmail, UsersError> {
        self.user(user).await?;
        let trimmed = raw.trim();
        let dup = self.store.email_exists(trimmed).await?;
        let (addr, errors) = validate_new_email(raw, dup, &self.email_policy);
        if !errors.is_empty() {
            return Err(UsersError::Email(errors));
        }
        let mut email = UserEmail::new(EmailId(0), user, addr);
        if !self.store.emails(user).await?.iter().any(UserEmail::is_primary) {
            email.roles.insert(crate::email::EmailRole::Primary);
        }
        self.store.add_email(&email).await.map_err(|e| match e {
            StorageError::Conflict { table: "user_emails" } => UsersError::Email(vec![EmailError::Taken]),
            other => other.into(),
        })
    }

    pub async fn set_primary_email(&self, user: UserId, id: EmailId) -> Result<(), UsersError> {
        let mut list = self.store.emails(user).await?;
        rules::set_primary(&mut list, id)?;
        Ok(self.store.replace_emails(user, &list).await?)
    }

    /// Verifies an email (token check not ported) and makes it primary if it
    /// is the user's only verified email (user_email.rb:759-773).
    pub async fn confirm_verification(&self, user: UserId, id: EmailId, now: Timestamp) -> Result<(), UsersError> {
        let mut list = self.store.emails(user).await?;
        rules::confirm_verification(&mut list, id, now)?;
        Ok(self.store.replace_emails(user, &list).await?)
    }

    pub async fn remove_email(&self, user: UserId, id: EmailId) -> Result<(), UsersError> {
        let list = self.store.emails(user).await?;
        rules::check_removal(&list, id)?;
        Ok(self.store.remove_email(user, id).await?)
    }

    pub async fn suspend(&self, user: UserId, reason: &str, hard_flag: bool, now: Timestamp) -> Result<User, UsersError> {
        let mut u = self.user(user).await?;
        u.suspend(reason, hard_flag, now)?;
        self.store.update_user(&u).await?;
        Ok(u)
    }

    pub async fn unsuspend(&self, user: UserId, reason: &str) -> Result<User, UsersError> {
        let mut u = self.user(user).await?;
        u.unsuspend(reason)?;
        self.store.update_user(&u).await?;
        Ok(u)
    }

    /// Sets the spam flag. Legacy side effects (notices, delisting, search
    /// reindex; user.rb:307, 324-326) are not ported.
    pub async fn set_spammy(&self, user: UserId, spammy: bool, reason: Option<String>) -> Result<User, UsersError> {
        let mut u = self.user(user).await?;
        u.spammy = spammy;
        u.spammy_reason = reason;
        self.store.update_user(&u).await?;
        Ok(u)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::email::EmailRole;
    use crate::error::{EmailRuleError, SuspensionError};
    use crate::login::{ReservedLogin, ReservedLoginKind};
    use crate::memory::MemUserStore;
    use crate::user::AccountType;
    use gitvault_core::ErrorKind;

    const NOW: Timestamp = Timestamp(100);

    fn svc() -> UsersService<MemUserStore> {
        UsersService::new(MemUserStore::new(), LoginPolicy::DOTCOM, EmailPolicy::default())
    }

    fn new_user(login: &str) -> NewUser {
        NewUser { login: login.into(), account_type: AccountType::User, enterprise_managed: false }
    }

    #[tokio::test]
    async fn create_and_uniqueness() {
        let s = svc();
        let u = s.create_user(new_user("octocat"), false, NOW).await.unwrap();
        assert_eq!(s.store.find_by_login("OCTOCAT").await.unwrap(), Some(u));
        let err = s.create_user(new_user("OctoCat"), false, NOW).await.unwrap_err();
        assert_eq!(err, UsersError::Login(vec![LoginError::NotUnique]));
        assert_eq!(err.kind(), ErrorKind::Client);
        assert_eq!(err.to_string(), "Login is not available");
    }

    #[tokio::test]
    async fn create_collects_errors() {
        let s = svc();
        s.store.reserve(ReservedLogin { login: "Held".into(), kind: ReservedLoginKind::StaffReserved, expires_at: None });
        let err = s.create_user(new_user("held"), false, NOW).await.unwrap_err();
        assert_eq!(err, UsersError::Login(vec![LoginError::Unavailable { display_login: "held".into() }]));
        let err = s.create_user(new_user("-bad"), false, NOW).await.unwrap_err();
        assert_eq!(err, UsersError::Login(vec![LoginError::InvalidFormat]));
    }

    #[tokio::test]
    async fn email_lifecycle() {
        let s = svc();
        let u = s.create_user(new_user("jane"), false, NOW).await.unwrap();
        let first = s.add_email(u.id, "jane@example.com").await.unwrap();
        assert!(first.is_primary() && !first.is_verified());
        let second = s.add_email(u.id, " jane2@example.com ").await.unwrap();
        assert_eq!(second.email, "jane2@example.com");
        assert!(!second.is_primary());
        assert_eq!(
            s.add_email(u.id, "jane@example.com").await.unwrap_err(),
            UsersError::Email(vec![EmailError::Taken])
        );
        s.confirm_verification(u.id, second.id, NOW).await.unwrap();
        let list = s.store.emails(u.id).await.unwrap();
        let primary: Vec<_> = list.iter().filter(|e| e.roles.contains(&EmailRole::Primary)).collect();
        assert_eq!(primary.len(), 1);
        assert_eq!(primary[0].id, second.id);
        s.remove_email(u.id, first.id).await.unwrap();
        assert_eq!(
            s.remove_email(u.id, second.id).await.unwrap_err(),
            UsersError::EmailRule(EmailRuleError::CannotDeleteLastPrimaryEmail)
        );
        assert_eq!(s.add_email(UserId(99), "x@example.com").await.unwrap_err(), UsersError::NotFound);
    }

    #[tokio::test]
    async fn suspension_and_spam() {
        let s = svc();
        let u = s.create_user(new_user("sus"), false, NOW).await.unwrap();
        assert_eq!(s.suspend(u.id, "", false, NOW).await.unwrap_err(), UsersError::Suspension(SuspensionError::ReasonRequired));
        assert!(s.suspend(u.id, "tos", false, NOW).await.unwrap().is_suspended());
        assert!(s.store.get(u.id).await.unwrap().unwrap().is_suspended());
        assert!(!s.unsuspend(u.id, "ok").await.unwrap().is_suspended());
        let u = s.set_spammy(u.id, true, Some("bulk".into())).await.unwrap();
        assert!(u.spammy);
    }

    #[tokio::test]
    async fn store_rejects_two_primaries() {
        let store = MemUserStore::new();
        let u = store.create_user(&new_user("a")).await.unwrap();
        let mut e = UserEmail::new(EmailId(0), u.id, "a@x.com");
        e.roles.insert(EmailRole::Primary);
        store.add_email(&e).await.unwrap();
        e.email = "b@x.com".into();
        assert_eq!(store.add_email(&e).await.unwrap_err(), StorageError::Conflict { table: "email_roles" });
    }
}
