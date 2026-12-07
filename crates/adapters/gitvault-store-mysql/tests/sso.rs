//! Integration tests for `MysqlSsoLogin` against a real MySQL 8.
//!
//! Ignored by default. Run with:
//! `GITVAULT_TEST_MYSQL_URL=mysql://user:pass@127.0.0.1:3306/gitvault_test_sso \
//!  cargo test -p gitvault-store-mysql --test sso -- --ignored --test-threads=1`
//! Running them without the URL fails, so a skipped run never looks like a pass.
//! The database must be disposable: the tests drop and create the SSO
//! tables. Table names are fixed constants, so the dynamic SQL is wrapped in
//! `AssertSqlSafe`.

use std::sync::Arc;

use gitvault_sso::ids::{BusinessId, OrgId, ProviderTarget};
use gitvault_sso::login::{LoginStateStore, PendingSsoRequest, SsoProtocol};
use gitvault_sso::oidc::{OidcProvider, OidcProviderStore};
use gitvault_sso::recovery::{RecoveryCodeStore, RecoveryCodes};
use gitvault_store_mysql::sso::MysqlSsoLogin;
use sqlx::mysql::MySqlPoolOptions;

const SCHEMA: &str = include_str!("../../../../schemas/sso/0001_sso.sql");
const TABLES: [&str; 4] = ["sso_pending_requests", "sso_assertion_replays", "sso_recovery_codes", "business_oidc_providers"];

fn url() -> String {
    std::env::var("GITVAULT_TEST_MYSQL_URL").expect("GITVAULT_TEST_MYSQL_URL must be set to run the MySQL integration tests")
}

async fn store() -> MysqlSsoLogin {
    let pool = MySqlPoolOptions::new().max_connections(8).connect(&url()).await.expect("connect");
    for t in TABLES {
        sqlx::query(sqlx::AssertSqlSafe(format!("DROP TABLE IF EXISTS {t}"))).execute(&pool).await.unwrap();
    }
    let statements = SCHEMA.lines().filter(|l| !l.trim_start().starts_with("--")).collect::<Vec<_>>().join("\n");
    for stmt in statements.split(';').map(str::trim).filter(|s| !s.is_empty()) {
        sqlx::query(sqlx::AssertSqlSafe(stmt.to_owned())).execute(&pool).await.unwrap_or_else(|e| panic!("{stmt}: {e}"));
    }
    MysqlSsoLogin::new(pool)
}

fn request(state: &str) -> PendingSsoRequest {
    PendingSsoRequest {
        protocol: SsoProtocol::Oidc,
        state_hash: state.into(),
        browser_hash: "b".repeat(44),
        request_id: None,
        nonce_hash: Some("n".repeat(44)),
        code_verifier: Some("v".repeat(43)),
        target: ProviderTarget::Business(BusinessId(9)),
        return_to: Some("/x".into()),
        expires_at: 5000,
    }
}

#[tokio::test]
#[ignore]
async fn pending_requests_are_taken_once_even_concurrently() {
    let s = Arc::new(store().await);
    s.put_request(request("s1")).await.unwrap();
    let mut handles = Vec::new();
    for _ in 0..8 {
        let s = s.clone();
        handles.push(tokio::spawn(async move { s.take_request("s1").await.unwrap() }));
    }
    let mut got = Vec::new();
    for h in handles {
        got.extend(h.await.unwrap());
    }
    assert_eq!(got, vec![request("s1")]);
    assert_eq!(s.take_request("s1").await.unwrap(), None);
}

#[tokio::test]
#[ignore]
async fn assertion_ids_are_claimed_once_until_they_expire() {
    let s = store().await;
    assert!(s.claim_assertion("k1", 200, 100).await.unwrap());
    assert!(!s.claim_assertion("k1", 200, 150).await.unwrap());
    assert!(s.claim_assertion("k1", 400, 200).await.unwrap(), "expired keys are swept");
}

#[tokio::test]
#[ignore]
async fn recovery_codes_work_once_and_per_target() {
    let s = Arc::new(store().await);
    let org = ProviderTarget::Org(OrgId(1));
    let (shown, hashes) = RecoveryCodes::generate();
    s.replace_codes(org, hashes).await.unwrap();
    assert_eq!(s.remaining_codes(org).await.unwrap(), 16);
    assert!(!s.redeem_code(ProviderTarget::Org(OrgId(2)), &RecoveryCodes::hash(&shown[0])).await.unwrap());
    let mut handles = Vec::new();
    for _ in 0..8 {
        let (s, h) = (s.clone(), RecoveryCodes::hash(&shown[0]));
        handles.push(tokio::spawn(async move { s.redeem_code(org, &h).await.unwrap() }));
    }
    let mut wins = 0;
    for h in handles {
        wins += usize::from(h.await.unwrap());
    }
    assert_eq!(wins, 1);
    assert_eq!(s.remaining_codes(org).await.unwrap(), 15);
    s.replace_codes(org, Vec::new()).await.unwrap();
    assert_eq!(s.remaining_codes(org).await.unwrap(), 0);
}

#[tokio::test]
#[ignore]
async fn oidc_providers_round_trip() {
    let s = store().await;
    let p = OidcProvider {
        business: BusinessId(3),
        issuer: "https://idp.test".into(),
        client_id: "gitvault".into(),
        client_secret: Some(vec![1, 2, 3]),
        subject_claim: "sub".into(),
        created_at: 10,
        updated_at: 10,
    };
    s.save_oidc_provider(p.clone()).await.unwrap();
    assert_eq!(s.oidc_provider(BusinessId(3)).await.unwrap(), Some(p.clone()));
    let mut q = p.clone();
    q.client_secret = None;
    q.updated_at = 20;
    s.save_oidc_provider(q.clone()).await.unwrap();
    assert_eq!(s.oidc_provider(BusinessId(3)).await.unwrap(), Some(q));
    assert!(s.delete_oidc_provider(BusinessId(3)).await.unwrap());
    assert_eq!(s.oidc_provider(BusinessId(3)).await.unwrap(), None);
}
