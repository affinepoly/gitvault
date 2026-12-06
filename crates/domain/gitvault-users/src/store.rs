//! The `UserStore` port. Adapters own uniqueness: logins are unique
//! case-insensitively (user.rb:2041-2048, `find_by_login`), email addresses are
//! unique across users (user_email.rb:216-230), and each user has at most one
//! primary and one backup email (email_role.rb:61-78).

use std::future::Future;

use gitvault_core::StorageError;

use crate::email::{EmailId, UserEmail};
use crate::login::ReservedLogin;
use crate::user::{AccountType, User, UserId};

/// A validated account to insert. Build it through `UsersService::create_user`, or
/// run `login::validate_login` first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewUser {
    pub login: String,
    pub account_type: AccountType,
    pub enterprise_managed: bool,
}

pub trait UserStore {
    fn get(&self, id: UserId) -> impl Future<Output = Result<Option<User>, StorageError>> + Send + '_;

    /// Case-insensitive lookup.
    fn find_by_login<'a>(
        &'a self,
        login: &'a str,
    ) -> impl Future<Output = Result<Option<User>, StorageError>> + Send + 'a;

    /// Inserts the user. `StorageError::Conflict { table: "users" }` if the login
    /// is taken (case-insensitively).
    fn create_user<'a>(&'a self, new: &'a NewUser) -> impl Future<Output = Result<User, StorageError>> + Send + 'a;

    /// Overwrites the mutable fields of an existing user (suspension, spam flags,
    /// login). `Conflict` on a login clash.
    fn update_user<'a>(&'a self, user: &'a User) -> impl Future<Output = Result<(), StorageError>> + Send + 'a;

    /// The `reserved_logins` row for `login.downcase`, if any.
    fn reserved_login<'a>(
        &'a self,
        login: &'a str,
    ) -> impl Future<Output = Result<Option<ReservedLogin>, StorageError>> + Send + 'a;

    fn emails(&self, user: UserId) -> impl Future<Output = Result<Vec<UserEmail>, StorageError>> + Send + '_;

    /// Whether any user has this exact address (`UserEmail.duplicate?`).
    fn email_exists<'a>(&'a self, email: &'a str) -> impl Future<Output = Result<bool, StorageError>> + Send + 'a;

    /// Inserts an email for `user`; the store assigns the id (the `id` field of
    /// `email` is ignored). `Conflict { table: "user_emails" }` on a duplicate address.
    fn add_email<'a>(&'a self, email: &'a UserEmail) -> impl Future<Output = Result<UserEmail, StorageError>> + Send + 'a;

    /// Replaces all emails of one user atomically (used for role moves).
    /// `Conflict { table: "email_roles" }` if the result has two primaries or
    /// two backups.
    fn replace_emails<'a>(
        &'a self,
        user: UserId,
        emails: &'a [UserEmail],
    ) -> impl Future<Output = Result<(), StorageError>> + Send + 'a;

    fn remove_email(&self, user: UserId, id: EmailId) -> impl Future<Output = Result<(), StorageError>> + Send + '_;
}
