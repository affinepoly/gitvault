//! Integration tests for the repository and ruleset adapters against a real MySQL 8.
//!
//! Ignored by default. Run with:
//! `GITVAULT_TEST_MYSQL_URL=mysql://user:pass@127.0.0.1:3306/gitvault_test \
//!  cargo test -p gitvault-store-mysql --test repos -- --ignored --test-threads=1`
//! Running them without the URL fails, so a skipped run never looks like a pass.
//! The database must be disposable: each test drops and recreates the
//! `repositories`, `rulesets`, `usersd` and `iam_abilities` baselines plus
//! `configuration_entries` and `retired_namespaces` in one database (every pool points at it).
//! Table names are fixed constants, so the dynamic SQL is wrapped in `AssertSqlSafe`.
//!


use gitvault_core::ports::{RepoDirectory, RulesetStore};
use gitvault_core::rulesets::{BypassActorKind, RepoRole, Rule, Source};
use gitvault_core::RepoId;
use gitvault_repos::{AccountKind, AccountLookup, NetworkId, RepoStore, Repository, StoreError, Visibility};
use gitvault_store_mysql::repos::{MysqlAccounts, MysqlRepoStore, MysqlRulesetStore, Pools};
use sqlx::mysql::MySqlPoolOptions;
use sqlx::MySqlPool;

mod common;

const REPOSITORIES: &str = include_str!("../../../../schemas/repositories/0001_baseline.sql");
const RULESETS: &str = include_str!("../../../../schemas/rulesets/0001_baseline.sql");
const USERSD: &str = include_str!("../../../../schemas/usersd/0001_baseline.sql");
const IAM_ABILITIES: &str = include_str!("../../../../schemas/iam_abilities/0001_baseline.sql");
const CONFIGURATIONS: &str = include_str!("../../../../schemas/configurations/0001_baseline.sql");
const BALLAST: &str = include_str!("../../../../schemas/users_ballast/0001_baseline.sql");

fn url() -> String {
    std::env::var("GITVAULT_TEST_MYSQL_URL")
        .expect("GITVAULT_TEST_MYSQL_URL must be set to run the MySQL integration tests")
}

async fn exec(pool: &MySqlPool, sql: &str) {
    sqlx::query(sqlx::AssertSqlSafe(sql.to_owned())).execute(pool).await.unwrap_or_else(|e| panic!("{sql}: {e}"));
}

async fn fresh() -> Pools {
    let pool = MySqlPoolOptions::new().max_connections(8).connect(&url()).await.expect("connect");
    common::reset(&pool, &[REPOSITORIES, RULESETS, USERSD, IAM_ABILITIES, CONFIGURATIONS, BALLAST]).await;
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
#[ignore = "needs MySQL 8: set GITVAULT_TEST_MYSQL_URL and pass --ignored"]
async fn create_rename_redirect_and_name_uniqueness() {
    let pools = fresh().await;
    exec(&pools.users, "INSERT INTO users (id, login, display_login, type, created_at, updated_at) VALUES (9, 'acme', 'acme', 'Organization', NOW(), NOW())").await;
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
    let sequence: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM repository_sequences WHERE repository_id = ? AND number = 0")
        .bind(id.get())
        .fetch_one(&pools.repositories)
        .await
        .unwrap();
    assert_eq!(sequence, 1, "the number sequence is created with the repository");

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
#[ignore = "needs MySQL 8: set GITVAULT_TEST_MYSQL_URL and pass --ignored"]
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

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs MySQL 8: set GITVAULT_TEST_MYSQL_URL and pass --ignored"]
async fn repository_settings_round_trip_over_configuration_entries() {
    use gitvault_repos::RepoSettings;
    use gitvault_store_mysql::repos::MysqlRepoSettings;

    let pools = fresh().await;
    exec(&pools.users, "INSERT INTO users (id, login, display_login, type, created_at, updated_at) VALUES (9, 'acme', 'acme', 'Organization', NOW(), NOW())").await;
    let store = MysqlRepoStore::new(pools.clone());
    let id = store.allocate_id().await.unwrap();
    let net = store.allocate_network().await.unwrap();
    store.insert(repo(id, net, "web")).await.unwrap();
    let settings = MysqlRepoSettings::new(pools.clone());

    let before = settings.get(id).await.unwrap();
    assert_eq!(before, RepoSettings::defaults());
    let after = RepoSettings {
        has_discussions: true,
        allow_merge_commit: false,
        allow_auto_merge: true,
        delete_branch_on_merge: true,
        squash_merge_commit_title: "PR_TITLE",
        squash_merge_commit_message: "BLANK",
        use_squash_pr_title_as_default: true,
        ..before.clone()
    };
    settings.put(id, &before, &after).await.unwrap();
    assert_eq!(settings.get(id).await.unwrap(), after);
    let rows: Vec<(String, String, bool)> = sqlx::query_as(
        "SELECT name, value, final FROM configuration_entries WHERE target_type = 'Repository' AND target_id = ? ORDER BY name",
    )
    .bind(id.get())
    .fetch_all(&pools.configurations)
    .await
    .unwrap();
    let rows: Vec<(&str, &str, bool)> = rows.iter().map(|(n, v, f)| (n.as_str(), v.as_str(), *f)).collect();
    assert_eq!(
        rows,
        vec![
            ("allow_auto_deleting_branches", "true", true),
            ("auto_merge", "true", false),
            ("discussions.enable", "true", true),
            ("merge_commits_disabled", "true", false),
            ("squash_merge_commit_message", "BLANK", false),
            ("squash_merge_commit_title", "PR_TITLE", false),
        ]
    );

    // Allowing merge commits again deletes the entry; turning discussions
    // off writes "false".
    let back = RepoSettings { allow_merge_commit: true, has_discussions: false, ..after.clone() };
    settings.put(id, &after, &back).await.unwrap();
    assert_eq!(settings.get(id).await.unwrap(), back);
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM configuration_entries WHERE name = 'merge_commits_disabled'")
        .fetch_one(&pools.configurations)
        .await
        .unwrap();
    assert_eq!(n, 0);

    // A final owner entry wins over the repository's own.
    exec(&pools.configurations, "INSERT INTO configuration_entries (target_id, target_type, updater_id, name, value, final, created_at, updated_at) VALUES (9, 'User', 9, 'auto_merge', 'false', 1, NOW(), NOW())").await;
    assert!(!settings.get(id).await.unwrap().allow_auto_merge);
}
