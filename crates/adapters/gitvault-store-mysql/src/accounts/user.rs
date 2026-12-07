//! `gitvault_users::UserStore` over the legacy tables.
//!
//! # Storage mapping
//!
//! | Model | Legacy storage |
//! |---|---|
//! | `User.id`, `.login` | `users.id`, `users.login`; `display_login` is written equal to `login` |
//! | `User.account_type` | `users.type` (STI string, [`legacy::account_type`]) |
//! | `User.enterprise_managed` | `users.business_id != 0` (read only, see gaps) |
//! | `User.suspended_at` | `users.suspended_at` |
//! | `User.spammy`, `.spammy_reason` | `users.spammy`, `users.spammy_reason` |
//! | `User.site_admin` | `users.gh_role = 'staff'` (`has_staff_role?`); `update_user` sets it, and clearing it removes only the staff role |
//! | `User.employee` | not stored in `users` (team membership); always `false` |
//! | `UserEmail` | `user_emails` row; `state` string ([`legacy::email_state`]) |
//! | `UserEmail.roles` | `email_roles` rows (`role` string, [`legacy::email_role`]) |
//! | `UserEmail.public` | `email_roles.public` of the primary role (user_email.rb:155) |
//! | `ReservedLogin` | `reserved_logins` (`users_ballast` keyspace), `kind` tinyint |
//!
//! Timestamps are converted in SQL relative to `'1970-01-01'`, so the session
//! time zone does not matter.
//!
//! # Atomicity
//!
//! * Login uniqueness (create and rename) follows [`crate::accounts::org`]: in one
//!   `usersd` transaction the clashing row is looked up `FOR UPDATE` (the
//!   `utf8mb4_unicode_520_ci` collation of `users.login` makes `=`
//!   case-insensitive and the unique index takes a next-key lock), and
//!   `index_users_on_login` backs it up (duplicate key -> `Conflict`).
//! * Every email write first locks the owner's `users` row `FOR UPDATE`, so
//!   email writes of one user are serialized; the one-primary/one-backup rule
//!   (email_role.rb:61-78) is checked on the full post-write set under that lock.
//! * Address uniqueness across users: `index_user_emails_on_email_and_user_id`
//!   is unique only per user, so the address is looked up `FOR UPDATE`, which
//!   takes a next-key (gap) lock on that index under REPEATABLE READ (the
//!   MySQL default). Two transactions inserting the same new address then
//!   deadlock and one gets `StorageError::Deadlock` (retryable); neither can
//!   commit a duplicate. Under READ COMMITTED this guarantee is lost.
//!   `user_emails.email` uses the table's `utf8mb3_general_ci` collation, so
//!   the comparison is case-insensitive, as legacy `where(email:)` is.
//! * `replace_emails` rewrites the user's `user_emails` and `email_roles` rows
//!   in that same locked transaction.

use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;

use gitvault_core::StorageError;
use gitvault_users::email::rules;
use gitvault_users::{
    EmailId, EmailRole, NewUser, ReservedLogin, Timestamp, User, UserEmail, UserId, UserStore,
};
use sqlx::mysql::MySqlRow;
use sqlx::{MySql, MySqlPool, Row, Transaction};

use crate::accounts::legacy;
use crate::accounts::{bad_data, map_error};

/// One pool per legacy keyspace. Pass the same pool twice if they share a database.
#[derive(Clone)]
pub struct UserPools {
    /// `usersd`: users, user_emails, email_roles.
    pub users: MySqlPool,
    /// `users_ballast`: reserved_logins.
    pub ballast: MySqlPool,
}

#[derive(Clone)]
pub struct MysqlUserStore {
    pools: UserPools,
}

// ---------------------------------------------------------------------------
// Rows and pure mappings
// ---------------------------------------------------------------------------

/// The `users` columns this adapter reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserRow {
    pub id: u64,
    pub login: String,
    pub account_type: String,
    pub business_id: u64,
    pub suspended_at: Option<i64>,
    pub spammy: Option<bool>,
    pub spammy_reason: Option<String>,
    pub gh_role: Option<String>,
    pub created_at: Option<i64>,
    pub updated_at: Option<i64>,
}

/// `users` row -> `User`.
pub fn user_from_row(row: UserRow) -> Result<User, StorageError> {
    let mut u = User::new(UserId(row.id), row.login, legacy::account_type(&row.account_type)?);
    u.enterprise_managed = row.business_id != legacy::NON_ENTERPRISE_MANAGED_BUSINESS_ID;
    u.suspended_at = row.suspended_at.map(Timestamp);
    u.spammy = row.spammy.unwrap_or(false);
    u.spammy_reason = row.spammy_reason;
    u.site_admin = row.gh_role.as_deref() == Some(legacy::GH_ROLE_STAFF);
    u.created_at = row.created_at.map(Timestamp);
    u.updated_at = row.updated_at.map(Timestamp);
    Ok(u)
}

/// The `user_emails` columns this adapter reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EmailRow {
    pub id: u64,
    pub user_id: Option<u64>,
    pub email: Option<String>,
    pub state: Option<String>,
    pub verified_at: Option<i64>,
}

/// An `email_roles` row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoleRow {
    pub email_id: u64,
    pub role: String,
    pub public: Option<i8>,
}

/// Builds the emails of one user from their rows (roles may be in any order).
/// Visibility comes from the primary role; an email without one has no
/// primary role to delegate to and keeps the first role's flag, or the
/// column default (public) if it has no roles.
pub fn emails_from_rows(emails: Vec<EmailRow>, roles: &[RoleRow]) -> Result<Vec<UserEmail>, StorageError> {
    let mut by_email: BTreeMap<u64, Vec<&RoleRow>> = BTreeMap::new();
    for r in roles {
        by_email.entry(r.email_id).or_default().push(r);
    }
    emails
        .into_iter()
        .map(|row| {
            let user = row.user_id.ok_or_else(|| bad_data(format!("user_emails {} has no user_id", row.id)))?;
            let address = row.email.ok_or_else(|| bad_data(format!("user_emails {} has no email", row.id)))?;
            let mut e = UserEmail::new(EmailId(row.id), UserId(user), address);
            e.state = legacy::email_state(row.state.as_deref())?;
            e.verified_at = row.verified_at.map(Timestamp);
            let rows = by_email.get(&row.id).map(Vec::as_slice).unwrap_or(&[]);
            let mut public = None;
            for r in rows {
                let role = legacy::email_role(&r.role)?;
                let p = legacy::email_public(r.public)?;
                if role == EmailRole::Primary || public.is_none() {
                    public = Some(p);
                }
                e.roles.insert(role);
            }
            e.public = public.unwrap_or(true);
            Ok(e)
        })
        .collect()
}

/// The `email_roles` rows for an email: `(role, public)`.
pub fn role_rows(e: &UserEmail) -> Vec<(&'static str, bool)> {
    e.roles.iter().map(|r| (legacy::email_role_value(*r), e.public)).collect()
}

/// Whether the post-write set breaks one-primary/one-backup.
fn check_roles(emails: &[UserEmail]) -> Result<(), StorageError> {
    rules::check_roles(emails).map_err(|_| StorageError::Conflict { table: "email_roles" })
}

/// The validated changes `replace_emails` makes, computed from the locked rows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReplacePlan {
    pub delete: Vec<u64>,
    pub keep: Vec<UserEmail>,
}

/// Checks a `replace_emails` request against the user's current email ids.
/// Every email must belong to `user` and already exist (the port replaces,
/// it does not insert). Missing ones are deleted.
pub fn plan_replace(user: UserId, existing: &[u64], emails: &[UserEmail]) -> Result<ReplacePlan, StorageError> {
    check_roles(emails)?;
    let have: BTreeSet<u64> = existing.iter().copied().collect();
    let mut seen = BTreeSet::new();
    for e in emails {
        if e.user_id != user || !have.contains(&e.id.0) || !seen.insert(e.id.0) {
            return Err(bad_data("replace_emails: foreign, unknown or repeated email"));
        }
    }
    Ok(ReplacePlan {
        delete: existing.iter().copied().filter(|id| !seen.contains(id)).collect(),
        keep: emails.to_vec(),
    })
}

/// `reserved_logins` row -> `ReservedLogin`.
pub fn reserved_from_row(login: String, kind: i8, expires_at: Option<i64>) -> Result<ReservedLogin, StorageError> {
    Ok(ReservedLogin { login, kind: legacy::reserved_login_kind(kind)?, expires_at: expires_at.map(Timestamp) })
}

// ---------------------------------------------------------------------------
// Queries
// ---------------------------------------------------------------------------

fn se(table: &'static str) -> impl Fn(sqlx::Error) -> StorageError {
    move |e| map_error(&e, table)
}

/// Seconds since the epoch for a DATETIME column, independent of the session time zone.
macro_rules! epoch {
    ($col:literal) => {
        concat!("TIMESTAMPDIFF(SECOND, '1970-01-01 00:00:00', ", $col, ")")
    };
}

/// SQL for a DATETIME from epoch seconds (a `?` placeholder).
const FROM_EPOCH: &str = "DATE_ADD('1970-01-01 00:00:00', INTERVAL ? SECOND)";

const USER_COLUMNS: &str = concat!(
    "id, login, type, CAST(business_id AS UNSIGNED) AS business_id, ",
    epoch!("suspended_at"),
    " AS suspended_at, spammy, spammy_reason, gh_role, ",
    epoch!("created_at"),
    " AS created_at, ",
    epoch!("updated_at"),
    " AS updated_at"
);

const EMAIL_COLUMNS: &str =
    concat!("id, user_id, email, state, ", epoch!("verified_at"), " AS verified_at");

fn user_row(r: &MySqlRow) -> Result<UserRow, sqlx::Error> {
    Ok(UserRow {
        id: r.try_get("id")?,
        login: r.try_get("login")?,
        account_type: r.try_get("type")?,
        business_id: r.try_get("business_id")?,
        suspended_at: r.try_get("suspended_at")?,
        spammy: r.try_get("spammy")?,
        spammy_reason: r.try_get("spammy_reason")?,
        gh_role: r.try_get("gh_role")?,
        created_at: r.try_get("created_at")?,
        updated_at: r.try_get("updated_at")?,
    })
}

fn email_row(r: &MySqlRow) -> Result<EmailRow, sqlx::Error> {
    Ok(EmailRow {
        id: r.try_get("id")?,
        user_id: r.try_get("user_id")?,
        email: r.try_get("email")?,
        state: r.try_get("state")?,
        verified_at: r.try_get("verified_at")?,
    })
}

fn role_row(r: &MySqlRow) -> Result<RoleRow, sqlx::Error> {
    Ok(RoleRow { email_id: r.try_get("email_id")?, role: r.try_get("role")?, public: r.try_get("public")? })
}

async fn fetch_user<'e, E: sqlx::Executor<'e, Database = MySql>>(
    ex: E,
    clause: &'static str,
    key: impl sqlx::Encode<'e, MySql> + sqlx::Type<MySql> + Send + 'e,
) -> Result<Option<User>, StorageError> {
    // Built from constants only.
    let sql = format!("SELECT {USER_COLUMNS} FROM users WHERE {clause} LIMIT 1");
    let row = sqlx::query(sqlx::AssertSqlSafe(sql)).bind(key).fetch_optional(ex).await.map_err(se("users"))?;
    row.map(|r| user_row(&r).map_err(se("users")).and_then(user_from_row)).transpose()
}

/// Locks the owner row; every email write starts here.
async fn lock_user(tx: &mut Transaction<'_, MySql>, user: UserId) -> Result<(), StorageError> {
    let found: Option<u64> = sqlx::query_scalar("SELECT id FROM users WHERE id = ? FOR UPDATE")
        .bind(user.0)
        .fetch_optional(&mut **tx)
        .await
        .map_err(se("users"))?;
    found.map(|_| ()).ok_or_else(|| bad_data(format!("no user {user:?}")))
}

/// Loads (and with `lock`, locks) a user's emails and roles.
async fn load_emails(
    conn: &mut sqlx::MySqlConnection,
    user: UserId,
    lock: bool,
) -> Result<Vec<UserEmail>, StorageError> {
    let suffix = if lock { " FOR UPDATE" } else { "" };
    let sql = format!("SELECT {EMAIL_COLUMNS} FROM user_emails WHERE user_id = ? ORDER BY id{suffix}");
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql)).bind(user.0).fetch_all(&mut *conn).await.map_err(se("user_emails"))?;
    let emails = rows.iter().map(email_row).collect::<Result<Vec<_>, _>>().map_err(se("user_emails"))?;
    let sql = format!("SELECT email_id, role, public FROM email_roles WHERE user_id = ? ORDER BY id{suffix}");
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql)).bind(user.0).fetch_all(&mut *conn).await.map_err(se("email_roles"))?;
    let roles = rows.iter().map(role_row).collect::<Result<Vec<_>, _>>().map_err(se("email_roles"))?;
    emails_from_rows(emails, &roles)
}

/// Whether another email row (any user) has `address`, locking the index range.
async fn address_taken(tx: &mut Transaction<'_, MySql>, address: &str, except: Option<u64>) -> Result<bool, StorageError> {
    let ids: Vec<u64> = sqlx::query_scalar("SELECT id FROM user_emails WHERE email = ? FOR UPDATE")
        .bind(address)
        .fetch_all(&mut **tx)
        .await
        .map_err(se("user_emails"))?;
    Ok(ids.iter().any(|id| Some(*id) != except))
}

async fn insert_roles(tx: &mut Transaction<'_, MySql>, e: &UserEmail, id: u64) -> Result<(), StorageError> {
    for (role, public) in role_rows(e) {
        sqlx::query(
            "INSERT INTO email_roles (user_id, email_id, role, public, created_at, updated_at) \
             VALUES (?, ?, ?, ?, UTC_TIMESTAMP(), UTC_TIMESTAMP())",
        )
        .bind(e.user_id.0)
        .bind(id)
        .bind(role)
        .bind(public)
        .execute(&mut **tx)
        .await
        .map_err(se("email_roles"))?;
    }
    Ok(())
}

impl MysqlUserStore {
    pub fn new(pools: UserPools) -> Self {
        Self { pools }
    }

    async fn create_user_impl(&self, new: &NewUser) -> Result<User, StorageError> {
        if new.enterprise_managed {
            // An EMU is a row with a non-zero business_id; NewUser carries no business.
            return Err(bad_data("create_user: enterprise-managed users need a business_id, which NewUser lacks"));
        }
        let mut tx = self.pools.users.begin().await.map_err(se("users"))?;
        let taken: Option<u64> = sqlx::query_scalar("SELECT id FROM users WHERE login = ? LIMIT 1 FOR UPDATE")
            .bind(&new.login)
            .fetch_optional(&mut *tx)
            .await
            .map_err(se("users"))?;
        if taken.is_some() {
            return Err(StorageError::Conflict { table: "users" });
        }
        let res = sqlx::query(
            "INSERT INTO users (login, display_login, type, business_id, created_at, updated_at) \
             VALUES (?, ?, ?, ?, UTC_TIMESTAMP(), UTC_TIMESTAMP())",
        )
        .bind(&new.login)
        .bind(&new.login)
        .bind(legacy::account_type_value(new.account_type))
        .bind(legacy::NON_ENTERPRISE_MANAGED_BUSINESS_ID)
        .execute(&mut *tx)
        .await
        .map_err(se("users"))?;
        let id = res.last_insert_id();
        tx.commit().await.map_err(se("users"))?;
        // Read back so the result carries the stored timestamps, as `get` does.
        fetch_user(&self.pools.users, "id = ?", id)
            .await?
            .ok_or_else(|| bad_data(format!("users row {id} vanished after insert")))
    }

    async fn update_user_impl(&self, user: &User) -> Result<(), StorageError> {
        let mut tx = self.pools.users.begin().await.map_err(se("users"))?;
        let current: Option<(String, String)> =
            sqlx::query_as("SELECT login, type FROM users WHERE id = ? FOR UPDATE")
                .bind(user.id.0)
                .fetch_optional(&mut *tx)
                .await
                .map_err(se("users"))?;
        let (login, ty) = current.ok_or_else(|| bad_data(format!("no user {:?}", user.id)))?;
        if legacy::account_type(&ty)? != user.account_type {
            return Err(bad_data(format!("update_user: account type of {:?} cannot change", user.id)));
        }
        if login != user.login {
            let taken: Option<u64> = sqlx::query_scalar("SELECT id FROM users WHERE login = ? AND id <> ? LIMIT 1 FOR UPDATE")
                .bind(&user.login)
                .bind(user.id.0)
                .fetch_optional(&mut *tx)
                .await
                .map_err(se("users"))?;
            if taken.is_some() {
                return Err(StorageError::Conflict { table: "users" });
            }
        }
        let suspended = format!(
            "UPDATE users SET login = ?, display_login = ?, suspended_at = {}, spammy = ?, spammy_reason = ?, \
             gh_role = CASE WHEN ? THEN 'staff' WHEN gh_role = 'staff' THEN NULL ELSE gh_role END, \
             updated_at = UTC_TIMESTAMP() WHERE id = ?",
            if user.suspended_at.is_some() { FROM_EPOCH } else { "NULL" }
        );
        let mut q = sqlx::query(sqlx::AssertSqlSafe(suspended)).bind(&user.login).bind(&user.login);
        if let Some(t) = user.suspended_at {
            q = q.bind(t.0);
        }
        q.bind(user.spammy)
            .bind(&user.spammy_reason)
            .bind(user.site_admin)
            .bind(user.id.0)
            .execute(&mut *tx)
            .await
            .map_err(se("users"))?;
        tx.commit().await.map_err(se("users"))
    }

    async fn reserved_login_impl(&self, login: &str) -> Result<Option<ReservedLogin>, StorageError> {
        let sql = concat!(
            "SELECT login, kind, ",
            epoch!("expires_at"),
            " AS expires_at FROM reserved_logins WHERE login = ? LIMIT 1"
        );
        let row = sqlx::query(sql)
            .bind(login.to_lowercase())
            .fetch_optional(&self.pools.ballast)
            .await
            .map_err(se("reserved_logins"))?;
        let Some(r) = row else { return Ok(None) };
        let login: String = r.try_get("login").map_err(se("reserved_logins"))?;
        let kind: i8 = r.try_get("kind").map_err(se("reserved_logins"))?;
        let expires: Option<i64> = r.try_get("expires_at").map_err(se("reserved_logins"))?;
        reserved_from_row(login, kind, expires).map(Some)
    }

    async fn emails_impl(&self, user: UserId) -> Result<Vec<UserEmail>, StorageError> {
        let mut conn = self.pools.users.acquire().await.map_err(se("user_emails"))?;
        load_emails(&mut conn, user, false).await
    }

    async fn email_exists_impl(&self, email: &str) -> Result<bool, StorageError> {
        let found: Option<u64> = sqlx::query_scalar("SELECT id FROM user_emails WHERE email = ? LIMIT 1")
            .bind(email)
            .fetch_optional(&self.pools.users)
            .await
            .map_err(se("user_emails"))?;
        Ok(found.is_some())
    }

    async fn add_email_impl(&self, email: &UserEmail) -> Result<UserEmail, StorageError> {
        let mut tx = self.pools.users.begin().await.map_err(se("user_emails"))?;
        lock_user(&mut tx, email.user_id).await?;
        if address_taken(&mut tx, &email.email, None).await? {
            return Err(StorageError::Conflict { table: "user_emails" });
        }
        let mut all = load_emails(&mut tx, email.user_id, true).await?;
        all.push(email.clone());
        check_roles(&all)?;
        let sql = format!(
            "INSERT INTO user_emails (user_id, email, `primary`, state, verified_at, created_at, updated_at) \
             VALUES (?, ?, ?, ?, {}, UTC_TIMESTAMP(), UTC_TIMESTAMP())",
            if email.verified_at.is_some() { FROM_EPOCH } else { "NULL" }
        );
        let mut q = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(email.user_id.0)
            .bind(&email.email)
            .bind(email.is_primary())
            .bind(legacy::email_state_value(email.state));
        if let Some(t) = email.verified_at {
            q = q.bind(t.0);
        }
        let id = q.execute(&mut *tx).await.map_err(se("user_emails"))?.last_insert_id();
        insert_roles(&mut tx, email, id).await?;
        tx.commit().await.map_err(se("user_emails"))?;
        let mut stored = email.clone();
        stored.id = EmailId(id);
        Ok(stored)
    }

    async fn replace_emails_impl(&self, user: UserId, emails: &[UserEmail]) -> Result<(), StorageError> {
        let mut tx = self.pools.users.begin().await.map_err(se("user_emails"))?;
        lock_user(&mut tx, user).await?;
        let existing = load_emails(&mut tx, user, true).await?;
        let ids: Vec<u64> = existing.iter().map(|e| e.id.0).collect();
        let plan = plan_replace(user, &ids, emails)?;
        for id in &plan.delete {
            sqlx::query("DELETE FROM email_roles WHERE email_id = ?")
                .bind(id)
                .execute(&mut *tx)
                .await
                .map_err(se("email_roles"))?;
            sqlx::query("DELETE FROM user_emails WHERE id = ?")
                .bind(id)
                .execute(&mut *tx)
                .await
                .map_err(se("user_emails"))?;
        }
        for e in &plan.keep {
            let old = existing.iter().find(|x| x.id == e.id).map(|x| x.email.as_str());
            if old != Some(e.email.as_str()) && address_taken(&mut tx, &e.email, Some(e.id.0)).await? {
                return Err(StorageError::Conflict { table: "user_emails" });
            }
            let sql = format!(
                "UPDATE user_emails SET email = ?, `primary` = ?, state = ?, verified_at = {}, \
                 updated_at = UTC_TIMESTAMP() WHERE id = ?",
                if e.verified_at.is_some() { FROM_EPOCH } else { "NULL" }
            );
            let mut q = sqlx::query(sqlx::AssertSqlSafe(sql))
                .bind(&e.email)
                .bind(e.is_primary())
                .bind(legacy::email_state_value(e.state));
            if let Some(t) = e.verified_at {
                q = q.bind(t.0);
            }
            q.bind(e.id.0).execute(&mut *tx).await.map_err(se("user_emails"))?;
            sqlx::query("DELETE FROM email_roles WHERE email_id = ?")
                .bind(e.id.0)
                .execute(&mut *tx)
                .await
                .map_err(se("email_roles"))?;
            insert_roles(&mut tx, e, e.id.0).await?;
        }
        tx.commit().await.map_err(se("user_emails"))
    }

    async fn remove_email_impl(&self, user: UserId, id: EmailId) -> Result<(), StorageError> {
        let mut tx = self.pools.users.begin().await.map_err(se("user_emails"))?;
        lock_user(&mut tx, user).await?;
        let owner: Option<Option<u64>> = sqlx::query_scalar("SELECT user_id FROM user_emails WHERE id = ? FOR UPDATE")
            .bind(id.0)
            .fetch_optional(&mut *tx)
            .await
            .map_err(se("user_emails"))?;
        if owner.flatten() != Some(user.0) {
            return Err(bad_data(format!("no email {id:?} for {user:?}")));
        }
        sqlx::query("DELETE FROM email_roles WHERE email_id = ?")
            .bind(id.0)
            .execute(&mut *tx)
            .await
            .map_err(se("email_roles"))?;
        sqlx::query("DELETE FROM user_emails WHERE id = ?")
            .bind(id.0)
            .execute(&mut *tx)
            .await
            .map_err(se("user_emails"))?;
        tx.commit().await.map_err(se("user_emails"))
    }
}

impl UserStore for MysqlUserStore {
    fn get(&self, id: UserId) -> impl Future<Output = Result<Option<User>, StorageError>> + Send + '_ {
        fetch_user(&self.pools.users, "id = ?", id.0)
    }

    fn find_by_login<'a>(&'a self, login: &'a str) -> impl Future<Output = Result<Option<User>, StorageError>> + Send + 'a {
        // `users.login` is utf8mb4_unicode_520_ci: `=` is case-insensitive.
        fetch_user(&self.pools.users, "login = ?", login)
    }

    fn create_user<'a>(&'a self, new: &'a NewUser) -> impl Future<Output = Result<User, StorageError>> + Send + 'a {
        self.create_user_impl(new)
    }

    fn update_user<'a>(&'a self, user: &'a User) -> impl Future<Output = Result<(), StorageError>> + Send + 'a {
        self.update_user_impl(user)
    }

    fn reserved_login<'a>(
        &'a self,
        login: &'a str,
    ) -> impl Future<Output = Result<Option<ReservedLogin>, StorageError>> + Send + 'a {
        self.reserved_login_impl(login)
    }

    fn emails(&self, user: UserId) -> impl Future<Output = Result<Vec<UserEmail>, StorageError>> + Send + '_ {
        self.emails_impl(user)
    }

    fn email_exists<'a>(&'a self, email: &'a str) -> impl Future<Output = Result<bool, StorageError>> + Send + 'a {
        self.email_exists_impl(email)
    }

    fn add_email<'a>(&'a self, email: &'a UserEmail) -> impl Future<Output = Result<UserEmail, StorageError>> + Send + 'a {
        self.add_email_impl(email)
    }

    fn replace_emails<'a>(
        &'a self,
        user: UserId,
        emails: &'a [UserEmail],
    ) -> impl Future<Output = Result<(), StorageError>> + Send + 'a {
        self.replace_emails_impl(user, emails)
    }

    fn remove_email(&self, user: UserId, id: EmailId) -> impl Future<Output = Result<(), StorageError>> + Send + '_ {
        self.remove_email_impl(user, id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gitvault_users::{AccountType, EmailState};

    fn urow() -> UserRow {
        UserRow {
            id: 7,
            login: "Octo".into(),
            account_type: "User".into(),
            business_id: 0,
            suspended_at: None,
            spammy: None,
            spammy_reason: None,
            gh_role: None,
            created_at: None,
            updated_at: None,
        }
    }

    #[test]
    fn user_rows() {
        let u = user_from_row(urow()).unwrap();
        assert_eq!(u, User::new(UserId(7), "Octo", AccountType::User));
        let mut r = urow();
        r.account_type = "Bot".into();
        r.business_id = 3;
        r.suspended_at = Some(100);
        r.spammy = Some(true);
        r.spammy_reason = Some("Not spammy".into());
        r.gh_role = Some("staff".into());
        let u = user_from_row(r).unwrap();
        assert_eq!(u.account_type, AccountType::Bot);
        assert!(u.enterprise_managed && u.spammy && u.site_admin && !u.employee);
        assert_eq!(u.suspended_at, Some(Timestamp(100)));
        let mut r = urow();
        (r.created_at, r.updated_at) = (Some(1_600_000_000), Some(1_700_000_000));
        let u = user_from_row(r).unwrap();
        assert_eq!((u.created_at, u.updated_at), (Some(Timestamp(1_600_000_000)), Some(Timestamp(1_700_000_000))));
        let mut r = urow();
        r.gh_role = Some("biz".into());
        assert!(!user_from_row(r).unwrap().site_admin);
        let mut r = urow();
        r.account_type = "Enterprise".into();
        assert!(user_from_row(r).is_err());
    }

    fn erow(id: u64, state: &str) -> EmailRow {
        EmailRow { id, user_id: Some(7), email: Some(format!("e{id}@x.io")), state: Some(state.into()), verified_at: None }
    }

    fn role(email_id: u64, role: &str, public: Option<i8>) -> RoleRow {
        RoleRow { email_id, role: role.into(), public }
    }

    #[test]
    fn email_rows() {
        let mut v = erow(1, "verified");
        v.verified_at = Some(9);
        let roles = [role(1, "backup", Some(1)), role(1, "primary", Some(0)), role(2, "stealth", Some(1))];
        let es = emails_from_rows(vec![v, erow(2, "unverified"), erow(3, "unverified")], &roles).unwrap();
        assert_eq!(es[0].state, EmailState::Verified);
        assert_eq!(es[0].verified_at, Some(Timestamp(9)));
        assert!(es[0].is_primary() && es[0].is_backup());
        assert!(!es[0].public, "visibility comes from the primary role");
        assert!(es[0].is_private());
        assert!(es[1].is_stealth() && es[1].is_private());
        assert!(es[2].roles.is_empty() && es[2].public);
    }

    #[test]
    fn email_rows_reject_bad_values() {
        assert!(emails_from_rows(vec![erow(1, "pending")], &[]).is_err());
        assert!(emails_from_rows(vec![erow(1, "verified")], &[role(1, "soft_bounce", Some(1))]).is_err());
        assert!(emails_from_rows(vec![erow(1, "verified")], &[role(1, "primary", Some(5))]).is_err());
        let mut r = erow(1, "verified");
        r.user_id = None;
        assert!(emails_from_rows(vec![r], &[]).is_err());
        let mut r = erow(1, "verified");
        r.email = None;
        assert!(emails_from_rows(vec![r], &[]).is_err());
    }

    #[test]
    fn role_rows_round_trip() {
        let mut e = UserEmail::new(EmailId(4), UserId(7), "a@b.io");
        e.roles = [EmailRole::Primary, EmailRole::Backup].into();
        e.public = false;
        assert_eq!(role_rows(&e), vec![("primary", false), ("backup", false)]);
        let rows: Vec<RoleRow> = role_rows(&e).into_iter().map(|(r, p)| role(4, r, Some(p as i8))).collect();
        let back = emails_from_rows(
            vec![EmailRow { id: 4, user_id: Some(7), email: Some("a@b.io".into()), state: Some("unverified".into()), verified_at: None }],
            &rows,
        )
        .unwrap();
        assert_eq!(back, vec![e]);
    }

    fn email(id: u64, user: u64, roles: &[EmailRole]) -> UserEmail {
        let mut e = UserEmail::new(EmailId(id), UserId(user), format!("e{id}@x.io"));
        e.roles = roles.iter().copied().collect();
        e
    }

    #[test]
    fn replace_plans() {
        let p = plan_replace(UserId(7), &[1, 2, 3], &[email(1, 7, &[EmailRole::Primary]), email(3, 7, &[])]).unwrap();
        assert_eq!(p.delete, vec![2]);
        assert_eq!(p.keep.len(), 2);
        let two_primaries = [email(1, 7, &[EmailRole::Primary]), email(2, 7, &[EmailRole::Primary])];
        assert_eq!(plan_replace(UserId(7), &[1, 2], &two_primaries), Err(StorageError::Conflict { table: "email_roles" }));
        let two_backups = [email(1, 7, &[EmailRole::Backup]), email(2, 7, &[EmailRole::Backup])];
        assert_eq!(plan_replace(UserId(7), &[1, 2], &two_backups), Err(StorageError::Conflict { table: "email_roles" }));
        assert!(plan_replace(UserId(7), &[1], &[email(1, 8, &[])]).is_err(), "foreign user");
        assert!(plan_replace(UserId(7), &[1], &[email(9, 7, &[])]).is_err(), "unknown id");
        assert!(plan_replace(UserId(7), &[1], &[email(1, 7, &[]), email(1, 7, &[])]).is_err(), "repeated");
    }

    #[test]
    fn reserved_rows() {
        let r = reserved_from_row("octo".into(), 1, Some(50)).unwrap();
        assert!(r.tombstone_expired(Timestamp(50)));
        assert!(reserved_from_row("octo".into(), 2, None).is_err());
    }
}
