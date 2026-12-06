//! Integration tests for `MysqlAbilityStore` and `MysqlOrgStore` against a real MySQL 8.
//!
//! Ignored by default. Run with:
//! `GITVAULT_TEST_MYSQL_URL=mysql://user:pass@127.0.0.1:3306/gitvault_test \
//!  cargo test -p gitvault-store-mysql-accounts --test integration -- --ignored --test-threads=1`
//! Running them without the URL fails, so a skipped run never looks like a pass.
//! The database must be disposable: each test drops and recreates the legacy
//! `usersd`, `iam_abilities` and `repositories` baseline tables and
//! `configuration_entries` in one database (every pool points at it).
//! Table names are fixed constants, so the dynamic SQL is wrapped in `AssertSqlSafe`.
//!
//! These tests have **not been run yet**: no MySQL server was available when they were written.

use std::collections::BTreeSet;

use gitvault_authz::{effective_permission, AbilityStore, OrgRole, Owner, RepoRole, RoleRef, Visibility};
use gitvault_core::{ErrorKind, RepoId};
use gitvault_orgs::{
    Business, BusinessId, BusinessRole, MemberRole, OrgError, OrgId, OrgStore, Organization, Team, TeamId,
    TeamPrivacy, TeamValidationError, UserId,
};
use gitvault_store_mysql_accounts::{AbilityPools, MysqlAbilityStore, MysqlOrgStore, OrgPools};
use sqlx::mysql::MySqlPoolOptions;
use sqlx::MySqlPool;

const USERSD: &str = include_str!("../../../../schemas/usersd/0001_baseline.sql");
const IAM_ABILITIES: &str = include_str!("../../../../schemas/iam_abilities/0001_baseline.sql");
const REPOSITORIES: &str = include_str!("../../../../schemas/repositories/0001_baseline.sql");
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

fn url() -> String {
    std::env::var("GITVAULT_TEST_MYSQL_URL")
        .expect("GITVAULT_TEST_MYSQL_URL must be set to run the MySQL integration tests")
}

async fn exec(pool: &MySqlPool, sql: &str) {
    sqlx::query(sqlx::AssertSqlSafe(sql.to_owned())).execute(pool).await.unwrap_or_else(|e| panic!("{sql}: {e}"));
}

/// Statements of a baseline file, comment lines removed before splitting
/// (the header comments contain `;`).
fn statements(file: &str) -> Vec<String> {
    let body: String = file.lines().filter(|l| !l.trim_start().starts_with("--")).collect::<Vec<_>>().join("\n");
    body.split(';').map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned).collect()
}

fn table_name(stmt: &str) -> Option<&str> {
    let rest = stmt.strip_prefix("CREATE TABLE `")?;
    rest.split('`').next()
}

async fn fresh_pool() -> MySqlPool {
    let pool = MySqlPoolOptions::new().max_connections(8).connect(&url()).await.expect("connect");
    for stmt in [USERSD, IAM_ABILITIES, REPOSITORIES, CONFIGURATIONS].iter().flat_map(|f| statements(f)) {
        if let Some(t) = table_name(&stmt) {
            exec(&pool, &format!("DROP TABLE IF EXISTS `{t}`")).await;
        }
        exec(&pool, &stmt).await;
    }
    pool
}

fn ability_store(pool: &MySqlPool) -> MysqlAbilityStore {
    MysqlAbilityStore::new(AbilityPools {
        abilities: pool.clone(),
        repositories: pool.clone(),
        users: pool.clone(),
        configurations: pool.clone(),
    })
}

fn org_store(pool: &MySqlPool) -> MysqlOrgStore {
    MysqlOrgStore::new(OrgPools { users: pool.clone(), abilities: pool.clone(), repositories: pool.clone() })
}

async fn ability(pool: &MySqlPool, actor_type: &str, actor: u64, action: u8, subject_type: &str, subject: u64, priority: u8) {
    sqlx::query(
        "INSERT INTO abilities (actor_id, actor_type, action, subject_id, subject_type, priority, created_at, updated_at, parent_id) \
         VALUES (?, ?, ?, ?, ?, ?, NOW(), NOW(), 0)",
    )
    .bind(actor)
    .bind(actor_type)
    .bind(action)
    .bind(subject)
    .bind(subject_type)
    .bind(priority)
    .execute(pool)
    .await
    .unwrap();
}

async fn role(pool: &MySqlPool, id: u64, name: &str, owner: Option<u64>, base: Option<u64>) {
    sqlx::query(
        "INSERT INTO roles (id, name, owner_id, owner_type, base_role_id, target_type, created_at, updated_at) \
         VALUES (?, ?, ?, ?, ?, 'Repository', NOW(), NOW())",
    )
    .bind(id)
    .bind(name.as_bytes())
    .bind(owner)
    .bind(owner.map(|_| "Organization"))
    .bind(base)
    .execute(pool)
    .await
    .unwrap();
}

async fn user_role(pool: &MySqlPool, role: u64, actor_type: &str, actor: u64, repo: u64) {
    sqlx::query(
        "INSERT INTO user_roles (role_id, target_id, target_type, actor_type, actor_id, created_at, updated_at) \
         VALUES (?, ?, 'Repository', ?, ?, NOW(), NOW())",
    )
    .bind(role)
    .bind(repo)
    .bind(actor_type)
    .bind(actor)
    .execute(pool)
    .await
    .unwrap();
}

const ORG: u64 = 100;
const REPO: u64 = 500;
const OWNER: u64 = 1;
const MEMBER: u64 = 2;
const COLLAB: u64 = 3;
const TEAM_MEMBER: u64 = 4;
const PARENT_TEAM: u64 = 10;
const CHILD_TEAM: u64 = 16;

async fn seed_authz(pool: &MySqlPool) {
    exec(pool, &format!("INSERT INTO users (id, login, display_login, type) VALUES ({ORG}, 'acme', 'acme', 'Organization')")).await;
    exec(
        pool,
        &format!(
            "INSERT INTO repositories (id, name, owner_id, organization_id, public, maintained, locked, active) \
             VALUES ({REPO}, 'r', {ORG}, {ORG}, 0, 1, 0, 1), (501, 'arch', 7, NULL, 1, 0, 0, 1), (502, 'off', 7, NULL, 1, 1, 0, 1)"
        ),
    )
    .await;
    exec(pool, "UPDATE repositories SET disabled_at = NOW() WHERE id = 502").await;
    ability(pool, "User", OWNER, 2, "Organization", ORG, 1).await;
    ability(pool, "User", MEMBER, 0, "Organization", ORG, 1).await;
    ability(pool, "User", TEAM_MEMBER, 0, "Organization", ORG, 0).await;
    // Preset roles and a custom role based on write with bypass.
    role(pool, 1, "read", None, None).await;
    role(pool, 2, "triage", None, None).await;
    role(pool, 3, "write", None, None).await;
    role(pool, 4, "maintain", None, None).await;
    role(pool, 50, "Deployer", Some(ORG), Some(3)).await;
    exec(
        pool,
        "INSERT INTO role_permissions (role_id, action, created_at, updated_at) VALUES (50, 'bypass_branch_protection', NOW(), NOW())",
    )
    .await;
    // Collaborator: write ability + maintain role.
    ability(pool, "User", COLLAB, 1, "Repository", REPO, 1).await;
    user_role(pool, 4, "User", COLLAB, REPO).await;
    // Teams: child under parent; the parent holds the custom role.
    exec(
        pool,
        &format!(
            "INSERT INTO teams (id, organization_id, name, slug, privacy, tree_path) VALUES \
             ({PARENT_TEAM}, {ORG}, 'Parent', 'parent', 1, 'a'), ({CHILD_TEAM}, {ORG}, 'Child', 'child', 1, 'a/10')"
        ),
    )
    .await;
    ability(pool, "User", TEAM_MEMBER, 0, "Team", CHILD_TEAM, 1).await;
    ability(pool, "Team", PARENT_TEAM, 1, "Repository", REPO, 1).await;
    user_role(pool, 50, "Team", PARENT_TEAM, REPO).await;
    exec(
        pool,
        &format!(
            "INSERT INTO configuration_entries (target_id, target_type, updater_id, name, value, final, created_at, updated_at) \
             VALUES ({ORG}, 'User', 1, 'default_repository_permission', 'none', 0, NOW(), NOW())"
        ),
    )
    .await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn ability_store_reads_legacy_rows() {
    let pool = fresh_pool().await;
    seed_authz(&pool).await;
    let s = ability_store(&pool);
    let repo = RepoId::new(REPO).unwrap();

    let facts = s.repo(repo).unwrap().unwrap();
    assert_eq!(facts.owner, Owner::Org(ORG));
    assert_eq!(facts.visibility, Visibility::Private);
    assert!(!facts.archived && !facts.locked);
    assert!(s.repo(RepoId::new(501).unwrap()).unwrap().unwrap().archived);
    assert!(s.repo(RepoId::new(502).unwrap()).unwrap().unwrap().locked);
    assert_eq!(s.repo(RepoId::new(999).unwrap()).unwrap(), None);

    assert_eq!(s.org_role(OWNER, ORG).unwrap(), Some(OrgRole::Owner));
    assert_eq!(s.org_role(MEMBER, ORG).unwrap(), Some(OrgRole::Member));
    assert_eq!(s.org_role(TEAM_MEMBER, ORG).unwrap(), Some(OrgRole::Member));
    assert_eq!(s.org_role(99, ORG).unwrap(), None);

    assert_eq!(s.user_grant(COLLAB, repo).unwrap(), Some(RoleRef::Preset(RepoRole::Maintain)));
    assert_eq!(s.user_grant(MEMBER, repo).unwrap(), None);
    assert_eq!(s.team_grant(PARENT_TEAM, repo).unwrap(), Some(RoleRef::Custom(50)));
    assert_eq!(s.teams_of(TEAM_MEMBER).unwrap(), vec![CHILD_TEAM]);
    assert_eq!(s.parent_team(CHILD_TEAM).unwrap(), Some(PARENT_TEAM));
    assert_eq!(s.parent_team(PARENT_TEAM).unwrap(), None);
    assert_eq!(s.org_base_permission(ORG).unwrap(), None);
    assert_eq!(s.org_base_permission(ORG + 1).unwrap(), Some(RepoRole::Read));

    let c = s.custom_role(50).unwrap().unwrap();
    assert_eq!((c.org, c.base), (ORG, RepoRole::Write));
    assert!(c.permissions.contains("bypass_branch_protection"));
    assert_eq!(s.custom_role(3).unwrap(), None);

    // End to end through the resolver.
    let team_member = effective_permission(&s, TEAM_MEMBER, repo).unwrap();
    assert_eq!(team_member.role, Some(RepoRole::Write));
    assert!(team_member.bypass_branch_protection);
    assert_eq!(effective_permission(&s, OWNER, repo).unwrap().role, Some(RepoRole::Admin));
    assert_eq!(effective_permission(&s, MEMBER, repo).unwrap().role, None);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn org_round_trip_login_conflict_and_last_owner() {
    let pool = fresh_pool().await;
    let s = org_store(&pool);
    let mut org = Organization::new(OrgId(ORG), "acme", UserId(OWNER));
    org.add_member(UserId(MEMBER), MemberRole::Member).unwrap();
    org.add_billing_manager(UserId(9));
    s.create_org(&org).await.unwrap();

    let dup = Organization::new(OrgId(ORG + 1), "ACME", UserId(OWNER));
    assert_eq!(s.create_org(&dup).await.unwrap_err().kind(), ErrorKind::Conflict);

    let got = s.get_org(OrgId(ORG)).await.unwrap();
    assert_eq!(got.member_role(UserId(OWNER)), Some(MemberRole::Owner));
    assert_eq!(got.member_role(UserId(MEMBER)), Some(MemberRole::Member));
    assert!(got.is_billing_manager(UserId(9)));

    let mut changed = got.clone();
    changed.add_member(UserId(MEMBER), MemberRole::Owner).unwrap();
    changed.remove_member(UserId(OWNER), false).unwrap();
    changed.remove_billing_manager(UserId(9));
    changed.login = "acme-renamed".into();
    s.update_org(&changed).await.unwrap();
    let got = s.get_org(OrgId(ORG)).await.unwrap();
    assert_eq!(got.login, "acme-renamed");
    assert_eq!(got.owners().collect::<Vec<_>>(), vec![UserId(MEMBER)]);
    assert!(!got.is_billing_manager(UserId(9)));

    assert_eq!(s.get_org(OrgId(77)).await.unwrap_err(), OrgError::OrgNotFound(OrgId(77)));
    assert_eq!(s.update_org(&dup).await.unwrap_err(), OrgError::OrgNotFound(OrgId(ORG + 1)));
}

#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn teams_slugs_validation_and_tree_paths() {
    let pool = fresh_pool().await;
    let s = org_store(&pool);
    s.create_org(&Organization::new(OrgId(ORG), "acme", UserId(OWNER))).await.unwrap();
    s.create_org(&Organization::new(OrgId(ORG + 1), "other", UserId(OWNER))).await.unwrap();

    let a = s.create_team(Team::new(TeamId(10), OrgId(ORG), "Ruby Team")).await.unwrap();
    assert_eq!(a.slug, "ruby-team");
    assert_eq!(
        s.create_team(Team::new(TeamId(11), OrgId(ORG), "ruby team")).await.unwrap_err(),
        OrgError::InvalidTeam(vec![TeamValidationError::NameTaken])
    );
    let b = s.create_team(Team::new(TeamId(11), OrgId(ORG), "ruby-team!")).await.unwrap();
    assert_eq!(b.slug, "ruby-team-1");

    let mut c = Team::new(TeamId(31), OrgId(ORG), "c");
    c.parent = Some(TeamId(11));
    s.create_team(c).await.unwrap();
    let mut d = Team::new(TeamId(256), OrgId(ORG), "d");
    d.parent = Some(TeamId(31));
    s.create_team(d).await.unwrap();
    let path = |id: u64| {
        let pool = pool.clone();
        async move {
            sqlx::query_scalar::<_, Vec<u8>>("SELECT tree_path FROM teams WHERE id = ?")
                .bind(id)
                .fetch_one(&pool)
                .await
                .unwrap()
        }
    };
    assert_eq!(path(256).await, b"b/1f/100".to_vec());

    // Move c (and with it d) under a.
    let mut c = s.get_team(TeamId(31)).await.unwrap();
    c.parent = Some(TeamId(10));
    s.update_team(c).await.unwrap();
    assert_eq!(path(31).await, b"a/1f".to_vec());
    assert_eq!(path(256).await, b"a/1f/100".to_vec());
    assert_eq!(s.get_team(TeamId(256)).await.unwrap().parent, Some(TeamId(31)));

    // Cycle, secret parent, cross-org parent, missing parent, missing org.
    let mut a = s.get_team(TeamId(10)).await.unwrap();
    a.parent = Some(TeamId(256));
    assert_eq!(s.update_team(a.clone()).await.unwrap_err(), OrgError::InvalidTeam(vec![TeamValidationError::ParentCycle]));
    a.parent = None;
    a.privacy = TeamPrivacy::Secret;
    assert_eq!(s.update_team(a).await.unwrap_err(), OrgError::InvalidTeam(vec![TeamValidationError::SecretParent]));
    s.create_team(Team::new(TeamId(40), OrgId(ORG + 1), "x")).await.unwrap();
    let mut e = Team::new(TeamId(41), OrgId(ORG), "e");
    e.parent = Some(TeamId(40));
    assert_eq!(s.create_team(e.clone()).await.unwrap_err(), OrgError::InvalidTeam(vec![TeamValidationError::ParentInOtherOrg]));
    e.parent = Some(TeamId(999));
    assert_eq!(s.create_team(e).await.unwrap_err(), OrgError::TeamNotFound(TeamId(999)));
    assert_eq!(
        s.create_team(Team::new(TeamId(42), OrgId(77), "x")).await.unwrap_err(),
        OrgError::OrgNotFound(OrgId(77))
    );
    assert_eq!(s.list_teams(OrgId(ORG)).await.unwrap().len(), 4);
    assert_eq!(s.get_team(TeamId(999)).await.unwrap_err(), OrgError::TeamNotFound(TeamId(999)));
}

#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn concurrent_team_creates_with_one_name_have_one_winner() {
    let pool = fresh_pool().await;
    let s = org_store(&pool);
    s.create_org(&Organization::new(OrgId(ORG), "acme", UserId(OWNER))).await.unwrap();
    let mut handles = Vec::new();
    for i in 0..8u64 {
        let s = s.clone();
        handles.push(tokio::spawn(async move { s.create_team(Team::new(TeamId(100 + i), OrgId(ORG), "Same")).await }));
    }
    let mut ok = 0;
    for h in handles {
        match h.await.unwrap() {
            Ok(_) => ok += 1,
            Err(OrgError::InvalidTeam(v)) => assert!(v.contains(&TeamValidationError::NameTaken)),
            Err(e) => assert_eq!(e.kind(), ErrorKind::Retryable, "{e:?}"),
        }
    }
    assert_eq!(ok, 1);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn business_slug_unique_case_insensitive_and_round_trip() {
    let pool = fresh_pool().await;
    let s = org_store(&pool);
    let mut b = Business::new(BusinessId(1), "Acme", "acme", UserId(OWNER)).unwrap();
    b.add_billing_manager(UserId(5));
    b.organizations.insert(OrgId(ORG));
    s.create_business(&b).await.unwrap();
    let dup = Business::new(BusinessId(2), "Acme", "ACME", UserId(OWNER)).unwrap();
    assert_eq!(s.create_business(&dup).await, Err(OrgError::BusinessSlugTaken));

    let got = s.get_business(BusinessId(1)).await.unwrap();
    assert_eq!(got.owners().collect::<Vec<_>>(), vec![UserId(OWNER)]);
    assert_eq!(got.role_of(UserId(5)), BusinessRole::BillingManager);
    assert_eq!(got.organizations, BTreeSet::from([OrgId(ORG)]));

    let other = Business::new(BusinessId(2), "Other", "other", UserId(OWNER)).unwrap();
    s.create_business(&other).await.unwrap();
    let mut renamed = other.clone();
    renamed.slug = "Acme".into();
    assert_eq!(s.update_business(&renamed).await, Err(OrgError::BusinessSlugTaken));
    renamed.slug = "other-2".into();
    renamed.add_owner(UserId(6));
    s.update_business(&renamed).await.unwrap();
    let got = s.get_business(BusinessId(2)).await.unwrap();
    assert_eq!(got.slug, "other-2");
    assert_eq!(got.owners().collect::<BTreeSet<_>>(), BTreeSet::from([UserId(OWNER), UserId(6)]));
    assert_eq!(s.get_business(BusinessId(9)).await.unwrap_err(), OrgError::BusinessNotFound(BusinessId(9)));
}
