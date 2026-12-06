//! The admin commands against in-memory stores.

use std::collections::HashMap;
use std::path::Path;

use gitvault_admin::config::Config;
use gitvault_admin::{parse_args, Command, MemoryBackend};
use gitvault_auth::{hash_token, TokenStore};
use gitvault_setup::SetupError;
use gitvault_users::UserStore;

fn cfg(env: &str, root: &Path, extra: &[(&str, &str)]) -> Result<Config, gitvault_admin::config::ConfigError> {
    let schemas = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../schemas");
    let mut m: HashMap<String, String> = HashMap::from([
        ("GITVAULT_ENV".into(), env.into()),
        ("GITVAULT_GIT_ROOT".into(), root.join("repos").to_string_lossy().into_owned()),
        ("GITVAULT_SCHEMAS_DIR".into(), schemas.to_string_lossy().into_owned()),
    ]);
    for (k, v) in extra {
        m.insert(k.to_string(), v.to_string());
    }
    Config::from_lookup(|k| m.get(k).cloned())
}

fn args(s: &str) -> Vec<String> {
    s.split_whitespace().map(String::from).collect()
}

async fn run(b: &MemoryBackend, cmd: &str, c: &Config) -> Result<String, SetupError> {
    let mut out = Vec::new();
    b.execute(&parse_args(&args(cmd)).unwrap(), c, &mut out).await?;
    Ok(String::from_utf8(out).unwrap())
}

#[test]
fn argument_parsing() {
    assert_eq!(parse_args(&args("setup --dev --reset")).unwrap(), Command::Setup { reset: true, dev: true });
    assert_eq!(parse_args(&args("migrate")).unwrap(), Command::Migrate { reset: false });
    assert_eq!(parse_args(&args("migrate --reset")).unwrap(), Command::Migrate { reset: true });
    assert!(parse_args(&args("migrate --force")).is_err());
    assert!(parse_args(&args("migrate now")).is_err());
    assert!(parse_args(&args("setup --password=x")).is_err());
    assert!(parse_args(&args("create-admin alice")).is_err());
    assert!(parse_args(&args("create-admin alice a@example.com --token x")).is_err());
    assert!(parse_args(&[]).is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn setup_twice_then_dev_seed() {
    let t = tempfile::tempdir().unwrap();
    let c = cfg("development", t.path(), &[("GITVAULT_INITIAL_ADMINS", "alice:alice@example.com")]).unwrap();
    let b = MemoryBackend::default();

    let first = run(&b, "setup", &c).await.unwrap();
    assert!(first.contains("ghost user: created"), "{first}");
    assert!(first.contains("admin @alice: created"));
    assert!(first.contains("migrate usersd (usersd): created"));
    let second = run(&b, "setup", &c).await.unwrap();
    assert!(!second.contains(": created") && !second.contains(": updated"), "{second}");

    let out = run(&b, "setup --dev", &c).await.unwrap();
    let token = out.lines().last().unwrap().trim();
    assert!(token.starts_with("ghp_"));
    assert_eq!(out.matches(token).count(), 1, "the token is printed exactly once");
    let stored = b.tokens.find_by_hash(&hash_token(token)).unwrap().unwrap();
    let mona = b.users.find_by_login("monalisa").await.unwrap().unwrap();
    assert_eq!(stored.actor_id, mona.id.0);

    let out = run(&b, "create-admin carol carol@example.com", &c).await.unwrap();
    assert!(out.contains("admin @carol: created"));
    assert!(b.users.find_by_login("carol").await.unwrap().unwrap().site_admin);
}

#[tokio::test(flavor = "multi_thread")]
async fn reset_and_dev_refused_in_production_before_any_write() {
    let t = tempfile::tempdir().unwrap();
    // Production requires MySQL in config; build a dev config and switch the
    // environment so the guard itself is exercised.
    let mut c = cfg("development", t.path(), &[]).unwrap();
    c.environment = gitvault_setup::Environment::Production;
    let b = MemoryBackend::default();
    assert!(matches!(run(&b, "setup --reset", &c).await, Err(SetupError::Refused(_))));
    assert!(matches!(run(&b, "setup --dev", &c).await, Err(SetupError::Refused(_))));
    assert!(matches!(run(&b, "migrate --reset", &c).await, Err(SetupError::Refused(_))));
    assert!(b.users.find_by_login("ghost").await.unwrap().is_none());
    assert!(b.migrations.applied_files("usersd").is_empty());

    c.environment = gitvault_setup::Environment::Staging;
    assert!(matches!(run(&b, "setup --reset", &c).await, Err(SetupError::Refused(_))));

    c.environment = gitvault_setup::Environment::Development;
    run(&b, "setup", &c).await.unwrap();
    let out = run(&b, "setup --reset", &c).await.unwrap();
    assert!(out.contains("reset usersd: updated"));
    let out = run(&b, "migrate --reset", &c).await.unwrap();
    assert!(out.contains("reset usersd: updated"), "{out}");
}

#[test]
fn production_config_without_mysql_is_refused() {
    let t = tempfile::tempdir().unwrap();
    assert_eq!(cfg("production", t.path(), &[]).unwrap_err().variable, "GITVAULT_MYSQL_URL");
}
