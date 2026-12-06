//! Integration tests for `MysqlUserStore` against a real MySQL 8.
//!
//! Ignored by default. Run with:
//! `GITVAULT_TEST_MYSQL_URL=mysql://user:pass@127.0.0.1:3306/gitvault_test \
//!  cargo test -p gitvault-store-mysql-accounts --test users_integration -- --ignored --test-threads=1`
//! Running them without the URL fails, so a skipped run never looks like a pass.
//! The database must be disposable: each test drops and recreates the legacy
//! `usersd` baseline tables plus `email_roles` and `reserved_logins` in one
//! database (both pools point at it). Table names are fixed constants, so the
//! dynamic SQL is wrapped in `AssertSqlSafe`.
//!
//! These tests have **not been run yet**: no MySQL server was available when they were written.

use std::collections::BTreeSet;
use std::sync::Arc;

use gitvault_core::StorageError;
use gitvault_users::{
    AccountType, EmailId, EmailRole, EmailState, NewUser, ReservedLoginKind, Timestamp, UserEmail, UserId, UserStore,
};
use gitvault_store_mysql_accounts::{MysqlUserStore, UserPools};
use sqlx::mysql::MySqlPoolOptions;
use sqlx::MySqlPool;

const USERSD: &str = include_str!("../../../../schemas/usersd/0001_baseline.sql");
/// Verbatim from legacy db/structure.sql (usersd; not yet in `schemas/usersd`).
const EMAIL_ROLES: &str = "CREATE TABLE `email_roles` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `user_id` bigint unsigned NOT NULL,
  `email_id` bigint unsigned NOT NULL,
  `role` varchar(255) NOT NULL,
  `public` tinyint(1) DEFAULT '1',
  `created_at` datetime NOT NULL,
  `updated_at` datetime NOT NULL,
  PRIMARY KEY (`id`),
  UNIQUE KEY `index_email_roles_on_email_id_and_role` (`email_id`,`role`),
  KEY `index_email_roles_on_user_id_and_role_and_email_id` (`user_id`,`role`,`email_id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb3;";
/// Verbatim from legacy db/ballast-structure.sql (users_ballast; not yet in `schemas/`).
const RESERVED_LOGINS: &str = "CREATE TABLE `reserved_logins` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `login` varchar(40) NOT NULL,
  `created_at` datetime NOT NULL,
  `updated_at` datetime NOT NULL,
  `expires_at` datetime(6) DEFAULT NULL,
  `kind` tinyint NOT NULL DEFAULT '0',
  PRIMARY KEY (`id`),
  UNIQUE KEY `index_reserved_logins_on_login` (`login`),
  KEY `index_reserved_logins_on_kind_and_login` (`kind`,`login`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb3;";

fn url() -> String {
    std::env::var("GITVAULT_TEST_MYSQL_URL")
        .expect("GITVAULT_TEST_MYSQL_URL must be set to run the MySQL integration tests")
}

async fn exec(pool: &MySqlPool, sql: &str) {
    sqlx::query(sqlx::AssertSqlSafe(sql.to_owned())).execute(pool).await.unwrap_or_else(|e| panic!("{sql}: {e}"));
}

fn statements(file: &str) -> Vec<String> {
    let body: String = file.lines().filter(|l| !l.trim_start().starts_with("--")).collect::<Vec<_>>().join("\n");
    body.split(';').map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned).collect()
}

fn table_name(stmt: &str) -> Option<&str> {
    stmt.strip_prefix("CREATE TABLE `")?.split('`').next()
}

async fn fresh() -> (MySqlPool, MysqlUserStore) {
    let pool = MySqlPoolOptions::new().max_connections(16).connect(&url()).await.expect("connect");
    for stmt in [USERSD, EMAIL_ROLES, RESERVED_LOGINS].iter().flat_map(|f| statements(f)) {
        if let Some(t) = table_name(&stmt) {
            exec(&pool, &format!("DROP TABLE IF EXISTS `{t}`")).await;
        }
        exec(&pool, &stmt).await;
    }
    let store = MysqlUserStore::new(UserPools { users: pool.clone(), ballast: pool.clone() });
    (pool, store)
}

fn new_user(login: &str) -> NewUser {
    NewUser { login: login.into(), account_type: AccountType::User, enterprise_managed: false }
}

fn email(user: UserId, addr: &str, roles: &[EmailRole]) -> UserEmail {
    let mut e = UserEmail::new(EmailId(0), user, addr);
    e.roles = roles.iter().copied().collect();
    e
}

#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn users_round_trip_and_case_insensitive_logins() {
    let (_pool, s) = fresh().await;
    let u = s.create_user(&new_user("Octo")).await.unwrap();
    assert_eq!(s.get(u.id).await.unwrap().unwrap(), u);
    assert_eq!(s.find_by_login("oCTO").await.unwrap().unwrap().id, u.id);
    assert_eq!(s.create_user(&new_user("octo")).await, Err(StorageError::Conflict { table: "users" }));

    let bot = s
        .create_user(&NewUser { login: "ci[bot]".into(), account_type: AccountType::Bot, enterprise_managed: false })
        .await
        .unwrap();
    assert_eq!(s.get(bot.id).await.unwrap().unwrap().account_type, AccountType::Bot);

    let mut renamed = bot.clone();
    renamed.login = "OCTO".into();
    assert_eq!(s.update_user(&renamed).await, Err(StorageError::Conflict { table: "users" }));

    let mut v = u.clone();
    v.login = "octocat".into();
    v.suspended_at = Some(Timestamp(1_700_000_000));
    v.spammy = true;
    v.spammy_reason = Some("Not spammy: ok".into());
    s.update_user(&v).await.unwrap();
    assert_eq!(s.get(u.id).await.unwrap().unwrap(), v);
    v.suspended_at = None;
    s.update_user(&v).await.unwrap();
    assert_eq!(s.get(u.id).await.unwrap().unwrap().suspended_at, None);
    assert!(s.find_by_login("Octo").await.unwrap().is_none());
}

#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn concurrent_creates_with_case_variants_yield_one_user() {
    let (_pool, s) = fresh().await;
    let s = Arc::new(s);
    let mut tasks = Vec::new();
    for login in ["race", "RACE", "Race", "rAcE", "racE", "RaCe"] {
        let s = s.clone();
        tasks.push(tokio::spawn(async move { s.create_user(&new_user(login)).await }));
    }
    let mut ok = 0;
    for t in tasks {
        match t.await.unwrap() {
            Ok(_) => ok += 1,
            Err(StorageError::Conflict { .. }) | Err(StorageError::Deadlock) => {}
            Err(e) => panic!("{e:?}"),
        }
    }
    assert_eq!(ok, 1);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn reserved_logins_are_downcased_lookups() {
    let (pool, s) = fresh().await;
    exec(
        &pool,
        "INSERT INTO reserved_logins (login, created_at, updated_at, expires_at, kind) \
         VALUES ('ghost', NOW(), NOW(), '1970-01-01 00:01:40', 1), ('admin', NOW(), NOW(), NULL, 0)",
    )
    .await;
    let r = s.reserved_login("GHOST").await.unwrap().unwrap();
    assert_eq!(r.kind, ReservedLoginKind::Tombstoned);
    assert_eq!(r.expires_at, Some(Timestamp(100)));
    assert_eq!(s.reserved_login("Admin").await.unwrap().unwrap().kind, ReservedLoginKind::StaffReserved);
    assert!(s.reserved_login("nobody").await.unwrap().is_none());
    exec(&pool, "INSERT INTO reserved_logins (login, created_at, updated_at, kind) VALUES ('bad', NOW(), NOW(), 7)").await;
    assert!(matches!(s.reserved_login("bad").await, Err(StorageError::Other(_))));
}

#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn emails_roles_and_uniqueness() {
    let (_pool, s) = fresh().await;
    let a = s.create_user(&new_user("a")).await.unwrap().id;
    let b = s.create_user(&new_user("b")).await.unwrap().id;

    let mut p = email(a, "a@x.io", &[EmailRole::Primary, EmailRole::Backup]);
    p.public = false;
    p.mark_verified(Timestamp(1_600_000_000));
    let p = s.add_email(&p).await.unwrap();
    let other = s.add_email(&email(a, "a2@x.io", &[])).await.unwrap();
    assert!(s.email_exists("a@x.io").await.unwrap());
    assert_eq!(s.add_email(&email(b, "a@x.io", &[])).await, Err(StorageError::Conflict { table: "user_emails" }));
    assert_eq!(
        s.add_email(&email(a, "a3@x.io", &[EmailRole::Primary])).await,
        Err(StorageError::Conflict { table: "email_roles" })
    );

    let stored = s.emails(a).await.unwrap();
    assert_eq!(stored, vec![p.clone(), other.clone()]);
    assert_eq!(stored[0].state, EmailState::Verified);

    // Move the primary role (and the following backup) to `other`.
    let mut moved = stored.clone();
    gitvault_users::email::rules::set_primary(&mut moved, other.id).unwrap();
    s.replace_emails(a, &moved).await.unwrap();
    let after = s.emails(a).await.unwrap();
    assert!(after[1].is_primary() && after[1].is_backup() && !after[0].is_primary());

    let mut bad = after.clone();
    bad[0].roles = BTreeSet::from([EmailRole::Primary]);
    assert_eq!(s.replace_emails(a, &bad).await, Err(StorageError::Conflict { table: "email_roles" }));
    assert_eq!(s.emails(a).await.unwrap(), after, "rejected replace leaves rows untouched");

    s.remove_email(a, p.id).await.unwrap();
    assert_eq!(s.emails(a).await.unwrap().len(), 1);
    assert!(s.remove_email(b, other.id).await.is_err(), "not b's email");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn concurrent_email_writes_keep_invariants() {
    let (_pool, s) = fresh().await;
    let s = Arc::new(s);
    let mut users = Vec::new();
    for i in 0..6 {
        users.push(s.create_user(&new_user(&format!("u{i}"))).await.unwrap().id);
    }
    // Same address from six users: at most one wins.
    let mut tasks = Vec::new();
    for u in users.clone() {
        let s = s.clone();
        tasks.push(tokio::spawn(async move { s.add_email(&email(u, "same@x.io", &[])).await }));
    }
    let mut ok = 0;
    for t in tasks {
        match t.await.unwrap() {
            Ok(_) => ok += 1,
            Err(StorageError::Conflict { .. }) | Err(StorageError::Deadlock) => {}
            Err(e) => panic!("{e:?}"),
        }
    }
    assert!(ok <= 1);
    // Six primaries for one user: at most one wins.
    let u = users[0];
    let mut tasks = Vec::new();
    for i in 0..6 {
        let s = s.clone();
        tasks.push(tokio::spawn(async move {
            s.add_email(&email(u, &format!("p{i}@x.io"), &[EmailRole::Primary, EmailRole::Backup])).await
        }));
    }
    for t in tasks {
        let _ = t.await.unwrap();
    }
    let es = s.emails(u).await.unwrap();
    assert!(es.iter().filter(|e| e.is_primary()).count() <= 1);
    assert!(es.iter().filter(|e| e.is_backup()).count() <= 1);
}
