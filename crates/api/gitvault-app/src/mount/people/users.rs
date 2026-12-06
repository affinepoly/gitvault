//! [`CoreUsers`]: the users domain's `UserStore` over the core accounts.
//!
//! Account rows (id, login, user or organization) are the core
//! `AnyAccounts` that the URL rewrite, the repository endpoints and every
//! other group read, so a user is the same everywhere. What the core row
//! does not carry (suspension and spam flags, staff bits) is kept here per
//! id; emails and reserved logins are a `MemUserStore`, with an index of
//! email ids to their user for the ports that look emails up by id or by
//! address (keys, gists).
//!
//! The core row also owns the account's `created_at` and `updated_at`:
//! [`CoreUsers`] stamps them (the wall clock, as the database's
//! `UTC_TIMESTAMP()` does) when it creates or updates an account.

use std::collections::{BTreeMap, HashMap};
use std::future::Future;
use std::sync::{Arc, Mutex};

use gitvault_users::{
    AccountType, EmailId, MemUserStore, NewUser, ReservedLogin, Timestamp, User, UserEmail, UserId, UserStore,
};
use gitvault_core::StorageError;
use gitvault_repos::model::{Account, AccountKind};
use gitvault_repos::store::AccountLookup;
use gitvault_store_mysql::accounts::MysqlUserStore;

use crate::state::Core;

/// Clones share the same rows.
///
/// On MySQL (`core.users` is set) every call goes to the MySQL users store,
/// whose `users` rows are also what the core accounts read; the in-memory
/// fields below are then unused.
#[derive(Clone)]
pub struct CoreUsers {
    core: Arc<Core>,
    mysql: Option<Arc<MysqlUserStore>>,
    /// The users-domain fields of accounts whose flags were changed.
    flags: Arc<Mutex<HashMap<u64, User>>>,
    /// Emails and reserved logins.
    pub extra: Arc<MemUserStore>,
    /// Email id -> user id, for every stored email.
    email_owners: Arc<Mutex<BTreeMap<EmailId, UserId>>>,
}

fn account_type(kind: AccountKind) -> AccountType {
    match kind {
        AccountKind::User => AccountType::User,
        AccountKind::Organization => AccountType::Organization,
    }
}

impl CoreUsers {
    pub fn new(core: Arc<Core>) -> Self {
        let mysql = core.users.clone();
        Self { core, mysql, flags: Arc::default(), extra: Arc::new(MemUserStore::new()), email_owners: Arc::default() }
    }

    fn user_of(&self, a: Account) -> User {
        let mut base = User::new(UserId(a.id), a.login.clone(), account_type(a.kind));
        base.created_at = a.created_at.map(Timestamp);
        base.updated_at = a.updated_at.map(Timestamp);
        match self.flags.lock().unwrap().get(&a.id) {
            // The core row owns the login, the type and the timestamps.
            Some(f) => User {
                login: a.login,
                account_type: base.account_type,
                created_at: base.created_at,
                updated_at: base.updated_at,
                ..f.clone()
            },
            None => base,
        }
    }

    /// The user (or organization) with this id, synchronously.
    pub fn user_now(&self, id: u64) -> Option<User> {
        if let Some(m) = &self.mysql {
            return now_ready(m.get(UserId(id))).and_then(Result::ok).flatten();
        }
        self.core.accounts.by_id(id).map(|a| self.user_of(a))
    }

    /// Case-insensitive login lookup, synchronously.
    pub fn by_login_now(&self, login: &str) -> Option<User> {
        if let Some(m) = &self.mysql {
            return now_ready(m.find_by_login(login)).and_then(Result::ok).flatten();
        }
        self.core.accounts.by_login(login).map(|a| self.user_of(a))
    }

    /// The user's emails, synchronously.
    pub fn emails_now(&self, user: u64) -> Vec<UserEmail> {
        if let Some(m) = &self.mysql {
            return now_ready(m.emails(UserId(user))).and_then(Result::ok).unwrap_or_default();
        }
        now_ready(self.extra.emails(UserId(user))).and_then(Result::ok).unwrap_or_default()
    }

    /// An email by id, whoever owns it.
    pub fn email_now(&self, id: u64) -> Option<UserEmail> {
        let owner = *self.email_owners.lock().unwrap().get(&EmailId(id))?;
        self.emails_now(owner.0).into_iter().find(|e| e.id == EmailId(id))
    }

    /// Every stored email.
    pub fn all_emails_now(&self) -> Vec<UserEmail> {
        let owners: std::collections::BTreeSet<UserId> = self.email_owners.lock().unwrap().values().copied().collect();
        owners.into_iter().flat_map(|u| self.emails_now(u.0)).collect()
    }

    fn create_now(&self, new: &NewUser) -> Result<User, StorageError> {
        if self.core.accounts.by_login(&new.login).is_some() {
            return Err(StorageError::Conflict { table: "users" });
        }
        let id = (1..).find(|i| self.core.accounts.by_id(*i).is_none()).expect("a free id");
        let now = wall_clock();
        let account = if new.account_type.is_organization() {
            Account::org(id, &new.login)
        } else {
            Account::user(id, &new.login)
        };
        self.core.accounts.insert(account.created(now));
        let mut user = User::new(UserId(id), new.login.clone(), new.account_type);
        user.enterprise_managed = new.enterprise_managed;
        user.created_at = Some(Timestamp(now));
        user.updated_at = Some(Timestamp(now));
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
        account.login = user.login.clone();
        account.updated_at = Some(wall_clock());
        self.core.accounts.insert(account);
        self.flags.lock().unwrap().insert(user.id.0, user.clone());
        Ok(())
    }
}

impl UserStore for CoreUsers {
    async fn get(&self, id: UserId) -> Result<Option<User>, StorageError> {
        match &self.mysql {
            Some(m) => m.get(id).await,
            None => Ok(self.user_now(id.0)),
        }
    }

    async fn find_by_login<'a>(&'a self, login: &'a str) -> Result<Option<User>, StorageError> {
        match &self.mysql {
            Some(m) => m.find_by_login(login).await,
            None => Ok(self.by_login_now(login)),
        }
    }

    async fn create_user<'a>(&'a self, new: &'a NewUser) -> Result<User, StorageError> {
        match &self.mysql {
            Some(m) => m.create_user(new).await,
            None => self.create_now(new),
        }
    }

    async fn update_user<'a>(&'a self, user: &'a User) -> Result<(), StorageError> {
        match &self.mysql {
            Some(m) => m.update_user(user).await,
            None => self.update_now(user),
        }
    }

    async fn reserved_login<'a>(&'a self, login: &'a str) -> Result<Option<ReservedLogin>, StorageError> {
        match &self.mysql {
            Some(m) => m.reserved_login(login).await,
            None => self.extra.reserved_login(login).await,
        }
    }

    async fn emails(&self, user: UserId) -> Result<Vec<UserEmail>, StorageError> {
        match &self.mysql {
            Some(m) => m.emails(user).await,
            None => self.extra.emails(user).await,
        }
    }

    async fn email_exists<'a>(&'a self, email: &'a str) -> Result<bool, StorageError> {
        match &self.mysql {
            Some(m) => m.email_exists(email).await,
            None => self.extra.email_exists(email).await,
        }
    }

    async fn add_email<'a>(&'a self, email: &'a UserEmail) -> Result<UserEmail, StorageError> {
        if let Some(m) = &self.mysql {
            return m.add_email(email).await;
        }
        let r = ready_or_unavailable(self.extra.add_email(email));
        if let Ok(stored) = &r {
            self.email_owners.lock().unwrap().insert(stored.id, stored.user_id);
        }
        r
    }

    async fn replace_emails<'a>(&'a self, user: UserId, emails: &'a [UserEmail]) -> Result<(), StorageError> {
        if let Some(m) = &self.mysql {
            return m.replace_emails(user, emails).await;
        }
        let r = ready_or_unavailable(self.extra.replace_emails(user, emails));
        if r.is_ok() {
            let mut owners = self.email_owners.lock().unwrap();
            owners.retain(|_, u| *u != user);
            owners.extend(emails.iter().map(|e| (e.id, user)));
        }
        r
    }

    async fn remove_email(&self, user: UserId, id: EmailId) -> Result<(), StorageError> {
        if let Some(m) = &self.mysql {
            return m.remove_email(user, id).await;
        }
        let r = ready_or_unavailable(self.extra.remove_email(user, id));
        if r.is_ok() {
            self.email_owners.lock().unwrap().remove(&id);
        }
        r
    }
}

/// Unix seconds.
fn wall_clock() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// [`now_ready`] for a store call; a store that would wait is an error.
fn ready_or_unavailable<T, F: Future<Output = Result<T, StorageError>>>(f: F) -> Result<T, StorageError> {
    now_ready(f).unwrap_or_else(|| Err(StorageError::Other("user store did not answer synchronously".into())))
}

/// A store call from synchronous code (`gitvault_api::stores::wait_now`):
/// in-memory stores answer at once, MySQL stores are waited for. `None`
/// when it cannot be waited for (no multi-threaded runtime).
pub fn now_ready<F: Future>(f: F) -> Option<F::Output> {
    gitvault_api::stores::wait_now(f)
}
