//! End-to-end setup against the in-memory stores.

use std::path::{Path, PathBuf};

use gitvault_auth::{hash_token, MemTokenStore, TokenAccess, TokenStore};
use gitvault_orgs::{MemOrgStore, OrgId, OrgStore};
use gitvault_repos::memory::MemRepoStore;
use gitvault_repos::store::RepoStore;
use gitvault_setup::accounts::{self, InitialAdmin, GHOST_EMAIL, GHOST_LOGIN, STAFF_LOGIN};
use gitvault_setup::apps::CLI_CLIENT_ID;
use gitvault_setup::memory::{MemMigrations, MemOauthAppStore, MemProductUuidStore, MemRoleStore};
use gitvault_setup::roles::{reconcile, RoleDef, RoleStore};
use gitvault_setup::{
    dev, migrate, run_setup, DeploymentMode, DevAuthorization, Environment, GistConfig, Outcome, Ports,
    ResetAuthorization, SetupConfig, SetupError, UserRowThenOrg,
};
use gitvault_users::{AccountType, EmailRole, MemUserStore, NewUser, Timestamp, UserStore};

const NOW: Timestamp = Timestamp(1_700_000_000);

struct World {
    users: MemUserStore,
    orgs: MemOrgStore,
    apps: MemOauthAppStore,
    roles: MemRoleStore,
    products: MemProductUuidStore,
}

impl World {
    fn new() -> Self {
        Self {
            users: MemUserStore::new(),
            orgs: MemOrgStore::default(),
            apps: MemOauthAppStore::new(),
            roles: MemRoleStore::new(),
            products: MemProductUuidStore::new(),
        }
    }

    async fn setup(&self, config: &SetupConfig) -> Result<Vec<gitvault_setup::StepReport>, SetupError> {
        let creator = UserRowThenOrg { users: &self.users, orgs: &self.orgs };
        let ports = Ports {
            users: &self.users,
            orgs: &self.orgs,
            org_creator: &creator,
            apps: &self.apps,
            roles: &self.roles,
            products: Some(&self.products),
        };
        run_setup(&ports, config).await
    }
}

fn config(root: &Path, env: Environment, mode: DeploymentMode) -> SetupConfig {
    SetupConfig {
        environment: env,
        mode,
        storage_root: root.join("repos"),
        staff_user: accounts::staff_user_enabled_by_default(mode),
        initial_admins: vec![InitialAdmin { login: "alice".into(), email: "alice@example.com".into() }],
        gist: None,
        now: NOW,
    }
}

fn schemas_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../schemas")
}

#[tokio::test]
async fn fresh_setup_creates_everything_and_second_run_is_a_noop() {
    let t = tempfile::tempdir().unwrap();
    let w = World::new();
    let cfg = config(t.path(), Environment::Development, DeploymentMode::Dotcom);

    let first = w.setup(&cfg).await.unwrap();
    for r in &first {
        assert!(r.outcome == Outcome::Created || matches!(r.outcome, Outcome::Skipped(_)), "{r}");
    }
    assert!(cfg.storage_root.is_dir());

    let ghost = w.users.find_by_login(GHOST_LOGIN).await.unwrap().unwrap();
    assert!(w.users.find_by_login(STAFF_LOGIN).await.unwrap().is_some());
    let alice = w.users.find_by_login("alice").await.unwrap().unwrap();
    assert!(alice.site_admin);

    let org = w.users.find_by_login("gitvault").await.unwrap().unwrap();
    assert_eq!(org.account_type, AccountType::Organization);
    let o = w.orgs.get_org(OrgId(org.id.0)).await.unwrap();
    assert_eq!(o.owners().collect::<Vec<_>>(), vec![gitvault_orgs::UserId(ghost.id.0)]);

    let apps = w.apps.all();
    assert_eq!(apps.len(), 1, "no Gist app without Gist settings");
    assert_eq!(apps[0].app.key, CLI_CLIENT_ID);
    assert!(apps[0].app.device_flow_enabled);
    assert_eq!(apps[0].app.owner_id, org.id.0);

    let roles = w.roles.preset_roles().await.unwrap();
    assert_eq!(roles.len(), gitvault_setup::system_roles::SYSTEM_ROLES.len());
    let id = |n: &str| roles.iter().find(|r| r.name == n).unwrap().id;
    let triage = roles.iter().find(|r| r.name == "triage").unwrap();
    assert_eq!(triage.base_role_id, Some(id("read")));
    assert_eq!(triage.target_type.as_deref(), Some("Repository"));
    assert!(!roles.iter().any(|r| r.name.contains("copilot") || r.name.starts_with("codespace")));
    assert!(w.products.len() > 70);

    let second = w.setup(&cfg).await.unwrap();
    assert_eq!(second.len(), first.len());
    for r in &second {
        assert!(!r.outcome.changed(), "second run changed {r}");
    }
}

#[tokio::test]
async fn enterprise_mode_skips_staff_and_names_the_org_differently_and_production_skips_billing() {
    let t = tempfile::tempdir().unwrap();
    let w = World::new();
    let cfg = config(t.path(), Environment::Production, DeploymentMode::Enterprise);
    let reports = w.setup(&cfg).await.unwrap();
    assert!(w.users.find_by_login(STAFF_LOGIN).await.unwrap().is_none());
    assert!(w.users.find_by_login("gitvault-enterprise").await.unwrap().is_some());
    assert!(w.products.is_empty());
    assert!(reports.iter().any(|r| r.step == "billing product ids" && matches!(r.outcome, Outcome::Skipped(_))));
}

#[tokio::test]
async fn gist_app_only_when_configured_and_secret_is_hashed() {
    let t = tempfile::tempdir().unwrap();
    let w = World::new();
    let mut cfg = config(t.path(), Environment::Development, DeploymentMode::Dotcom);
    cfg.gist = Some(GistConfig { client_id: "gistclient".into(), secret: "s3cr3t-value-123".into(), host: "gist.test".into() });
    w.setup(&cfg).await.unwrap();
    let gist = w.apps.all().into_iter().find(|a| a.app.name == "Gist").unwrap();
    assert_eq!(gist.app.callback_url, "http://gist.test/auth/gitvault/callback");
    let secrets = w.apps.secrets_of(gist.id);
    assert_eq!(secrets.len(), 1);
    assert_eq!(secrets[0].secret_last_eight, "alue-123");
    assert_ne!(secrets[0].secret_hash, "s3cr3t-value-123");
    w.setup(&cfg).await.unwrap();
    assert_eq!(w.apps.secrets_of(gist.id).len(), 1);
}

#[tokio::test]
async fn ghost_user_invariants() {
    let t = tempfile::tempdir().unwrap();
    let w = World::new();
    w.setup(&config(t.path(), Environment::Test, DeploymentMode::Dotcom)).await.unwrap();
    let ghost = w.users.find_by_login("GHOST").await.unwrap().unwrap();
    assert_eq!(ghost.login, "ghost");
    assert_eq!(ghost.account_type, AccountType::User);
    assert!(!ghost.site_admin && !ghost.is_suspended());
    assert!(accounts::is_ghost(&ghost));
    assert!(accounts::is_system_account(&ghost, DeploymentMode::Dotcom));
    let emails = w.users.emails(ghost.id).await.unwrap();
    assert_eq!(emails.len(), 1);
    assert_eq!(emails[0].email, GHOST_EMAIL);
    assert!(emails[0].roles.contains(&EmailRole::Primary));

    // Exactly one ghost after any number of runs.
    let (again, _) = accounts::ensure_ghost(&w.users).await.unwrap();
    assert_eq!(again.id, ghost.id);

    // An existing non-user account named ghost is not taken over.
    let other = MemUserStore::new();
    other
        .create_user(&NewUser { login: "ghost".into(), account_type: AccountType::Organization, enterprise_managed: false })
        .await
        .unwrap();
    assert!(matches!(accounts::ensure_ghost(&other).await, Err(SetupError::Conflict(_))));
}

#[tokio::test]
async fn admins_are_validated_and_system_logins_refused() {
    let t = tempfile::tempdir().unwrap();
    let w = World::new();
    let mut cfg = config(t.path(), Environment::Development, DeploymentMode::Dotcom);
    cfg.initial_admins = vec![InitialAdmin { login: "-bad".into(), email: "x@example.com".into() }];
    assert!(matches!(w.setup(&cfg).await, Err(SetupError::Invalid(_))));
    cfg.initial_admins = vec![InitialAdmin { login: "ghost".into(), email: "x@example.com".into() }];
    assert!(matches!(w.setup(&cfg).await, Err(SetupError::Conflict(_))));
    cfg.initial_admins = vec![InitialAdmin { login: "bob".into(), email: "not-an-email".into() }];
    assert!(matches!(w.setup(&cfg).await, Err(SetupError::Invalid(_))));
}

#[tokio::test]
async fn migrations_apply_once_and_detect_edits() {
    let store = MemMigrations::new();
    let domains = migrate::load_schemas(&schemas_dir()).unwrap();
    let first = migrate::migrate(&store, &domains).await.unwrap();
    assert!(first.iter().all(|r| r.outcome == Outcome::Created));
    assert_eq!(store.applied_files("repositories"), ["repositories/0001_baseline.sql", "repositories/0002_required_deployments.sql", "repositories/0003_releases.sql", "rulesets/0001_baseline.sql"]);
    let second = migrate::migrate(&store, &domains).await.unwrap();
    assert!(second.iter().all(|r| r.outcome == Outcome::Unchanged));

    let mut edited = domains.clone();
    edited[0].migrations[0].checksum = "0".repeat(64);
    assert!(matches!(migrate::migrate(&store, &edited).await, Err(SetupError::Schema(m)) if m.contains("changed")));
}

#[tokio::test]
async fn reset_needs_flag_and_non_production() {
    assert!(matches!(ResetAuthorization::check(true, Environment::Production), Err(SetupError::Refused(_))));
    assert!(matches!(ResetAuthorization::check(true, Environment::Staging), Err(SetupError::Refused(_))));
    assert!(matches!(ResetAuthorization::check(false, Environment::Development), Err(SetupError::Refused(_))));
    let auth = ResetAuthorization::check(true, Environment::Development).unwrap();

    let store = MemMigrations::new();
    let domains = migrate::load_schemas(&schemas_dir()).unwrap();
    migrate::migrate(&store, &domains).await.unwrap();
    migrate::reset(&store, &domains, &auth).await.unwrap();
    assert!(store.applied_files("usersd").is_empty());
    let again = migrate::migrate(&store, &domains).await.unwrap();
    assert!(again.iter().all(|r| r.outcome == Outcome::Created));
}

#[tokio::test]
async fn dev_seed_refused_in_production_and_creates_user_token_org_repo() {
    assert!(matches!(DevAuthorization::check(Environment::Production), Err(SetupError::Refused(_))));
    assert!(matches!(DevAuthorization::check(Environment::Staging), Err(SetupError::Refused(_))));

    let t = tempfile::tempdir().unwrap();
    let git_root = t.path().join("repos");
    std::fs::create_dir_all(&git_root).unwrap();
    let w = World::new();
    let tokens = MemTokenStore::new();
    let repos = MemRepoStore::new();
    let creator = UserRowThenOrg { users: &w.users, orgs: &w.orgs };
    let auth = DevAuthorization::check(Environment::Development).unwrap();

    let seed = dev::seed_dev(&auth, &w.users, &w.orgs, &creator, &tokens, &repos, &git_root, NOW).await.unwrap();
    assert!(seed.token.raw.starts_with("ghp_"));
    assert_ne!(seed.token.raw, "ghp_MonalisaTheOctoPatMonalisaTheOctoPat");
    assert!(!format!("{:?}", seed.token).contains(&seed.token.raw));
    assert!(seed.reports.iter().all(|r| !r.detail.contains(&seed.token.raw)));
    let stored = tokens.find_by_hash(&hash_token(&seed.token.raw)).unwrap().unwrap();
    assert_eq!(stored.actor_id, seed.user.0);
    assert_ne!(stored.hashed_token, seed.token.raw);
    let TokenAccess::Scopes(scopes) = &stored.access else { panic!("scopes") };
    assert!(scopes.iter().any(|s| s == "repo") && !scopes.iter().any(|s| s == "site_admin"));
    assert!(seed.bare_repo.join("HEAD").is_file());
    assert_eq!(repos.get(seed.repo).await.unwrap().unwrap().name, dev::DEV_REPO);

    let again = dev::seed_dev(&auth, &w.users, &w.orgs, &creator, &tokens, &repos, &git_root, NOW).await.unwrap();
    assert_eq!(again.repo, seed.repo);
    assert_ne!(again.token.raw, seed.token.raw);
    for r in again.reports.iter().filter(|r| r.step != "dev token") {
        assert_eq!(r.outcome, Outcome::Unchanged, "{r}");
    }
}

#[tokio::test]
async fn role_reconcile_purges_but_keeps_out_of_scope_and_refuses_target_type_changes() {
    let store = MemRoleStore::new();
    let stale = store.create_role("stale_role").await.unwrap();
    store.add_permission(stale, "x").await.unwrap();
    store.create_role("custom_copilot_reader").await.unwrap();
    let read = store.create_role("read").await.unwrap();
    store.add_permission(read, "obsolete_permission").await.unwrap();

    const DEFS: &[RoleDef] = &[
        RoleDef { name: "read", base: None, target_type: Some("Repository"), permissions: &["read_repo"] },
        RoleDef { name: "triage", base: Some("read"), target_type: Some("Repository"), permissions: &[] },
    ];
    let r = reconcile(&store, DEFS, &["custom_copilot_reader"]).await.unwrap();
    assert_eq!(r.outcome, Outcome::Updated);
    let names: Vec<String> = store.preset_roles().await.unwrap().into_iter().map(|r| r.name).collect();
    assert_eq!(names, ["custom_copilot_reader", "read", "triage"]);
    let read_role = store.preset_roles().await.unwrap().into_iter().find(|r| r.name == "read").unwrap();
    assert_eq!(read_role.permissions, ["read_repo"]);
    assert_eq!(reconcile(&store, DEFS, &["custom_copilot_reader"]).await.unwrap().outcome, Outcome::Unchanged);

    const MOVED: &[RoleDef] = &[
        RoleDef { name: "read", base: None, target_type: Some("Organization"), permissions: &["read_repo"] },
        RoleDef { name: "triage", base: Some("read"), target_type: Some("Repository"), permissions: &[] },
    ];
    assert!(matches!(reconcile(&store, MOVED, &[]).await, Err(SetupError::Conflict(_))));
}
