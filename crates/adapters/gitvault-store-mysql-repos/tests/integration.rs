//! Integration tests for the repository and ruleset adapters against a real MySQL 8.
//!
//! Ignored by default. Run with:
//! `GITVAULT_TEST_MYSQL_URL=mysql://user:pass@127.0.0.1:3306/gitvault_test \
//!  cargo test -p gitvault-store-mysql-repos --test integration -- --ignored --test-threads=1`
//! Running them without the URL fails, so a skipped run never looks like a pass.
//! The database must be disposable: each test drops and recreates the
//! `repositories`, `rulesets`, `usersd` and `iam_abilities` baselines plus
//! `configuration_entries` and `retired_namespaces` in one database (every pool points at it).
//! Table names are fixed constants, so the dynamic SQL is wrapped in `AssertSqlSafe`.
//!
//! These tests have **not been run yet**: no MySQL server was available when they were written.

use gitvault_core::ports::{RepoDirectory, RulesetStore};
use gitvault_core::rulesets::{BypassActorKind, RepoRole, Rule, Source};
use gitvault_core::RepoId;
use gitvault_repos::{AccountKind, AccountLookup, NetworkId, RepoStore, Repository, StoreError, Visibility};
use gitvault_store_mysql_repos::{MysqlAccounts, MysqlRepoStore, MysqlRulesetStore, Pools};
use sqlx::mysql::MySqlPoolOptions;
use sqlx::MySqlPool;

const REPOSITORIES: &str = include_str!("../../../../schemas/repositories/0001_baseline.sql");
const RULESETS: &str = include_str!("../../../../schemas/rulesets/0001_baseline.sql");
const USERSD: &str = include_str!("../../../../schemas/usersd/0001_baseline.sql");
const IAM_ABILITIES: &str = include_str!("../../../../schemas/iam_abilities/0001_baseline.sql");
/// Verbatim from legacy db/configurations-structure.sql; that keyspace is not in `schemas/` yet.
const CONFIGURATIONS: &str = "CREATE TABLE `configuration_entries` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `target_id` bigint unsigned NOT NULL,
  `target_type` varchar(30) NOT NULL,
  `updater_id` bigint unsigned NOT NULL,
  `name` varchar(80) NOT NULL,
  `value` varchar(255) NOT NULL,
  `final` tinyint(1) NOT NULL DEFAULT '0',
  `created_at` datetime NOT NULL,
  `updated_at` datetime NOT NULL,
  PRIMARY KEY (`id`),
  UNIQUE KEY `index_configuration_entries_on_target_and_name` (`target_id`,`target_type`,`name`),
  KEY `index_on_target_type_and_target_id_and_name_and_value_and_final` (`target_type`,`target_id`,`name`,`value`,`final`),
  KEY `index_configuration_entries_on_name_and_target_type_and_value` (`name`,`target_type`,`value`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb3;";
/// Verbatim from legacy db/ballast-structure.sql; that keyspace is not in `schemas/` yet.
const BALLAST: &str = "CREATE TABLE `retired_namespaces` (
  `id` int NOT NULL AUTO_INCREMENT,
  `owner_login` varchar(40) DEFAULT NULL,
  `name` varchar(100) DEFAULT NULL,
  `created_at` datetime NOT NULL,
  `updated_at` datetime NOT NULL,
  `owner_id` int DEFAULT NULL,
  PRIMARY KEY (`id`),
  UNIQUE KEY `index_retired_namespaces_on_owner_login_and_name` (`owner_login`,`name`),
  KEY `index_retired_namespaces_on_owner_id` (`owner_id`)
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

async fn fresh() -> Pools {
    let pool = MySqlPoolOptions::new().max_connections(8).connect(&url()).await.expect("connect");
    for stmt in [REPOSITORIES, RULESETS, USERSD, IAM_ABILITIES, CONFIGURATIONS, BALLAST].iter().flat_map(|f| statements(f)) {
        if let Some(t) = table_name(&stmt) {
            exec(&pool, &format!("DROP TABLE IF EXISTS `{t}`")).await;
        }
        exec(&pool, &stmt).await;
    }
    Pools { repositories: pool.clone(), users: pool.clone(), configurations: pool.clone(), abilities: pool.clone(), ballast: pool }
}

fn repo(id: RepoId, network: NetworkId, name: &str) -> Repository {
    Repository {
        id,
        owner_id: 9,
        owner_login: "acme".into(),
        owner_kind: AccountKind::Organization,
        name: name.into(),
        description: Some("d".into()),
        homepage: None,
        visibility: Visibility::Public,
        archived: false,
        locked: false,
        default_branch: "main".into(),
        parent_id: None,
        network_id: network,
        active: true,
        is_template: false,
        has_issues: true,
        has_projects: true,
        has_wiki: true,
        created_at: 1_700_000_000,
        updated_at: 1_700_000_000,
        pushed_at: None,
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn create_rename_redirect_and_name_uniqueness() {
    let pools = fresh().await;
    exec(&pools.users, "INSERT INTO users (id, login, type, created_at, updated_at) VALUES (9, 'acme', 'Organization', NOW(), NOW())").await;
    let store = MysqlRepoStore::new(pools.clone());
    let id = store.allocate_id().await.unwrap();
    let net = store.allocate_network().await.unwrap();
    assert_eq!(RepoStore::get(&store, id).await.unwrap(), None, "reservations are invisible");
    store.insert(repo(id, net, "Web")).await.unwrap();

    let got = RepoStore::get(&store, id).await.unwrap().unwrap();
    assert_eq!(got.name, "Web");
    assert_eq!(got.owner_kind, AccountKind::Organization);
    assert_eq!(got.network_id, net);
    assert_eq!(store.find_by_name(9, "web").await.unwrap().unwrap().id, id);

    // Case-insensitive uniqueness per owner.
    let id2 = store.allocate_id().await.unwrap();
    assert_eq!(store.insert(repo(id2, net, "WEB")).await, Err(StoreError::NameTaken));
    store.insert(repo(id2, net, "api")).await.unwrap();
    assert_eq!(store.update(Repository { name: "web".into(), ..repo(id2, net, "api") }).await, Err(StoreError::NameTaken));

    // Rename with redirect.
    store.update(Repository { name: "site".into(), ..got.clone() }).await.unwrap();
    store.add_redirect("acme/Web", id).await.unwrap();
    assert_eq!(store.resolve_redirect("ACME/web").await.unwrap(), Some(id));
    store.delete_redirects("acme/web").await.unwrap();
    assert_eq!(store.resolve_redirect("acme/Web").await.unwrap(), None);

    // Internal visibility needs a business.
    let internal = Repository { visibility: Visibility::Internal, ..repo(id2, net, "api") };
    assert!(matches!(store.update(internal.clone()).await, Err(StoreError::Unavailable(_))));
    exec(&pools.users, "INSERT INTO business_organization_memberships (business_id, organization_id, created_at, updated_at) VALUES (4, 9, NOW(), NOW())").await;
    store.update(internal).await.unwrap();
    assert_eq!(RepoStore::get(&store, id2).await.unwrap().unwrap().visibility, Visibility::Internal);

    // Delete frees the name.
    store.update(Repository { active: false, ..repo(id2, net, "api") }).await.unwrap();
    assert_eq!(store.find_by_name(9, "api").await.unwrap(), None);
    let id3 = store.allocate_id().await.unwrap();
    store.insert(repo(id3, net, "api")).await.unwrap();
    assert_eq!(store.list_by_owner(9).await.unwrap().len(), 2);

    assert!(RepoDirectory::get(&store, id).await.is_some());
    assert!(RepoDirectory::get(&store, id2).await.is_none());

    exec(&pools.ballast, "INSERT INTO retired_namespaces (owner_login, name, created_at, updated_at) VALUES ('acme', 'old', NOW(), NOW())").await;
    assert!(store.is_retired("ACME", "Old").await.unwrap());
    assert!(!store.is_retired("acme", "new").await.unwrap());

    let accounts = MysqlAccounts::new(&pools);
    let a = accounts.by_login("ACME").unwrap();
    assert!(a.is_org() && a.has_business);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn loads_repository_and_matching_org_rulesets() {
    let pools = fresh().await;
    let store = MysqlRepoStore::new(pools.clone());
    let id = store.allocate_id().await.unwrap();
    let net = store.allocate_network().await.unwrap();
    store.insert(repo(id, net, "web")).await.unwrap();
    let rid = id.get();
    exec(&pools.abilities, "INSERT INTO roles (id, name, created_at, updated_at) VALUES (31, 'maintain', NOW(), NOW())").await;
    exec(&pools.repositories, &format!(
        "INSERT INTO repository_rulesets (id, name, source_id, source_type, enforcement, target, created_at, updated_at) VALUES \
         (1, 'repo', {rid}, 'Repository', 1, 0, NOW(), NOW()), \
         (2, 'org-match', 9, 'User', 1, 0, NOW(), NOW()), \
         (3, 'org-miss', 9, 'User', 1, 0, NOW(), NOW()), \
         (4, 'push', {rid}, 'Repository', 1, 2, NOW(), NOW())")).await;
    exec(&pools.repositories,
        "INSERT INTO repository_rule_configurations (repository_ruleset_id, rule_type, parameters, created_at, updated_at) VALUES \
         (1, 'deletion', NULL, NOW(), NOW()), (2, 'workflows', '{}', NOW(), NOW())").await;
    exec(&pools.repositories,
        "INSERT INTO repository_rule_conditions (repository_ruleset_id, target, condition_type, parameters, created_at, updated_at) VALUES \
         (1, 0, 'fnmatch', '{\"include\":[\"~DEFAULT_BRANCH\"],\"exclude\":[]}', NOW(), NOW()), \
         (2, 1, 'fnmatch', '{\"include\":[\"w*\"],\"exclude\":[]}', NOW(), NOW()), \
         (3, 1, 'fnmatch', '{\"include\":[\"api\"],\"exclude\":[]}', NOW(), NOW())").await;
    exec(&pools.repositories,
        "INSERT INTO repository_ruleset_bypass_actors (repository_ruleset_id, actor_id, actor_type, bypass_mode, type, created_at, updated_at) VALUES \
         (1, 31, 'RepositoryRole', 0, 'RepositoryRoleBypassActor', NOW(), NOW())").await;

    let rs = MysqlRulesetStore::new(pools).rulesets(id).await.unwrap();
    let ids: Vec<u64> = rs.rulesets.iter().map(|r| r.id).collect();
    assert_eq!(ids, vec![2, 1], "source_type DESC: User before Repository; push and non-matching excluded");
    assert_eq!(rs.rulesets[0].source, Source::Organization);
    assert_eq!(rs.rulesets[0].rules, vec![Rule::Unsupported { rule_type: "workflows".into() }]);
    assert_eq!(rs.rulesets[1].rules, vec![Rule::Deletion]);
    assert_eq!(rs.rulesets[1].bypass_actors[0].kind, BypassActorKind::RepositoryRole(RepoRole::Maintain));
    assert_eq!(rs.default_branch, None);
}
