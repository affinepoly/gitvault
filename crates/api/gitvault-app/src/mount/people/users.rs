//! [`CoreUsers`]: the users domain's `UserStore` over the core accounts.
//!
//! Account rows (id, login, user or organization) are the core
//! `MemAccounts` that the URL rewrite, the repository endpoints and every
//! other group read, so a user is the same everywhere. What the core row
//! does not carry (suspension and spam flags, staff bits) is kept here per
//! id; emails and reserved logins are a `MemUserStore`.

use std::collections::HashMap;
use std::future::{ready, Future};
use std::sync::{Arc, Mutex};

use gitvault_api_accounts::gitvault_users::{
    AccountType, EmailId, MemUserStore, NewUser, ReservedLogin, User, UserEmail, UserId, UserStore,
};
use gitvault_core::StorageError;
use gitvault_repos::model::{Account, AccountKind};
use gitvault_repos::store::AccountLookup;

use crate::state::Core;

/// Clones share the same rows.
#[derive(Clone)]
pub struct CoreUsers {
    core: Arc<Core>,
    /// The users-domain fields of accounts whose flags were changed.
    flags: Arc<Mutex<HashMap<u64, User>>>,
    /// Emails and reserved logins.
    pub extra: Arc<MemUserStore>,
}

fn account_type(kind: AccountKind) -> AccountType {
    match kind {
        AccountKind::User => AccountType::User,
        AccountKind::Organization => AccountType::Organization,
    }
}

impl CoreUsers {
    pub fn new(core: Arc<Core>) -> Self {
        Self { core, flags: Arc::default(), extra: Arc::new(MemUserStore::new()) }
    }

    fn user_of(&self, a: Account) -> User {
        let base = User::new(UserId(a.id), a.login.clone(), account_type(a.kind));
        match self.flags.lock().unwrap().get(&a.id) {
            // The core row owns the login and the type.
            Some(f) => User { login: a.login, account_type: base.account_type, ..f.clone() },
            None => base,
        }
    }

    /// The user (or organization) with this id, synchronously.
    pub fn user_now(&self, id: u64) -> Option<User> {
        self.core.accounts.by_id(id).map(|a| self.user_of(a))
    }

    /// Case-insensitive login lookup, synchronously.
    pub fn by_login_now(&self, login: &str) -> Option<User> {
        self.core.accounts.by_login(login).map(|a| self.user_of(a))
    }

    fn create_now(&self, new: &NewUser) -> Result<User, StorageError> {
        if self.core.accounts.by_login(&new.login).is_some() {
            return Err(StorageError::Conflict { table: "users" });
        }
        let id = (1..).find(|i| self.core.accounts.by_id(*i).is_none()).expect("a free id");
        let account = if new.account_type.is_organization() {
            Account::org(id, &new.login)
        } else {
            Account::user(id, &new.login)
        };
        self.core.accounts.insert(account);
        let mut user = User::new(UserId(id), new.login.clone(), new.account_type);
        user.enterprise_managed = new.enterprise_managed;
        self.flags.lock().unwrap().insert(id, user.clone());
        Ok(user)
    }

    fn update_now(&self, user: &User) -> Result<(), StorageError> {
        let Some(mut account) = self.core.accounts.by_id(user.id.0) else {
            return Err(StorageError::Other(format!("no user {:?}", user.id)));
        };
        if let Some(other) = self.core.accounts.by_login(&user.login) {
            if other.id != user.id.0 {
                return Err(StorageError::Conflict { table: "users" });
            }
        }
        if account.login != user.login {
            account.login = user.login.clone();
            self.core.accounts.insert(account);
        }
        self.flags.lock().unwrap().insert(user.id.0, user.clone());
        Ok(())
    }
}

impl UserStore for CoreUsers {
    fn get(&self, id: UserId) -> impl Future<Output = Result<Option<User>, StorageError>> + Send + '_ {
        ready(Ok(self.user_now(id.0)))
    }

    fn find_by_login<'a>(&'a self, login: &'a str) -> impl Future<Output = Result<Option<User>, StorageError>> + Send + 'a {
        ready(Ok(self.by_login_now(login)))
    }

    fn create_user<'a>(&'a self, new: &'a NewUser) -> impl Future<Output = Result<User, StorageError>> + Send + 'a {
        ready(self.create_now(new))
    }

    fn update_user<'a>(&'a self, user: &'a User) -> impl Future<Output = Result<(), StorageError>> + Send + 'a {
        ready(self.update_now(user))
    }

    fn reserved_login<'a>(
        &'a self,
        login: &'a str,
    ) -> impl Future<Output = Result<Option<ReservedLogin>, StorageError>> + Send + 'a {
        self.extra.reserved_login(login)
    }

    fn emails(&self, user: UserId) -> impl Future<Output = Result<Vec<UserEmail>, StorageError>> + Send + '_ {
        self.extra.emails(user)
    }

    fn email_exists<'a>(&'a self, email: &'a str) -> impl Future<Output = Result<bool, StorageError>> + Send + 'a {
        self.extra.email_exists(email)
    }

    fn add_email<'a>(&'a self, email: &'a UserEmail) -> impl Future<Output = Result<UserEmail, StorageError>> + Send + 'a {
        self.extra.add_email(email)
    }

    fn replace_emails<'a>(
        &'a self,
        user: UserId,
        emails: &'a [UserEmail],
    ) -> impl Future<Output = Result<(), StorageError>> + Send + 'a {
        self.extra.replace_emails(user, emails)
    }

    fn remove_email(&self, user: UserId, id: EmailId) -> impl Future<Output = Result<(), StorageError>> + Send + '_ {
        self.extra.remove_email(user, id)
    }
}

/// Polls an in-memory (always ready) future: the in-memory stores' async
/// ports, called from synchronous ones. A store that would wait reads as
/// `None`.
pub fn now_ready<F: Future>(f: F) -> Option<F::Output> {
    use std::task::{Context, Poll, Waker};
    match std::pin::pin!(f).as_mut().poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(v) => Some(v),
        Poll::Pending => None,
    }
}
