//! In-memory `UserStore` for tests. Thread-safe; enforces the same uniqueness
//! rules a database adapter must.

use std::collections::BTreeMap;
use std::future::{ready, Future};
use std::sync::Mutex;

use gitvault_core::StorageError;

use crate::email::{rules, EmailId, UserEmail};
use crate::login::ReservedLogin;
use crate::store::{NewUser, UserStore};
use crate::user::{User, UserId};

#[derive(Default)]
struct State {
    next_user: u64,
    next_email: u64,
    users: BTreeMap<UserId, User>,
    emails: BTreeMap<EmailId, UserEmail>,
    reserved: BTreeMap<String, ReservedLogin>,
}

#[derive(Default)]
pub struct MemUserStore {
    state: Mutex<State>,
}

impl MemUserStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a `reserved_logins` row (stored downcased).
    pub fn reserve(&self, mut row: ReservedLogin) {
        row.login = row.login.to_lowercase();
        self.state.lock().unwrap().reserved.insert(row.login.clone(), row);
    }

    fn login_taken(state: &State, login: &str, except: Option<UserId>) -> bool {
        state.users.values().any(|u| Some(u.id) != except && u.login.eq_ignore_ascii_case(login))
    }

    fn create_now(&self, new: &NewUser) -> Result<User, StorageError> {
        let mut s = self.state.lock().unwrap();
        if Self::login_taken(&s, &new.login, None) {
            return Err(StorageError::Conflict { table: "users" });
        }
        s.next_user += 1;
        let mut user = User::new(UserId(s.next_user), new.login.clone(), new.account_type);
        user.enterprise_managed = new.enterprise_managed;
        s.users.insert(user.id, user.clone());
        Ok(user)
    }

    fn update_now(&self, user: &User) -> Result<(), StorageError> {
        let mut s = self.state.lock().unwrap();
        if !s.users.contains_key(&user.id) {
            return Err(StorageError::Other(format!("no user {:?}", user.id)));
        }
        if Self::login_taken(&s, &user.login, Some(user.id)) {
            return Err(StorageError::Conflict { table: "users" });
        }
        s.users.insert(user.id, user.clone());
        Ok(())
    }

    fn add_email_now(&self, email: &UserEmail) -> Result<UserEmail, StorageError> {
        let mut s = self.state.lock().unwrap();
        if s.emails.values().any(|e| e.email == email.email) {
            return Err(StorageError::Conflict { table: "user_emails" });
        }
        let mut list: Vec<UserEmail> = s.emails.values().filter(|e| e.user_id == email.user_id).cloned().collect();
        list.push(email.clone());
        rules::check_roles(&list).map_err(|_| StorageError::Conflict { table: "email_roles" })?;
        s.next_email += 1;
        let mut stored = email.clone();
        stored.id = EmailId(s.next_email);
        s.emails.insert(stored.id, stored.clone());
        Ok(stored)
    }

    fn replace_now(&self, user: UserId, emails: &[UserEmail]) -> Result<(), StorageError> {
        let mut s = self.state.lock().unwrap();
        rules::check_roles(emails).map_err(|_| StorageError::Conflict { table: "email_roles" })?;
        let owned_ok = emails.iter().all(|e| e.user_id == user && s.emails.get(&e.id).is_some_and(|x| x.user_id == user));
        if !owned_ok {
            return Err(StorageError::Other("replace_emails: foreign or unknown email".into()));
        }
        s.emails.retain(|_, e| e.user_id != user);
        for e in emails {
            s.emails.insert(e.id, e.clone());
        }
        Ok(())
    }

    fn remove_now(&self, user: UserId, id: EmailId) -> Result<(), StorageError> {
        let mut s = self.state.lock().unwrap();
        match s.emails.get(&id) {
            Some(e) if e.user_id == user => {
                s.emails.remove(&id);
                Ok(())
            }
            _ => Err(StorageError::Other(format!("no email {id:?} for {user:?}"))),
        }
    }
}

impl UserStore for MemUserStore {
    fn get(&self, id: UserId) -> impl Future<Output = Result<Option<User>, StorageError>> + Send + '_ {
        ready(Ok(self.state.lock().unwrap().users.get(&id).cloned()))
    }

    fn find_by_login<'a>(&'a self, login: &'a str) -> impl Future<Output = Result<Option<User>, StorageError>> + Send + 'a {
        let s = self.state.lock().unwrap();
        ready(Ok(s.users.values().find(|u| u.login.eq_ignore_ascii_case(login)).cloned()))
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
        ready(Ok(self.state.lock().unwrap().reserved.get(&login.to_lowercase()).cloned()))
    }

    fn emails(&self, user: UserId) -> impl Future<Output = Result<Vec<UserEmail>, StorageError>> + Send + '_ {
        let s = self.state.lock().unwrap();
        ready(Ok(s.emails.values().filter(|e| e.user_id == user).cloned().collect()))
    }

    fn email_exists<'a>(&'a self, email: &'a str) -> impl Future<Output = Result<bool, StorageError>> + Send + 'a {
        ready(Ok(self.state.lock().unwrap().emails.values().any(|e| e.email == email)))
    }

    fn add_email<'a>(&'a self, email: &'a UserEmail) -> impl Future<Output = Result<UserEmail, StorageError>> + Send + 'a {
        ready(self.add_email_now(email))
    }

    fn replace_emails<'a>(
        &'a self,
        user: UserId,
        emails: &'a [UserEmail],
    ) -> impl Future<Output = Result<(), StorageError>> + Send + 'a {
        ready(self.replace_now(user, emails))
    }

    fn remove_email(&self, user: UserId, id: EmailId) -> impl Future<Output = Result<(), StorageError>> + Send + '_ {
        ready(self.remove_now(user, id))
    }
}
