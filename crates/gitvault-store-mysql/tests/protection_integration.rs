//! Integration tests for `MysqlProtectionStore` against a real MySQL 8.
//!
//! Ignored by default. Run with:
//! `GITVAULT_TEST_MYSQL_URL=mysql://user:pass@127.0.0.1:3306/gitvault_test \
//!  cargo test -p gitvault-store-mysql --test protection_integration -- --ignored`
//! Running them without the URL fails, so a skipped run never looks like a pass.
//! The database must be disposable: the tests drop and create the legacy
//! protection tables and `abilities` in one database (both pools point at it).
//! Table names are fixed constants, so the dynamic SQL is wrapped in `AssertSqlSafe`.

use std::collections::HashSet;

use gitvault_core::ids::RepoId;
use gitvault_core::ports::ProtectionStore;
use gitvault_core::protection::{Enforcement, PullRequestRule};
use gitvault_store_mysql::MysqlProtectionStore;
use sqlx::mysql::MySqlPoolOptions;

const PROTECTIONS: &str = include_str!("../schemas/branch_protections/0001_protected_branches.sql");
const ABILITIES: &str = include_str!("../schemas/branch_protections/0002_abilities.sql");
const TABLES: [&str; 6] = [
    "branch_actor_allowances",
    "protected_branches",
    "required_deployments",
    "required_status_checks",
    "review_dismissal_allowances",
    "abilities",
];

fn url() -> String {
    std::env::var("GITVAULT_TEST_MYSQL_URL")
        .expect("GITVAULT_TEST_MYSQL_URL must be set to run the MySQL integration tests")
}

async fn exec(pool: &sqlx::MySqlPool, sql: &str) {
    sqlx::query(sqlx::AssertSqlSafe(sql.to_owned())).execute(pool).await.unwrap_or_else(|e| panic!("{sql}: {e}"));
}

async fn fresh_pool(url: &str) -> sqlx::MySqlPool {
    let pool = MySqlPoolOptions::new().max_connections(4).connect(url).await.expect("connect");
    for table in TABLES {
        exec(&pool, &format!("DROP TABLE IF EXISTS {table}")).await;
    }
    for stmt in [PROTECTIONS, ABILITIES].iter().flat_map(|m| m.split(';')).map(str::trim) {
        // Skip comment-only fragments.
        if stmt.lines().any(|l| !l.trim().is_empty() && !l.trim_start().starts_with("--")) {
            exec(&pool, stmt).await;
        }
    }
    pool
}

fn repo(n: u64) -> RepoId {
    RepoId::new(n).unwrap()
}

#[tokio::test]
#[ignore = "needs MySQL 8: set GITVAULT_TEST_MYSQL_URL and pass --ignored"]
async fn reads_columns_children_and_allowances() {
    let url = url();
    let pool = fresh_pool(&url).await;
    exec(
        &pool,
        "INSERT INTO protected_branches (id, repository_id, name, created_at, updated_at, creator_id, \
         required_status_checks_enforcement_level, pull_request_reviews_enforcement_level, \
         authorized_actors_only, create_protected, lock_branch_enforcement_level, required_deployments_enforcement_level) \
         VALUES (10, 42, 'main', NOW(), NOW(), 1, 2, 1, 1, 1, 1, 2)",
    )
    .await;
    // Defaults only: block force pushes and deletions (level 2).
    exec(&pool, "INSERT INTO protected_branches (id, repository_id, name, created_at, updated_at, creator_id) VALUES (11, 42, 'release/*', NOW(), NOW(), 1)").await;
    // Another repository: must not be returned.
    exec(&pool, "INSERT INTO protected_branches (id, repository_id, name, created_at, updated_at, creator_id) VALUES (12, 43, 'main', NOW(), NOW(), 1)").await;
    exec(&pool, "INSERT INTO required_status_checks (protected_branch_id, context, created_at, updated_at) VALUES (10, 'ci', NOW(), NOW()), (10, 'lint', NOW(), NOW())").await;
    exec(&pool, "INSERT INTO required_deployments (protected_branch_id, environment, created_at, updated_at) VALUES (10, 'prod', NOW(), NOW())").await;
    exec(
        &pool,
        "INSERT INTO branch_actor_allowances (repository_id, protected_branch_id, actor_id, actor_type, policy, created_at, updated_at) VALUES \
         (42, 10, 3, 'User', 0, NOW(), NOW()), (42, 10, 99, 'Team', 0, NOW(), NOW()), (42, 11, 4, 'User', 1, NOW(), NOW())",
    )
    .await;
    exec(
        &pool,
        "INSERT INTO abilities (actor_id, actor_type, action, subject_id, subject_type, priority, created_at, updated_at) VALUES \
         (5, 'User', 1, 10, 'ProtectedBranch', 1, NOW(), NOW()), (6, 'User', 1, 10, 'ProtectedBranch', 0, NOW(), NOW()), \
         (7, 'Team', 1, 10, 'ProtectedBranch', 1, NOW(), NOW())",
    )
    .await;

    let store = MysqlProtectionStore::new(pool.clone(), pool.clone());
    let ps = store.protections(repo(42)).await.expect("protections");

    assert_eq!(ps.len(), 2);
    let main = &ps[0];
    assert_eq!((main.id, main.pattern.as_str()), (10, "main"));
    assert!(main.create_protected);
    assert_eq!(main.required_status_checks, Some((Enforcement::Everyone, vec!["ci".into(), "lint".into()])));
    assert_eq!(main.pull_request, Some(PullRequestRule { enforcement: Enforcement::NonAdmins, allowances: HashSet::from([3]) }));
    assert_eq!(main.required_deployments, Some((Enforcement::Everyone, vec!["prod".into()])));
    assert_eq!(main.lock_branch, Some(Enforcement::NonAdmins));
    assert_eq!(main.authorized_actors, Some(HashSet::from([5])), "only direct User abilities");
    assert_eq!(main.block_force_pushes, Some(HashSet::new()));
    assert!(main.block_deletions);

    let release = &ps[1];
    assert_eq!(release.pattern, "release/*");
    assert_eq!(release.block_force_pushes, Some(HashSet::from([4])));
    assert_eq!(release.pull_request, None);
    assert_eq!(release.authorized_actors, None);
}

#[tokio::test]
#[ignore = "needs MySQL 8: set GITVAULT_TEST_MYSQL_URL and pass --ignored"]
async fn unprotected_repository_is_empty_and_bad_level_errors() {
    let url = url();
    let pool = fresh_pool(&url).await;
    let store = MysqlProtectionStore::new(pool.clone(), pool.clone());
    assert!(store.protections(repo(1)).await.unwrap().is_empty());

    exec(&pool, "INSERT INTO protected_branches (id, repository_id, name, created_at, updated_at, creator_id, lock_branch_enforcement_level) VALUES (1, 1, 'main', NOW(), NOW(), 1, 7)").await;
    assert!(store.protections(repo(1)).await.is_err());
}
