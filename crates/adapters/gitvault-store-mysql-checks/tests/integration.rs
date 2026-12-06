//! Integration tests for the checks stores against a real MySQL 8.
//!
//! Ignored by default. Run with:
//! `GITVAULT_TEST_MYSQL_URL=mysql://user:pass@127.0.0.1:3306/gitvault_test \
//!  cargo test -p gitvault-store-mysql-checks --test integration -- --ignored --test-threads=1`
//! Running them without the URL fails, so a skipped run never looks like a pass.
//! The database must be disposable: each test drops and recreates the
//! `repositories_actions_checks` baseline tables plus `deployments` and
//! `deployment_statuses` in one database.
//! Table names are fixed constants, so the dynamic SQL is wrapped in `AssertSqlSafe`.
//!
//! These tests have **not been run yet**: no MySQL server was available when they were written.

use gitvault_checks::check::{CheckOutput, CheckRun, CheckStatus, CheckSuite, Conclusion, SuiteContext};
use gitvault_checks::deployment::{Deployment, DeploymentState, NewDeploymentStatus};
use gitvault_checks::ports::{CheckStore, DeploymentStore, StatusStore};
use gitvault_checks::service::{create_deployment_status, create_status, save_check_run};
use gitvault_checks::status::{CommitState, NewStatus, PerShaLimit, ValidStatus, MAX_PER_SHA_AND_CONTEXT};
use gitvault_core::{Oid, RepoId, StorageError};
use gitvault_store_mysql_checks::{MysqlCheckStore, MysqlDeploymentStore, MysqlStatusStore};
use sqlx::mysql::MySqlPoolOptions;
use sqlx::MySqlPool;

const CHECKS: &str = include_str!("../../../../schemas/repositories_actions_checks/0001_baseline.sql");
/// Verbatim from legacy db/issues-pull-requests-structure.sql; that keyspace is not in `schemas/` yet.
const DEPLOYMENTS: &str = "
CREATE TABLE `deployments` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `description` blob,
  `payload` mediumblob,
  `sha` varchar(64) NOT NULL,
  `repository_id` bigint unsigned NOT NULL,
  `creator_id` bigint unsigned NOT NULL,
  `created_at` datetime DEFAULT NULL,
  `updated_at` datetime DEFAULT NULL,
  `ref` varbinary(1024) DEFAULT NULL,
  `environment` varchar(255) DEFAULT 'production',
  `task` varchar(128) DEFAULT 'deploy',
  `transient_environment` tinyint(1) NOT NULL DEFAULT '0',
  `production_environment` tinyint(1) NOT NULL DEFAULT '0',
  `performed_by_integration_id` bigint unsigned DEFAULT NULL,
  `latest_deployment_status_id` bigint unsigned DEFAULT NULL,
  `latest_environment` varchar(255) DEFAULT NULL,
  `latest_status_state` varchar(25) DEFAULT NULL,
  `check_run_id` bigint DEFAULT NULL,
  `environment_id` bigint unsigned DEFAULT NULL,
  `latest_environment_id` bigint unsigned DEFAULT NULL,
  `tree_oid` varchar(64) DEFAULT NULL,
  PRIMARY KEY (`id`),
  KEY `index_deployments_on_repository_environment_prod_and_transient` (`repository_id`,`environment`,`production_environment`,`transient_environment`),
  KEY `index_deployments_on_repository_latest_env_created_at` (`repository_id`,`latest_environment`,`created_at`),
  KEY `index_deployments_on_sha_repository_latest_env_created_at` (`repository_id`,`sha`,`latest_environment`,`created_at`),
  KEY `index_deployments_on_repository_latest_status_state` (`repository_id`,`latest_environment`,`latest_status_state`),
  KEY `index_deployments_on_check_run_id` (`check_run_id`),
  KEY `index_deployments_on_repo_id_created_and_latest_environment` (`repository_id`,`created_at`,`latest_environment`),
  KEY `index_deployments_on_repository_id_and_tree_oid` (`repository_id`,`tree_oid`),
  KEY `index_deployments_on_repository_id_latest_status_and_created` (`repository_id`,`latest_status_state`,`created_at`),
  KEY `index_deployments_on_repository_id_ref_and_created` (`repository_id`,`ref`,`created_at`),
  KEY `index_deployments_on_repository_id_creator_id_and_created` (`repository_id`,`creator_id`,`created_at`),
  KEY `index_deployments_on_repository_id_environment_and_created` (`repository_id`,`environment`,`created_at`),
  KEY `index_deployments_on_repository_id_latest_status_transient` (`repository_id`,`latest_environment`,`latest_status_state`,`transient_environment`),
  KEY `index_deployments_on_repository_id_environment_and_sha` (`repository_id`,`environment`,`sha`),
  KEY `index_check_run_id_repository_id_created_at` (`check_run_id`,`repository_id`,`created_at`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb3;

CREATE TABLE `deployment_statuses` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `state` varchar(25) NOT NULL DEFAULT 'unknown',
  `description` text,
  `target_url` varbinary(1024) DEFAULT NULL,
  `deployment_id` bigint unsigned NOT NULL,
  `creator_id` bigint unsigned NOT NULL,
  `created_at` datetime DEFAULT NULL,
  `updated_at` datetime DEFAULT NULL,
  `environment_url` text,
  `performed_by_integration_id` bigint unsigned DEFAULT NULL,
  `environment` varchar(255) DEFAULT NULL,
  `environment_id` bigint unsigned DEFAULT NULL,
  `repository_id` bigint unsigned DEFAULT NULL,
  PRIMARY KEY (`id`),
  KEY `index_deployment_statuses_on_deployment_id` (`deployment_id`),
  KEY `index_deployment_statuses_on_deployment_id_and_environment` (`deployment_id`,`environment`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb3;
";

fn url() -> String {
    std::env::var("GITVAULT_TEST_MYSQL_URL")
        .expect("GITVAULT_TEST_MYSQL_URL must be set to run the MySQL integration tests")
}

async fn exec(pool: &MySqlPool, sql: &str) {
    sqlx::query(sqlx::AssertSqlSafe(sql.to_owned())).execute(pool).await.unwrap_or_else(|e| panic!("{sql}: {e}"));
}

/// Statements of a baseline file, comment lines removed before splitting.
fn statements(file: &str) -> Vec<String> {
    let body: String = file.lines().filter(|l| !l.trim_start().starts_with("--")).collect::<Vec<_>>().join("\n");
    body.split(';').map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned).collect()
}

fn table_name(stmt: &str) -> Option<&str> {
    stmt.strip_prefix("CREATE TABLE `")?.split('`').next()
}

async fn fresh_pool() -> MySqlPool {
    let pool = MySqlPoolOptions::new().max_connections(16).connect(&url()).await.expect("connect");
    for stmt in [CHECKS, DEPLOYMENTS].iter().flat_map(|f| statements(f)) {
        if let Some(t) = table_name(&stmt) {
            exec(&pool, &format!("DROP TABLE IF EXISTS `{t}`")).await;
        }
        exec(&pool, &stmt).await;
    }
    pool
}

fn repo() -> RepoId {
    RepoId::new(500).unwrap()
}

fn sha(c: char) -> Oid {
    Oid::new(&c.to_string().repeat(40)).unwrap()
}

fn valid(context: &str, state: CommitState) -> ValidStatus {
    ValidStatus {
        repo: repo(),
        sha: sha('a'),
        context: context.into(),
        state,
        description: Some("d".into()),
        target_url: Some("https://ci/1".into()),
        creator_id: 7,
        integration_id: Some(3),
    }
}

/// Retries a store call on deadlock, as a caller would for a retryable error.
async fn retry<T, F, Fut>(mut f: F) -> Result<T, StorageError>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<T, StorageError>>,
{
    loop {
        match f().await {
            Err(StorageError::Deadlock) => continue,
            other => return other,
        }
    }
}

#[tokio::test]
#[ignore]
async fn status_insert_and_current_for_shas() {
    let pool = fresh_pool().await;
    let store = MysqlStatusStore::new(pool.clone());
    let a = store.insert(&valid("ci", CommitState::Pending), 1_700_000_000).await.unwrap();
    let b = store.insert(&valid("ci", CommitState::Success), 1_700_000_010).await.unwrap();
    let c = store.insert(&valid("lint", CommitState::Failure), 1_700_000_020).await.unwrap();
    assert!(a.id < b.id && b.id < c.id);
    assert_eq!(store.count_per_sha_and_context(repo(), &sha('a'), "ci").await.unwrap(), 2);
    assert_eq!(store.count_per_sha(repo(), &sha('a')).await.unwrap(), 3);
    assert_eq!(store.count_per_sha_and_context(repo(), &sha('a'), "ci\u{1F600}").await.unwrap(), 0);
    let current = store.current_for_shas(repo(), &[sha('a')], None).await.unwrap();
    assert_eq!(current, vec![b.clone(), c.clone()]);
    let only_ci = store.current_for_shas(repo(), &[sha('a')], Some(&["ci".to_owned()])).await.unwrap();
    assert_eq!(only_ci, vec![b]);
    assert!(store.current_for_shas(repo(), &[sha('b')], None).await.unwrap().is_empty());
}

#[tokio::test]
#[ignore]
async fn status_cap_holds_under_concurrency() {
    let pool = fresh_pool().await;
    // Seed MAX - 1 rows for (repo, sha, context).
    exec(
        &pool,
        &format!(
            "INSERT INTO statuses (state, sha, repository_id, creator_id, context, created_at, updated_at) \
             WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < {}) \
             SELECT 'success', '{}', 500, 1, 'ci', NOW(), NOW() FROM n",
            MAX_PER_SHA_AND_CONTEXT - 1,
            "a".repeat(40)
        ),
    )
    .await;
    let store = MysqlStatusStore::new(pool.clone());
    let mut handles = Vec::new();
    for _ in 0..8 {
        let store = store.clone();
        handles.push(tokio::spawn(async move {
            let v = valid("ci", CommitState::Success);
            retry(|| store.insert(&v, 1_700_000_000)).await
        }));
    }
    let mut ok = 0;
    for h in handles {
        match h.await.unwrap() {
            Ok(_) => ok += 1,
            Err(StorageError::Conflict { table: "statuses" }) => {}
            Err(e) => panic!("unexpected {e:?}"),
        }
    }
    assert_eq!(ok, 1, "exactly one insert fits under the cap");
    assert_eq!(store.count_per_sha_and_context(repo(), &sha('a'), "ci").await.unwrap(), MAX_PER_SHA_AND_CONTEXT);

    // The service maps the pre-check to a validation error.
    let err = create_status(
        &store,
        NewStatus {
            repo: repo(),
            sha: "a".repeat(40),
            context: "ci".into(),
            state: "success".into(),
            description: None,
            target_url: None,
            creator_id: 1,
            integration_id: None,
        },
        PerShaLimit::Off,
        1,
    )
    .await;
    assert!(err.is_err());
}

fn suite() -> CheckSuite {
    CheckSuite {
        id: 0,
        repo: repo(),
        head_sha: sha('c'),
        app_id: 15,
        status: CheckStatus::Queued,
        conclusion: None,
        rerequestable: true,
        check_runs_rerunnable: true,
        explicit_completion: false,
        workflow_file_path: None,
        created_at: 1_700_000_000,
        started_at: None,
        completed_at: None,
    }
}

fn run(suite_id: u64, name: &str, status: CheckStatus, conclusion: Option<Conclusion>) -> CheckRun {
    CheckRun {
        id: 0,
        repo: repo(),
        check_suite_id: suite_id,
        name: name.into(),
        display_name: None,
        status,
        conclusion,
        details_url: Some("https://ci/run".into()),
        external_id: None,
        output: CheckOutput { title: Some("t".into()), summary: Some("s".into()), ..CheckOutput::default() },
        created_at: 1_700_000_000,
        started_at: None,
        completed_at: None,
    }
}

#[tokio::test]
#[ignore]
async fn save_run_recomputes_suite_in_one_transaction() {
    let pool = fresh_pool().await;
    let store = MysqlCheckStore::new(pool.clone());
    let s = store.save_suite(&suite()).await.unwrap();
    assert!(s.id > 0);
    assert_eq!(store.suites_for_shas(repo(), &[sha('c')]).await.unwrap(), vec![s.clone()]);

    let r1 = store.save_run(&run(s.id, "build", CheckStatus::InProgress, None)).await.unwrap();
    let after = store.suite(repo(), s.id).await.unwrap().unwrap();
    assert_eq!(after.status, CheckStatus::InProgress);

    let mut done = r1.clone();
    done.status = CheckStatus::Completed;
    done.conclusion = Some(Conclusion::Failure);
    done.completed_at = Some(1_700_000_100);
    store.save_run(&done).await.unwrap();
    let after = store.suite(repo(), s.id).await.unwrap().unwrap();
    assert_eq!(after.status, CheckStatus::Completed);
    assert_eq!(after.conclusion, Some(Conclusion::Failure));
    assert!(after.completed_at.is_some());

    let runs = store.runs_for_suites(repo(), &[s.id]).await.unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].conclusion, Some(Conclusion::Failure));
    assert_eq!(runs[0].output.title.as_deref(), Some("t"));

    // Concurrent run saves on one suite: the final suite reflects all runs.
    let mut handles = Vec::new();
    for i in 0..6 {
        let store = store.clone();
        let r = run(s.id, &format!("job{i}"), CheckStatus::Completed, Some(Conclusion::Success));
        handles.push(tokio::spawn(async move { retry(|| store.save_run(&r)).await }));
    }
    for h in handles {
        h.await.unwrap().unwrap();
    }
    let after = store.suite(repo(), s.id).await.unwrap().unwrap();
    assert_eq!(after.conclusion, Some(Conclusion::Failure), "build still failed");

    // Through the service as well.
    save_check_run(&store, run(s.id, "build", CheckStatus::Completed, Some(Conclusion::Success)), SuiteContext::default(), 1_700_000_200)
        .await
        .unwrap();
    let after = store.suite(repo(), s.id).await.unwrap().unwrap();
    assert_eq!(after.conclusion, Some(Conclusion::Success));
}

fn deployment(env: &str, created_at: u64) -> Deployment {
    Deployment {
        id: 0,
        repo: repo(),
        sha: sha('d'),
        git_ref: Some("main".into()),
        task: "deploy".into(),
        environment: Some(env.into()),
        latest_environment: None,
        transient_environment: false,
        production_environment: false,
        description: None,
        payload: Some("{}".into()),
        creator_id: 7,
        integration_id: None,
        created_at,
        latest_status_state: None,
        latest_deployment_status_id: None,
    }
}

fn new_status(state: &str) -> NewDeploymentStatus {
    NewDeploymentStatus {
        state: state.into(),
        description: None,
        environment: None,
        environment_url: None,
        log_url: Some("https://log".into()),
        creator_id: 7,
        integration_id: None,
        auto_inactive: None,
    }
}

#[tokio::test]
#[ignore]
async fn deployment_status_flow_and_auto_inactive() {
    let pool = fresh_pool().await;
    let store = MysqlDeploymentStore::new(pool.clone());
    let a = store.save_deployment(&deployment("staging", 100)).await.unwrap();
    let b = store.save_deployment(&deployment("staging", 200)).await.unwrap();
    create_deployment_status(&store, repo(), a.id, new_status("success"), 300).await.unwrap();
    create_deployment_status(&store, repo(), b.id, new_status("success"), 400).await.unwrap();

    let a_now = store.deployment(repo(), a.id).await.unwrap().unwrap();
    let b_now = store.deployment(repo(), b.id).await.unwrap().unwrap();
    assert_eq!(a_now.latest_status_state, Some(DeploymentState::Inactive));
    assert_eq!(b_now.latest_status_state, Some(DeploymentState::Success));
    let a_statuses = store.statuses(repo(), a.id).await.unwrap();
    assert_eq!(a_statuses.len(), 2);
    assert_eq!(a_statuses[0].state, DeploymentState::Inactive, "newest first");
    assert_eq!(a_statuses[0].log_url.as_deref(), Some("https://log"));

    let in_env = store.with_latest_in_environment(repo(), Some("staging")).await.unwrap();
    assert_eq!(in_env.iter().map(|(d, _)| d.id).collect::<Vec<_>>(), vec![b.id, a.id]);

    // A stale save cannot roll the latest status back.
    store.save_deployment(&a).await.unwrap();
    let a_now = store.deployment(repo(), a.id).await.unwrap().unwrap();
    assert_eq!(a_now.latest_status_state, Some(DeploymentState::Inactive));
}

#[tokio::test]
#[ignore]
async fn concurrent_successes_leave_exactly_one_active() {
    let pool = fresh_pool().await;
    let store = MysqlDeploymentStore::new(pool.clone());
    let mut ids = Vec::new();
    for i in 0..4 {
        ids.push(store.save_deployment(&deployment("production", 100 + i)).await.unwrap().id);
    }
    let mut handles = Vec::new();
    for id in ids.clone() {
        let store = store.clone();
        handles.push(tokio::spawn(async move {
            loop {
                match create_deployment_status(&store, repo(), id, new_status("success"), 500).await {
                    Err(gitvault_checks::ChecksError::Storage(StorageError::Deadlock)) => continue,
                    other => return other,
                }
            }
        }));
    }
    for h in handles {
        h.await.unwrap().unwrap();
    }
    let mut active = 0;
    for id in ids {
        if store.deployment(repo(), id).await.unwrap().unwrap().latest_status_state == Some(DeploymentState::Success) {
            active += 1;
        }
    }
    assert_eq!(active, 1);
}
