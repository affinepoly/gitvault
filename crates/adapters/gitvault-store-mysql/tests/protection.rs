//! Integration tests for `MysqlProtectionStore` against a real MySQL 8.
//!
//! Ignored by default. Run with:
//! `GITVAULT_TEST_MYSQL_URL=mysql://user:pass@127.0.0.1:3306/gitvault_test \
//!  cargo test -p gitvault-store-mysql --test protection -- --ignored --test-threads=1`
//! Running them without the URL fails, so a skipped run never looks like a pass.
//! The database must be disposable: the tests drop and create the `repositories`
//! and `iam_abilities` tables in one database (both pools point at it).
//! Table names are fixed constants, so the dynamic SQL is wrapped in `AssertSqlSafe`.

use std::collections::HashSet;

use gitvault_core::ids::RepoId;
use gitvault_core::ports::ProtectionStore;
use gitvault_core::protection::{Enforcement, PullRequestRule};
use gitvault_store_mysql::MysqlProtectionStore;

mod common;
use common::exec;

/// The protection tables are in the `repositories` baseline (plus
/// `required_deployments` in 0002); `abilities` is in `iam_abilities`.
const SCHEMAS: [&str; 3] = [
    include_str!("../../../../schemas/repositories/0001_baseline.sql"),
    include_str!("../../../../schemas/repositories/0002_required_deployments.sql"),
    include_str!("../../../../schemas/iam_abilities/0001_baseline.sql"),
];

async fn fresh_pool() -> sqlx::MySqlPool {
    let pool = common::connect().await;
    common::reset(&pool, &SCHEMAS).await;
    pool
}

fn repo(n: u64) -> RepoId {
    RepoId::new(n).unwrap()
}

#[tokio::test]
#[ignore = "needs MySQL 8: set GITVAULT_TEST_MYSQL_URL and pass --ignored"]
async fn reads_columns_children_and_allowances() {
    let pool = fresh_pool().await;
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
    let pool = fresh_pool().await;
    let store = MysqlProtectionStore::new(pool.clone(), pool.clone());
    assert!(store.protections(repo(1)).await.unwrap().is_empty());

    exec(&pool, "INSERT INTO protected_branches (id, repository_id, name, created_at, updated_at, creator_id, lock_branch_enforcement_level) VALUES (1, 1, 'main', NOW(), NOW(), 1, 7)").await;
    assert!(store.protections(repo(1)).await.is_err());
}

#[tokio::test]
#[ignore = "needs MySQL 8: set GITVAULT_TEST_MYSQL_URL and pass --ignored"]
async fn protection_rows_round_trip_and_the_rule_engine_reads_them() {
    use gitvault_store_mysql::protection_rows::{Actors, MysqlProtectionRows, ProtectionRow};
    let pool = fresh_pool().await;
    let rows = MysqlProtectionRows::new(pool.clone());
    let mut row = ProtectionRow {
        repository_id: 42,
        name: "main".into(),
        creator_id: 1,
        required_status_checks_enforcement_level: 2,
        strict_required_status_checks_policy: true,
        status_checks: vec![("ci".into(), None), ("lint".into(), Some(7))],
        pull_request_reviews_enforcement_level: 1,
        required_approving_review_count: 2,
        dismissal_actors: Actors { users: vec![3], teams: vec![9], apps: vec![] },
        pull_request_allowances: Actors { users: vec![4], teams: vec![], apps: vec![5] },
        force_push_allowances: Actors { users: vec![6], ..Actors::default() },
        block_force_pushes_enforcement_level: 2,
        block_deletions_enforcement_level: 2,
        required_deployments_enforcement_level: 2,
        required_deployment_environments: vec!["prod".into()],
        authorized_actors_only: true,
        authorized: Actors { users: vec![8], teams: vec![10], apps: vec![] },
        ..ProtectionRow::default()
    };
    let saved = rows.save(row.clone()).await.unwrap();
    assert!(saved.id > 0 && saved.created_at > 0);
    row.id = saved.id;
    row.created_at = saved.created_at;
    row.updated_at = saved.updated_at;
    assert_eq!(rows.list(42).await.unwrap(), vec![row.clone()]);

    // The push rule engine reads the same rows.
    let core = MysqlProtectionStore::new(pool.clone(), pool.clone()).protections(repo(42)).await.unwrap();
    assert_eq!(core.len(), 1);

    // A second protection with the same name conflicts; an update replaces the children.
    let mut dup = row.clone();
    dup.id = 0;
    assert!(matches!(rows.save(dup).await, Err(gitvault_core::error::StorageError::Conflict { .. })));
    row.status_checks = vec![("build".into(), None)];
    row.authorized = Actors::default();
    row.authorized_actors_only = false;
    let updated = rows.save(row.clone()).await.unwrap();
    row.updated_at = updated.updated_at;
    assert_eq!(rows.list(42).await.unwrap(), vec![row.clone()]);

    assert!(rows.delete(42, row.id).await.unwrap());
    assert!(!rows.delete(42, row.id).await.unwrap());
    assert!(rows.list(42).await.unwrap().is_empty());
    for table in ["required_status_checks", "required_deployments", "review_dismissal_allowances", "branch_actor_allowances"] {
        let n: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT COUNT(*) FROM {table}")))
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(n, 0, "{table}");
    }
}
