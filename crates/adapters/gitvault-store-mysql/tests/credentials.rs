//! Integration tests for the credential stores against a real MySQL 8.
//!
//! Ignored by default. Run with:
//! `GITVAULT_TEST_MYSQL_URL=mysql://user:pass@127.0.0.1:3306/gitvault_test \
//!  cargo test -p gitvault-store-mysql --test credentials -- --ignored --test-threads=1`
//! Running them without the URL fails, so a skipped run never looks like a pass.
//! The database must be disposable: each test drops and recreates the
//! `usersd`, `permissions` and `credentials` baseline tables in one database
//! (every pool points at it). Table names are fixed constants, so the dynamic
//! SQL is wrapped in `AssertSqlSafe`.
//!
//! These tests have **not been run yet**: no MySQL server was available when they were written.

use std::collections::BTreeMap;

use gitvault_apps::installation::{Installation, InstallationId, RepositorySelection};
use gitvault_apps::integration::IntegrationId;
use gitvault_apps::ports::{AppStore, TokenStore as InstallationTokenStore};
use gitvault_apps::token::{installation_grant, AccessGrant, InstallationToken};
use gitvault_apps::{Account, Level};
use gitvault_auth::token::{
    FineGrantedAccess, RepositorySelection as PatSelection, ACCESS_THROTTLING_SECS,
};
use gitvault_auth::{hash_token, StoredToken, TokenAccess, TokenKind, TokenStore};
use gitvault_core::{RepoId, StorageError};
use gitvault_store_mysql::credentials::auth_tokens::FINE_GRAINED_ID_FLAG;
use gitvault_store_mysql::credentials::{
    CredentialPools, MysqlAppStore, MysqlInstallationTokenStore, MysqlTokenStore,
};
use sqlx::mysql::MySqlPoolOptions;
use sqlx::MySqlPool;

mod common;

const USERSD: &str = include_str!("../../../../schemas/usersd/0001_baseline.sql");
const PERMISSIONS: &str = include_str!("../../../../schemas/permissions/0001_baseline.sql");
const WEBHOOKS: &str = include_str!("../../../../schemas/webhooks/0001_baseline.sql");
const CREDENTIALS: &str = include_str!("../../../../schemas/credentials/0001_baseline.sql");

fn url() -> String {
    std::env::var("GITVAULT_TEST_MYSQL_URL")
        .expect("GITVAULT_TEST_MYSQL_URL must be set to run the MySQL integration tests")
}

async fn exec(pool: &MySqlPool, sql: &str) {
    sqlx::query(sqlx::AssertSqlSafe(sql.to_owned()))
        .execute(pool)
        .await
        .unwrap_or_else(|e| panic!("{sql}: {e}"));
}

async fn fresh_pool() -> MySqlPool {
    let pool = MySqlPoolOptions::new()
        .max_connections(8)
        .connect(&url())
        .await
        .expect("connect");
    common::reset(&pool, &[USERSD, PERMISSIONS, WEBHOOKS, CREDENTIALS]).await;
    pool
}

fn rid(n: u64) -> RepoId {
    RepoId::new(n).unwrap()
}

async fn user(pool: &MySqlPool, id: u64, login: &str, ty: &str) {
    exec(
        pool,
        &format!(
            "INSERT INTO users (id, login, display_login, `type`, created_at, updated_at) \
             VALUES ({id}, '{login}', '{login}', '{ty}', UTC_TIMESTAMP(), UTC_TIMESTAMP())"
        ),
    )
    .await;
}

fn pat(id: u64, raw: &str, now: u64) -> StoredToken {
    StoredToken {
        id,
        actor_id: 2,
        kind: TokenKind::ClassicPat,
        hashed_token: hash_token(raw),
        token_last_eight: raw[raw.len() - 8..].to_owned(),
        access: TokenAccess::Scopes(vec!["repo".into()]),
        expires_at: None,
        accessed_at: None,
        created_at: now - 100,
        app_token_expiration_enabled: false,
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs MySQL 8: set GITVAULT_TEST_MYSQL_URL and pass --ignored"]
async fn classic_pat_insert_find_bump_revoke() {
    let pool = fresh_pool().await;
    let store = MysqlTokenStore::new(
        CredentialPools::single(pool.clone()),
        tokio::runtime::Handle::current(),
    );
    let now = 1_800_000_000;
    let raw = "ghp_aaaaaaaaaaaaaaaaaaaaaaaaaaaaaa000000";
    let t = pat(10, raw, now);
    store.insert(t.clone()).unwrap();
    assert_eq!(
        store.insert(t.clone()),
        Err(gitvault_auth::StoreError::Conflict)
    );

    let found = store.find_by_hash(&t.hashed_token).unwrap().unwrap();
    assert_eq!(found, t);

    store.bump(10, now).unwrap();
    assert_eq!(
        store
            .find_by_hash(&t.hashed_token)
            .unwrap()
            .unwrap()
            .accessed_at,
        Some(now)
    );
    // Within the throttling period: not rewritten.
    store.bump(10, now + 60).unwrap();
    assert_eq!(
        store
            .find_by_hash(&t.hashed_token)
            .unwrap()
            .unwrap()
            .accessed_at,
        Some(now)
    );
    store.bump(10, now + ACCESS_THROTTLING_SECS + 1).unwrap();
    assert_eq!(
        store
            .find_by_hash(&t.hashed_token)
            .unwrap()
            .unwrap()
            .accessed_at,
        Some(now + ACCESS_THROTTLING_SECS + 1)
    );

    assert!(store.revoke_by_hash(&t.hashed_token, now).unwrap());
    let revoked = store.find_by_hash(&t.hashed_token).unwrap().unwrap();
    assert_eq!(revoked.expires_at, Some(now));
    assert!(revoked.expired(now));
    assert!(!store.revoke_by_hash("missing", now).unwrap());
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs MySQL 8: set GITVAULT_TEST_MYSQL_URL and pass --ignored"]
async fn revoke_all_for_actor_revokes_every_live_token_of_the_user() {
    let pool = fresh_pool().await;
    let store = MysqlTokenStore::new(CredentialPools::single(pool.clone()), tokio::runtime::Handle::current());
    let now = 1_800_000_000;
    // Two live classic PATs and an expired one of user 2; one of user 3.
    let a = pat(20, "ghp_aaaaaaaaaaaaaaaaaaaaaaaaaaaaaa000020", now);
    let b = pat(21, "ghp_aaaaaaaaaaaaaaaaaaaaaaaaaaaaaa000021", now);
    let old = StoredToken { expires_at: Some(now - 10), ..pat(22, "ghp_aaaaaaaaaaaaaaaaaaaaaaaaaaaaaa000022", now) };
    let other = StoredToken { actor_id: 3, ..pat(23, "ghp_aaaaaaaaaaaaaaaaaaaaaaaaaaaaaa000023", now) };
    for t in [&a, &b, &old, &other] {
        store.insert(t.clone()).unwrap();
    }
    // An OAuth token of user 2 and a fine-grained one.
    let oauth = hash_token("gho_bbbbbbbbbbbbbbbbbbbbbbbbbbbbbb000024");
    exec(
        &pool,
        &format!(
            "INSERT INTO oauth_accesses (id, user_id, application_id, application_type, created_at, updated_at, hashed_token) \
             VALUES (24, 2, 77, 'OauthApplication', '2024-01-01 00:00:00', UTC_TIMESTAMP(), '{oauth}')"
        ),
    )
    .await;
    exec(
        &pool,
        "INSERT INTO user_programmatic_accesses (id, programmatic_access_bot_id, user_id, name, created_at, updated_at) \
         VALUES (6, 901, 2, 'ci', '2024-01-01 00:00:00', UTC_TIMESTAMP(6))",
    )
    .await;
    let fine = StoredToken {
        id: FINE_GRAINED_ID_FLAG | 6,
        actor_id: 2,
        kind: TokenKind::FineGrained,
        hashed_token: hash_token("gitvault_pat_dddddddddddddddddddddd"),
        token_last_eight: "dddddddd".into(),
        access: TokenAccess::FineGrained(FineGrantedAccess::default()),
        expires_at: Some(1_900_000_000),
        accessed_at: None,
        created_at: 1_704_067_200,
        app_token_expiration_enabled: false,
    };
    store.insert(fine.clone()).unwrap();

    assert_eq!(store.revoke_all_for_actor(2, now).unwrap(), 4);
    for t in [&a, &b] {
        assert_eq!(store.find_by_hash(&t.hashed_token).unwrap().unwrap().expires_at, Some(now));
    }
    assert_eq!(store.find_by_hash(&old.hashed_token).unwrap().unwrap().expires_at, Some(now - 10), "already expired: untouched");
    assert!(store.find_by_hash(&oauth).unwrap().is_none());
    assert!(store.find_by_hash(&fine.hashed_token).unwrap().is_none());
    assert_eq!(store.find_by_hash(&other.hashed_token).unwrap().unwrap().expires_at, None, "another user's token lives");
    assert_eq!(store.revoke_all_for_actor(2, now + 1).unwrap(), 0);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs MySQL 8: set GITVAULT_TEST_MYSQL_URL and pass --ignored"]
async fn oauth_tokens_are_destroyed_on_revoke() {
    let pool = fresh_pool().await;
    let store = MysqlTokenStore::new(
        CredentialPools::single(pool.clone()),
        tokio::runtime::Handle::current(),
    );
    let hashed = hash_token("gho_bbbbbbbbbbbbbbbbbbbbbbbbbbbbbb000000");
    exec(
        &pool,
        &format!(
            "INSERT INTO oauth_accesses (id, user_id, application_id, application_type, created_at, updated_at, hashed_token) \
             VALUES (11, 2, 77, 'OauthApplication', '2024-01-01 00:00:00', UTC_TIMESTAMP(), '{hashed}')"
        ),
    )
    .await;
    let t = store.find_by_hash(&hashed).unwrap().unwrap();
    assert_eq!(t.kind, TokenKind::OAuth);
    assert_eq!(t.scopes().unwrap(), Vec::<String>::new());
    assert!(store.revoke_by_hash(&hashed, 1).unwrap());
    assert!(store.find_by_hash(&hashed).unwrap().is_none());
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs MySQL 8: set GITVAULT_TEST_MYSQL_URL and pass --ignored"]
async fn fine_grained_round_trip_and_revoke() {
    let pool = fresh_pool().await;
    let store = MysqlTokenStore::new(
        CredentialPools::single(pool.clone()),
        tokio::runtime::Handle::current(),
    );
    exec(
        &pool,
        "INSERT INTO user_programmatic_accesses (id, programmatic_access_bot_id, user_id, name, created_at, updated_at) \
         VALUES (5, 900, 2, 'ci', '2024-01-01 00:00:00', UTC_TIMESTAMP(6))",
    )
    .await;
    exec(
        &pool,
        "INSERT INTO organization_programmatic_access_grants (id, organization_id, user_programmatic_access_id, created_at, updated_at) \
         VALUES (8, 30, 5, UTC_TIMESTAMP(6), UTC_TIMESTAMP(6))",
    )
    .await;
    exec(
        &pool,
        "INSERT INTO permissions (actor_id, actor_type, action, subject_id, subject_type, priority, created_at, updated_at) VALUES \
         (8, 'OrganizationProgrammaticAccessGrant', 1, 44, 'Repository/contents', 1, UTC_TIMESTAMP(), UTC_TIMESTAMP())",
    )
    .await;
    let raw = "gitvault_pat_cccccccccccccccccccccc";
    let t = StoredToken {
        id: FINE_GRAINED_ID_FLAG | 5,
        actor_id: 2,
        kind: TokenKind::FineGrained,
        hashed_token: hash_token(raw),
        token_last_eight: "cccccccc".into(),
        access: TokenAccess::FineGrained(FineGrantedAccess::default()),
        expires_at: Some(1_900_000_000),
        accessed_at: None,
        created_at: 1_704_067_200,
        app_token_expiration_enabled: false,
    };
    store.insert(t.clone()).unwrap();
    let found = store.find_by_hash(&t.hashed_token).unwrap().unwrap();
    assert_eq!(found.id, t.id);
    assert_eq!(found.expires_at, Some(1_900_000_000));
    let TokenAccess::FineGrained(access) = &found.access else {
        panic!("not fine-grained")
    };
    let g = &access.grants[0];
    assert_eq!(g.repository_selection, PatSelection::Subset);
    assert_eq!(g.repository_ids, vec![44]);

    store.bump(t.id, 1_800_000_000).unwrap();
    assert_eq!(
        store
            .find_by_hash(&t.hashed_token)
            .unwrap()
            .unwrap()
            .accessed_at,
        Some(1_800_000_000)
    );

    assert!(store.revoke_by_hash(&t.hashed_token, 1).unwrap());
    assert!(store.find_by_hash(&t.hashed_token).unwrap().is_none());
    let left: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM permissions")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(left, 0);
}

async fn seed_app(pool: &MySqlPool) {
    user(pool, 30, "acme", "Organization").await;
    user(pool, 2, "octo", "User").await;
    exec(
        pool,
        "INSERT INTO integrations (id, owner_id, owner_type, bot_id, name, url, created_at, updated_at, slug, `key`, visibility) \
         VALUES (1, 30, 'User', 99, 'App', 'https://example.test', UTC_TIMESTAMP(), UTC_TIMESTAMP(), 'app', 'Iv1.ABC', 0)",
    )
    .await;
    exec(
        pool,
        "INSERT INTO integration_versions (id, number, integration_id, created_at, updated_at) VALUES \
         (100, 1, 1, UTC_TIMESTAMP(), UTC_TIMESTAMP()), (101, 2, 1, UTC_TIMESTAMP(), UTC_TIMESTAMP())",
    )
    .await;
    exec(
        pool,
        "INSERT INTO default_integration_permissions (resource, action, created_at, updated_at, integration_id, integration_version_id) \
         VALUES ('contents', 1, UTC_TIMESTAMP(), UTC_TIMESTAMP(), 1, 101), ('metadata', 0, UTC_TIMESTAMP(), UTC_TIMESTAMP(), 1, 101)",
    )
    .await;
    exec(
        pool,
        "INSERT INTO hook_event_subscriptions (subscriber_id, subscriber_type, name, created_at) \
         VALUES (101, 'IntegrationVersion', 'push', UTC_TIMESTAMP())",
    )
    .await;
    exec(
        pool,
        "INSERT INTO integration_keys (integration_id, creator_id, public_pem, created_at, updated_at) \
         VALUES (1, 2, 'PEM', UTC_TIMESTAMP(), UTC_TIMESTAMP())",
    )
    .await;
}

fn installation(id: u64, target: Account, selection: RepositorySelection) -> Installation {
    let mut perms = BTreeMap::new();
    perms.insert("contents".to_owned(), Level::Write);
    perms.insert("metadata".to_owned(), Level::Read);
    Installation {
        id: InstallationId(id),
        integration_id: IntegrationId(1),
        target,
        repository_selection: selection,
        version_number: 2,
        permissions: perms,
        events: vec!["push".into()],
        integrator_suspended_at: None,
        user_suspended: None,
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs MySQL 8: set GITVAULT_TEST_MYSQL_URL and pass --ignored"]
async fn app_store_reads_and_saves_installations() {
    let pool = fresh_pool().await;
    seed_app(&pool).await;
    let store =
        MysqlAppStore::new(CredentialPools::single(pool.clone())).with_trusted_apps_owner(30);

    let app = store
        .find_integration_by_client_id("iv1.abc")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(app.owner, Account::org(30));
    assert_eq!(app.latest_version, 2);
    assert!(app.gitvault_owned);
    assert_eq!(
        store.public_keys(IntegrationId(1)).await.unwrap(),
        vec!["PEM".to_owned()]
    );
    let v = store
        .get_version(IntegrationId(1), 2)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(v.permissions["contents"], Level::Write);
    assert_eq!(v.events, vec!["push".to_owned()]);

    let inst = installation(
        5,
        Account::org(30),
        RepositorySelection::Selected([rid(7), rid(8)].into()),
    );
    store.save_installation(&inst).await.unwrap();
    assert_eq!(
        store
            .get_installation(InstallationId(5))
            .await
            .unwrap()
            .unwrap(),
        inst
    );

    let mut all = inst.clone();
    all.repository_selection = RepositorySelection::All;
    all.integrator_suspended_at = Some(123);
    store.save_installation(&all).await.unwrap();
    assert_eq!(
        store
            .get_installation(InstallationId(5))
            .await
            .unwrap()
            .unwrap(),
        all
    );

    let clash = installation(6, Account::org(30), RepositorySelection::All);
    assert_eq!(
        store.save_installation(&clash).await,
        Err(StorageError::Conflict {
            table: "integration_installations"
        })
    );
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs MySQL 8: set GITVAULT_TEST_MYSQL_URL and pass --ignored"]
async fn installation_tokens_unscoped_and_scoped() {
    let pool = fresh_pool().await;
    seed_app(&pool).await;
    let apps = MysqlAppStore::new(CredentialPools::single(pool.clone()));
    let inst = installation(
        5,
        Account::org(30),
        RepositorySelection::Selected([rid(7), rid(8)].into()),
    );
    apps.save_installation(&inst).await.unwrap();
    let tokens = MysqlInstallationTokenStore::from_app_store(apps);

    let unscoped = InstallationToken {
        hashed_value: gitvault_apps::token::hash_token("ghs_unscoped"),
        grant: installation_grant(&inst),
        expires_at: 1_900_000_000,
    };
    tokens.insert(&unscoped).await.unwrap();
    assert_eq!(
        tokens
            .find_by_hash(&unscoped.hashed_value)
            .await
            .unwrap()
            .unwrap(),
        unscoped
    );
    assert!(matches!(
        tokens.insert(&unscoped).await,
        Err(StorageError::Conflict { .. })
    ));

    let mut perms = BTreeMap::new();
    perms.insert("contents".to_owned(), Level::Read);
    let scoped = InstallationToken {
        hashed_value: gitvault_apps::token::hash_token("ghs_scoped"),
        grant: AccessGrant {
            installation_id: inst.id,
            target: inst.target,
            permissions: perms,
            repositories: RepositorySelection::Selected([rid(7)].into()),
            scoped: true,
        },
        expires_at: 1_900_000_000,
    };
    tokens.insert(&scoped).await.unwrap();
    assert_eq!(
        tokens
            .find_by_hash(&scoped.hashed_value)
            .await
            .unwrap()
            .unwrap(),
        scoped
    );
    assert!(tokens.find_by_hash("nope").await.unwrap().is_none());
}
