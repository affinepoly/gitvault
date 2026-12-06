//! Setup against MySQL. `#[ignore]`d: needs `GITVAULT_TEST_MYSQL_URL`
//! pointing at a disposable MySQL 8 database (every table in it is dropped).

use std::path::Path;

use gitvault_setup::accounts::{self, AdminPolicy, InitialAdmin};
use gitvault_setup::memory::MemProductUuidStore;
use gitvault_setup::mysql::{MysqlMigrations, MysqlOauthAppStore, MysqlOrgAccountCreator, MysqlRoleStore};
use gitvault_setup::roles::RoleStore;
use gitvault_setup::{
    migrate, run_setup, DeploymentMode, Environment, OauthAppStore, Outcome, Ports, ResetAuthorization, SetupConfig,
    SetupError,
};
use gitvault_store_mysql::accounts::{MysqlOrgStore, MysqlUserStore, OrgPools, UserPools};
use gitvault_users::UserStore;
use sqlx::MySqlPool;

async fn pool() -> MySqlPool {
    let url = std::env::var("GITVAULT_TEST_MYSQL_URL").expect("GITVAULT_TEST_MYSQL_URL");
    MySqlPool::connect(&url).await.expect("connect")
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs MySQL 8: set GITVAULT_TEST_MYSQL_URL and pass --ignored"]
async fn migrate_and_setup_are_idempotent_on_mysql() {
    let pool = pool().await;
    let migrations = MysqlMigrations::single(pool.clone());
    let domains = migrate::load_schemas(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../schemas")).unwrap();
    let auth = ResetAuthorization::check(true, Environment::Test).unwrap();
    migrate::reset(&migrations, &domains, &auth).await.unwrap();

    let first = migrate::migrate(&migrations, &domains).await.unwrap();
    assert!(first.iter().all(|r| r.outcome == Outcome::Created), "{first:?}");
    let second = migrate::migrate(&migrations, &domains).await.unwrap();
    assert!(second.iter().all(|r| r.outcome == Outcome::Unchanged), "{second:?}");

    let users = MysqlUserStore::new(UserPools { users: pool.clone(), ballast: pool.clone() });
    let orgs = MysqlOrgStore::new(OrgPools { users: pool.clone(), abilities: pool.clone(), repositories: pool.clone() });
    let creator = MysqlOrgAccountCreator { users_pool: pool.clone(), orgs: &orgs };
    let apps = MysqlOauthAppStore { pool: pool.clone() };
    let roles = MysqlRoleStore { pool: pool.clone() };
    let ports = Ports {
        users: &users,
        orgs: &orgs,
        org_creator: &creator,
        apps: &apps,
        roles: &roles,
        products: None::<&MemProductUuidStore>,
    };
    let t = tempfile::tempdir().unwrap();
    let cfg = SetupConfig {
        environment: Environment::Test,
        mode: DeploymentMode::Dotcom,
        storage_root: t.path().join("repos"),
        staff_user: true,
        initial_admins: vec![],
        gist: None,
        now: gitvault_setup::now(),
    };
    let first = run_setup(&ports, &cfg).await.unwrap();
    assert!(first.iter().all(|r| r.outcome == Outcome::Created || matches!(r.outcome, Outcome::Skipped(_))), "{first:?}");
    let second = run_setup(&ports, &cfg).await.unwrap();
    assert!(second.iter().all(|r| !r.outcome.changed()), "{second:?}");

    let ghost = users.find_by_login("ghost").await.unwrap().unwrap();
    assert_eq!(ghost.login, "ghost");
    let cli = apps.find_by_key(gitvault_setup::apps::CLI_CLIENT_ID).await.unwrap().unwrap();
    assert!(cli.app.device_flow_enabled);
    assert_eq!(roles.preset_roles().await.unwrap().len(), gitvault_setup::system_roles::SYSTEM_ROLES.len());

    // The MySQL users adapter reads gh_role but does not write it, so admin
    // promotion is reported as unsupported instead of silently not applied.
    let policy = AdminPolicy::new(DeploymentMode::Dotcom, gitvault_setup::now());
    let admin = InitialAdmin { login: "alice".into(), email: "alice@example.com".into() };
    assert!(matches!(accounts::ensure_admin(&users, &policy, &admin).await, Err(SetupError::Unsupported(_))));
}
