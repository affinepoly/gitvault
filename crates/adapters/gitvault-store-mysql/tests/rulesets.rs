//! Integration tests for `MysqlRulesetRows` (the rulesets API's store)
//! against a real MySQL 8.
//!
//! Ignored by default. Run with:
//! `GITVAULT_TEST_MYSQL_URL=mysql://user:pass@127.0.0.1:3306/gitvault_test \
//!  cargo test -p gitvault-store-mysql --test rulesets -- --ignored --test-threads=1`
//! Running them without the URL fails, so a skipped run never looks like a pass.
//! The database must be disposable: the tests drop and create the
//! `repositories`, `rulesets`, `usersd`, `iam_abilities`, `configurations`
//! and `users_ballast` tables in one database (every pool points at it).

use gitvault_core::ports::RulesetStore;
use gitvault_core::rulesets::{BypassActorKind, Rule, Source};
use gitvault_core::StorageError;
use gitvault_repos::{AccountKind, NetworkId, RepoStore, Repository, Visibility};
use gitvault_store_mysql::repos::ruleset_rows::{BypassRow, ConditionRow, RuleRow, RulesetRow};
use gitvault_store_mysql::repos::{MysqlRepoStore, MysqlRulesetRows, MysqlRulesetStore, Pools};
use serde_json::json;

mod common;
use common::exec;

const SCHEMAS: [&str; 6] = [
    include_str!("../../../../schemas/repositories/0001_baseline.sql"),
    include_str!("../../../../schemas/rulesets/0001_baseline.sql"),
    include_str!("../../../../schemas/usersd/0001_baseline.sql"),
    include_str!("../../../../schemas/iam_abilities/0001_baseline.sql"),
    include_str!("../../../../schemas/configurations/0001_baseline.sql"),
    include_str!("../../../../schemas/users_ballast/0001_baseline.sql"),
];

async fn fresh() -> Pools {
    let pool = common::connect().await;
    common::reset(&pool, &SCHEMAS).await;
    Pools { repositories: pool.clone(), users: pool.clone(), configurations: pool.clone(), abilities: pool.clone(), ballast: pool }
}

fn repo(id: gitvault_core::RepoId, network: NetworkId) -> Repository {
    Repository {
        id,
        owner_id: 9,
        owner_login: "acme".into(),
        owner_kind: AccountKind::Organization,
        name: "web".into(),
        description: None,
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

fn ruleset(source_type: &str, source_id: u64, name: &str) -> RulesetRow {
    RulesetRow {
        source_type: source_type.into(),
        source_id,
        name: name.into(),
        target: 0,
        enforcement: 1,
        rules: vec![
            RuleRow { rule_type: "deletion".into(), parameters: None },
            RuleRow {
                rule_type: "pull_request".into(),
                parameters: Some(json!({"required_approving_review_count": 2, "dismiss_stale_reviews_on_push": true})),
            },
        ],
        conditions: vec![ConditionRow { target: 0, parameters: json!({"include": ["~DEFAULT_BRANCH"], "exclude": []}) }],
        bypass_actors: vec![
            BypassRow { kind: "UserBypassActor".into(), actor_type: Some("User".into()), actor_id: Some(7), bypass_mode: 1 },
            BypassRow { kind: "OrganizationAdminBypassActor".into(), actor_type: None, actor_id: None, bypass_mode: 0 },
        ],
        ..RulesetRow::default()
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs MySQL 8: set GITVAULT_TEST_MYSQL_URL and pass --ignored"]
async fn save_list_update_delete_and_name_conflict() {
    let pools = fresh().await;
    let rows = MysqlRulesetRows::new(pools.repositories.clone());

    let saved = rows.save(ruleset("Repository", 42, "main")).await.unwrap();
    assert!(saved.id > 0 && saved.created_at > 0 && saved.updated_at >= saved.created_at);
    let listed = rows.list(&["Repository"], 42).await.unwrap();
    assert_eq!(listed, vec![saved.clone()]);
    assert!(rows.list(&["Repository"], 43).await.unwrap().is_empty());
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM repository_rule_conditions WHERE condition_type = 'fnmatch'")
        .fetch_one(&pools.repositories)
        .await
        .unwrap();
    assert_eq!(n, 1, "conditions are written with condition_type fnmatch, as legacy does");

    // Names are unique per source, case insensitive (the column's collation).
    assert!(matches!(rows.save(ruleset("Repository", 42, "MAIN")).await, Err(StorageError::Conflict { .. })));
    rows.save(ruleset("Repository", 43, "main")).await.unwrap();

    // Update replaces the children.
    let mut edit = saved.clone();
    edit.name = "Main".into();
    edit.enforcement = 2;
    edit.rules = vec![RuleRow { rule_type: "non_fast_forward".into(), parameters: None }];
    edit.bypass_actors.clear();
    let updated = rows.save(edit).await.unwrap();
    assert_eq!(updated.id, saved.id);
    let listed = rows.list(&["Repository"], 42).await.unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].name, "Main");
    assert_eq!(listed[0].enforcement, 2);
    assert_eq!(listed[0].rules, vec![RuleRow { rule_type: "non_fast_forward".into(), parameters: None }]);
    assert!(listed[0].bypass_actors.is_empty());
    assert_eq!(listed[0].conditions.len(), 1);

    // An id of another source is not found.
    let mut wrong = updated.clone();
    wrong.source_id = 99;
    assert!(matches!(rows.save(wrong).await, Err(StorageError::Other(_))));

    assert!(!rows.delete("Repository", 43, saved.id).await.unwrap());
    assert!(rows.delete("Repository", 42, saved.id).await.unwrap());
    assert!(rows.list(&["Repository"], 42).await.unwrap().is_empty());
    let orphans: i64 = sqlx::query_scalar(
        "SELECT (SELECT COUNT(*) FROM repository_rule_configurations WHERE repository_ruleset_id = ?) + \
         (SELECT COUNT(*) FROM repository_rule_conditions WHERE repository_ruleset_id = ?)",
    )
    .bind(saved.id)
    .bind(saved.id)
    .fetch_one(&pools.repositories)
    .await
    .unwrap();
    assert_eq!(orphans, 0, "children are deleted with the ruleset");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs MySQL 8: set GITVAULT_TEST_MYSQL_URL and pass --ignored"]
async fn organization_spellings_and_the_rule_engine_reader() {
    let pools = fresh().await;
    exec(&pools.users, "INSERT INTO users (id, login, display_login, type, created_at, updated_at) VALUES (9, 'acme', 'acme', 'Organization', NOW(), NOW())").await;
    let store = MysqlRepoStore::new(pools.clone());
    let id = store.allocate_id().await.unwrap();
    let net = store.allocate_network().await.unwrap();
    store.insert(repo(id, net)).await.unwrap();
    let rows = MysqlRulesetRows::new(pools.repositories.clone());

    rows.save(ruleset("Repository", id.get(), "repo")).await.unwrap();
    let mut org = ruleset("User", 9, "org");
    org.conditions.push(ConditionRow { target: 1, parameters: json!({"include": ["w*"], "exclude": []}) });
    let org = rows.save(org).await.unwrap();
    // A legacy row spelled `Organization` is the same source.
    exec(&pools.repositories, "INSERT INTO repository_rulesets (id, name, source_id, source_type, enforcement, target, created_at, updated_at) VALUES (500, 'legacy', 9, 'Organization', 0, 0, NOW(), NOW())").await;
    let names: Vec<String> = rows.list(&["User", "Organization"], 9).await.unwrap().into_iter().map(|r| r.name).collect();
    assert_eq!(names, vec!["org", "legacy"]);
    assert!(matches!(rows.save(ruleset("Organization", 9, "ORG")).await, Err(StorageError::Conflict { .. })));
    assert!(rows.delete("User", 9, 500).await.unwrap());
    let mut renamed = org.clone();
    renamed.source_type = "Organization".into();
    renamed.name = "org2".into();
    rows.save(renamed).await.unwrap();

    // The push rule engine's reader sees what the writer stored.
    let rs = MysqlRulesetStore::new(pools).rulesets(id).await.unwrap();
    assert_eq!(rs.rulesets.len(), 2);
    let org_rs = rs.rulesets.iter().find(|r| r.source == Source::Organization).unwrap();
    assert_eq!(org_rs.rules[0], Rule::Deletion);
    assert!(matches!(org_rs.rules[1], Rule::PullRequest));
    let kinds: Vec<_> = org_rs.bypass_actors.iter().map(|a| a.kind).collect();
    assert_eq!(kinds, vec![BypassActorKind::User(7), BypassActorKind::OrganizationAdmin]);
}
