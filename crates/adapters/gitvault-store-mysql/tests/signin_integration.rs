//! Integration tests for `MysqlSignInStore` against a real MySQL 8.
//!
//! Ignored by default. Run with:
//! `GITVAULT_TEST_MYSQL_URL=mysql://user:pass@127.0.0.1:3306/gitvault_test \
//!  cargo test -p gitvault-store-mysql --test signin_integration -- --ignored --test-threads=1`
//! Running them without the URL fails, so a skipped run never looks like a pass.
//! The database must be disposable: the tests drop and create the sign-in
//! tables. Table names are fixed constants, so the dynamic SQL is wrapped in
//! `AssertSqlSafe`.

use gitvault_signin::limits::Limit;
use gitvault_signin::model::{Passkey, PendingSignIn, ResetToken, TwoFactorRecord, WebSession};
use gitvault_signin::SignInStore;
use gitvault_store_mysql::MysqlSignInStore;
use sqlx::mysql::MySqlPoolOptions;

const SCHEMA: &str = include_str!("../../../../schemas/signin/0001_signin.sql");
const TABLES: [&str; 8] = [
    "user_password_hashes",
    "user_sessions",
    "pending_sign_ins",
    "password_reset_tokens",
    "two_factor_credentials",
    "two_factor_recovery_codes",
    "passkeys",
    "sign_in_counters",
];

fn url() -> String {
    std::env::var("GITVAULT_TEST_MYSQL_URL").expect("GITVAULT_TEST_MYSQL_URL must be set to run the MySQL integration tests")
}

async fn store() -> MysqlSignInStore {
    let pool = MySqlPoolOptions::new().max_connections(8).connect(&url()).await.expect("connect");
    for t in TABLES {
        sqlx::query(sqlx::AssertSqlSafe(format!("DROP TABLE IF EXISTS {t}"))).execute(&pool).await.unwrap();
    }
    let statements = SCHEMA.lines().filter(|l| !l.trim_start().starts_with("--")).collect::<Vec<_>>().join("\n");
    for stmt in statements.split(';').map(str::trim).filter(|s| !s.is_empty()) {
        sqlx::query(sqlx::AssertSqlSafe(stmt.to_owned())).execute(&pool).await.unwrap_or_else(|e| panic!("{stmt}: {e}"));
    }
    MysqlSignInStore::new(pool)
}

fn session(user: u64, key: &str) -> WebSession {
    WebSession {
        id: 0,
        user_id: user,
        hashed_key: key.into(),
        created_at: 100,
        accessed_at: 100,
        expires_at: 1000,
        sudo_until: None,
        revoked_at: None,
        two_factor_verified: true,
        ip: "10.0.0.1".into(),
        last_ip: "10.0.0.1".into(),
        user_agent: "Browser/1.0".into(),
    }
}

#[tokio::test]
#[ignore]
async fn sessions_round_trip_rotate_and_revoke() {
    let s = store().await;
    let a = s.insert_session(session(7, "key-a")).await.unwrap();
    let b = s.insert_session(session(7, "key-b")).await.unwrap();
    assert!(s.insert_session(session(8, "key-a")).await.is_err(), "key hashes are unique");
    assert_eq!(s.session_by_key("key-a").await.unwrap().unwrap(), a);
    s.touch_session(a.id, 150, "10.0.0.2").await.unwrap();
    let t = s.session(a.id).await.unwrap().unwrap();
    assert_eq!((t.accessed_at, t.last_ip.as_str()), (150, "10.0.0.2"));
    assert!(s.rotate_session(a.id, "key-a2", Some(500)).await.unwrap());
    assert!(s.session_by_key("key-a").await.unwrap().is_none());
    assert_eq!(s.session_by_key("key-a2").await.unwrap().unwrap().sudo_until, Some(500));
    assert!(s.rotate_session(a.id, "key-a3", None).await.unwrap());
    assert_eq!(s.session(a.id).await.unwrap().unwrap().sudo_until, Some(500), "None keeps the deadline");
    assert_eq!(s.sessions_for_user(7).await.unwrap().len(), 2);
    assert_eq!(s.revoke_user_sessions(7, Some(a.id), 200).await.unwrap(), 1);
    assert_eq!(s.session(b.id).await.unwrap().unwrap().revoked_at, Some(200));
    assert!(s.revoke_session(a.id, 300).await.unwrap());
    assert!(!s.revoke_session(a.id, 301).await.unwrap(), "already revoked");
    assert!(!s.rotate_session(a.id, "key-a4", None).await.unwrap(), "revoked sessions are not re-keyed");
}

#[tokio::test]
#[ignore]
async fn passwords_pending_and_resets() {
    let s = store().await;
    assert_eq!(s.password_hash(7).await.unwrap(), None);
    s.set_password_hash(7, "$argon2id$v=19$one", 1).await.unwrap();
    s.set_password_hash(7, "$argon2id$v=19$two", 2).await.unwrap();
    assert_eq!(s.password_hash(7).await.unwrap().as_deref(), Some("$argon2id$v=19$two"));

    let p = s
        .insert_pending(PendingSignIn { id: 0, user_id: 7, hashed_handle: "h".into(), created_at: 1, expires_at: 901, failures: 0, return_to: Some("/x".into()) })
        .await
        .unwrap();
    assert_eq!(s.pending_by_handle("h").await.unwrap().unwrap(), p);
    assert_eq!(s.fail_pending(p.id).await.unwrap(), 1);
    assert_eq!(s.fail_pending(p.id).await.unwrap(), 2);
    let (x, y) = tokio::join!(s.take_pending(p.id), s.take_pending(p.id));
    assert!(x.unwrap() ^ y.unwrap(), "exactly one caller takes it");
    assert_eq!(s.fail_pending(p.id).await.unwrap(), 0);

    let r1 = s.replace_reset_token(ResetToken { id: 0, user_id: 7, hashed_token: "r1".into(), created_at: 1, expires_at: 3601 }).await.unwrap();
    let r2 = s.replace_reset_token(ResetToken { id: 0, user_id: 7, hashed_token: "r2".into(), created_at: 2, expires_at: 3602 }).await.unwrap();
    assert!(s.reset_token("r1").await.unwrap().is_none(), "a newer link replaces the older");
    assert_eq!(s.reset_token("r2").await.unwrap().unwrap(), r2);
    assert_eq!(s.reset_two_factor_at(r2.id).await.unwrap(), None);
    s.mark_reset_two_factor(r2.id, 50).await.unwrap();
    assert_eq!(s.reset_two_factor_at(r2.id).await.unwrap(), Some(50));
    assert!(s.take_reset_token(r2.id).await.unwrap());
    assert!(!s.take_reset_token(r2.id).await.unwrap());
    assert!(!s.take_reset_token(r1.id).await.unwrap());
}

#[tokio::test]
#[ignore]
async fn two_factor_steps_and_recovery_codes_are_single_use() {
    let s = store().await;
    assert!(!s.claim_totp_step(7, 10).await.unwrap(), "no credential, no claim");
    s.put_two_factor(TwoFactorRecord { user_id: 7, otp_secret: vec![1, 2, 3], enabled_at: Some(5), last_step: None }).await.unwrap();
    assert!(s.claim_totp_step(7, 10).await.unwrap());
    assert!(!s.claim_totp_step(7, 10).await.unwrap(), "the same step twice");
    assert!(!s.claim_totp_step(7, 9).await.unwrap(), "an older step");
    let (a, b) = tokio::join!(s.claim_totp_step(7, 11), s.claim_totp_step(7, 11));
    assert!(a.unwrap() ^ b.unwrap(), "concurrent claims: exactly one wins");
    assert_eq!(s.two_factor(7).await.unwrap().unwrap().otp_secret, vec![1, 2, 3]);

    s.set_recovery_codes(7, &["c1".into(), "c2".into()]).await.unwrap();
    assert_eq!(s.recovery_codes_left(7).await.unwrap(), 2);
    let (a, b) = tokio::join!(s.consume_recovery_code(7, "c1", 1), s.consume_recovery_code(7, "c1", 1));
    assert!(a.unwrap() ^ b.unwrap());
    assert!(!s.consume_recovery_code(8, "c2", 1).await.unwrap(), "another user's code");
    assert_eq!(s.recovery_codes_left(7).await.unwrap(), 1);
    s.delete_two_factor(7).await.unwrap();
    assert!(s.two_factor(7).await.unwrap().is_none());
    assert_eq!(s.recovery_codes_left(7).await.unwrap(), 0);
}

#[tokio::test]
#[ignore]
async fn counters_and_passkeys() {
    let s = store().await;
    let l = Limit { name: "t", max: 3, window_secs: 100, ban_secs: 500 };
    let hits = futures_join(&s, &l).await;
    assert_eq!(hits, 3, "concurrent hits all count");
    let c = s.counter("k").await.unwrap();
    assert_eq!(c.count, 3);
    assert_eq!(c.banned_until, Some(510));
    assert!(c.refused(&l, 20));
    s.clear_counter("k").await.unwrap();
    assert_eq!(s.counter("k").await.unwrap().count, 0);

    s.insert_passkey(Passkey { id: 0, user_id: 7, nickname: "laptop".into(), credential_id: "cred".into(), created_at: 1 }).await.unwrap();
    assert_eq!(s.passkeys(7).await.unwrap().len(), 1);
    assert_eq!(s.delete_passkeys(7).await.unwrap(), 1);
    assert!(s.passkeys(7).await.unwrap().is_empty());
}

async fn futures_join(s: &MysqlSignInStore, l: &Limit) -> u32 {
    let (a, b, c) = tokio::join!(s.hit("k", l, 10), s.hit("k", l, 10), s.hit("k", l, 10));
    [a.unwrap(), b.unwrap(), c.unwrap()].iter().map(|c| c.count).max().unwrap()
}
