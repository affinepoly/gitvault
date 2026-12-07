//! `gitvault-admin secrets reencrypt` over a real MySQL 8: hook config
//! written under an old key, and a plaintext value from before encryption,
//! end up under the newest key and still decode.
//!
//! Ignored by default. Run with `GITVAULT_TEST_MYSQL_URL` set:
//! `cargo test -p gitvault-admin --test secrets_mysql -- --ignored`.
//! The database must be disposable: the webhooks and sign-in tables are
//! recreated.

use gitvault_admin::secrets::{MysqlSecretRows, SecretsCommand};
use gitvault_secrets::{AeadCodec, Keyring, PlaintextReads};
use gitvault_store_mysql::webhooks::ConfigCodec;

#[path = "../../../adapters/gitvault-store-mysql/tests/common/mod.rs"]
mod common;

const WEBHOOKS: &str = include_str!("../../../../schemas/webhooks/0001_baseline.sql");
const SIGNIN: &str = include_str!("../../../../schemas/signin/0001_signin.sql");

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs MySQL 8: set GITVAULT_TEST_MYSQL_URL and pass --ignored"]
async fn reencrypt_moves_hook_config_to_the_newest_key() {
    let pool = common::connect().await;
    common::reset(&pool, &[WEBHOOKS, SIGNIN]).await;
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("keys");
    let mut out = Vec::new();
    SecretsCommand::keygen(&dir, &mut out).unwrap();
    let old = AeadCodec::new(Keyring::load(&dir).unwrap(), PlaintextReads::Refuse);

    // Hook 1: a secret under the first key; hook 2: a plaintext URL.
    let secret = ConfigCodec::encode(&old, 1, "secret", "s3cret").unwrap();
    for (hook, key, value) in [(1u64, "secret", secret), (2, "url", b"https://example.test/h".to_vec())] {
        sqlx::query("INSERT INTO hook_config_attributes (hook_id, `key`, value) VALUES (?, ?, ?)")
            .bind(hook)
            .bind(key)
            .bind(value)
            .execute(&pool)
            .await
            .unwrap();
    }

    SecretsCommand::keygen(&dir, &mut out).unwrap();
    let ring = Keyring::load(&dir).unwrap();
    let new = AeadCodec::new(ring.clone(), PlaintextReads::Refuse);
    let rows = MysqlSecretRows::new(pool.clone());
    let raw = |hook: u64| {
        let pool = pool.clone();
        async move {
            sqlx::query_scalar::<_, Vec<u8>>("SELECT value FROM hook_config_attributes WHERE hook_id = ?")
                .bind(hook)
                .fetch_one(&pool)
                .await
                .unwrap()
        }
    };

    let mut report = Vec::new();
    SecretsCommand::reencrypt(ring.clone(), &rows, true, &mut report).await.unwrap();
    let text = String::from_utf8_lossy(&report).into_owned();
    assert!(text.contains("hook_config_attributes.value: scanned=2") && text.contains("would_rewrite=2"), "{text}");
    assert!(new.is_stale(&raw(1).await), "a dry run writes nothing");

    let mut report = Vec::new();
    SecretsCommand::reencrypt(ring.clone(), &rows, false, &mut report).await.unwrap();
    let text = String::from_utf8_lossy(&report).into_owned();
    assert!(text.contains("rewritten=2") && text.contains("plaintext=1"), "{text}");
    assert!(!text.contains("s3cret") && !text.contains("example.test"), "values are never printed");
    for (hook, key, value) in [(1u64, "secret", "s3cret"), (2, "url", "https://example.test/h")] {
        let stored = raw(hook).await;
        assert!(!new.is_stale(&stored), "hook {hook} is under the newest key");
        assert_eq!(ConfigCodec::decode(&new, hook, key, &stored).unwrap(), value);
    }
    // Bound to its row: the value does not decode as another hook's.
    assert!(ConfigCodec::decode(&new, 2, "secret", &raw(1).await).is_err());

    // A second run finds nothing to do.
    let mut report = Vec::new();
    SecretsCommand::reencrypt(ring, &rows, false, &mut report).await.unwrap();
    let text = String::from_utf8_lossy(&report).into_owned();
    assert!(text.contains("current=2") && text.contains("rewritten=0"), "{text}");
}
