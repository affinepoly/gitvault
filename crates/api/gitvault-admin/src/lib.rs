//! `gitvault-admin`: first-run setup, migrations and admin creation over
//! [`gitvault_setup`].
//!
//! ```text
//! gitvault-admin setup [--reset] [--dev]
//! gitvault-admin migrate
//! gitvault-admin create-admin <login> <email>
//! gitvault-admin secrets keygen <dir>
//! gitvault-admin secrets reencrypt [--dry-run]
//! ```
//!
//! Settings come from the environment ([`config`]). No command takes a
//! secret on the command line.

pub mod config;
pub mod secrets;

use std::io::Write;

use gitvault_auth::{MemTokenStore, TokenStore};
use gitvault_orgs::{MemOrgStore, OrgStore};
use gitvault_repos::memory::MemRepoStore;
use gitvault_repos::store::RepoStore;
use gitvault_setup::accounts::{self, AdminPolicy, InitialAdmin};
use gitvault_setup::memory::{MemMigrations, MemOauthAppStore, MemProductUuidStore, MemRoleStore};
use gitvault_setup::mysql::{MysqlMigrations, MysqlOauthAppStore, MysqlOrgAccountCreator, MysqlRoleStore};
use gitvault_setup::{
    dev, migrate, run_setup, DevAuthorization, MigrationStore, OauthAppStore, OrgAccountCreator, Ports,
    ProductUuidStore, ResetAuthorization, RoleStore, SetupConfig, SetupError, UserRowThenOrg,
};
use gitvault_signin::{HashCost, MemSignInStore, PasswordHasher, SignInStore};
use gitvault_users::{MemUserStore, UserStore};

use config::Config;

pub const USAGE: &str = "usage:
  gitvault-admin setup [--reset] [--dev]   migrate, then create system accounts, apps, roles
  gitvault-admin migrate [--reset]         apply pending schema migrations (--reset drops every table first;
                                           development and test only)
  gitvault-admin create-admin <login> <email>
  gitvault-admin secrets keygen <dir>      add a key for secrets at rest (newest key encrypts)
  gitvault-admin secrets reencrypt [--dry-run]
                                           rewrite secret columns under the newest key
                                           (key ring from GITVAULT_SECRETS_KEYRING)
Settings are read from the environment; see the config module docs.";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    Setup { reset: bool, dev: bool },
    Migrate { reset: bool },
    CreateAdmin { login: String, email: String },
}

/// Parses argv (without the program name).
pub fn parse_args(args: &[String]) -> Result<Command, String> {
    let (cmd, rest) = args.split_first().ok_or("missing command")?;
    match cmd.as_str() {
        "setup" => {
            let (mut reset, mut dev) = (false, false);
            for a in rest {
                match a.as_str() {
                    "--reset" => reset = true,
                    "--dev" => dev = true,
                    other => return Err(format!("setup: unknown argument {other:?}")),
                }
            }
            Ok(Command::Setup { reset, dev })
        }
        "migrate" => match rest {
            [] => Ok(Command::Migrate { reset: false }),
            [flag] if flag == "--reset" => Ok(Command::Migrate { reset: true }),
            _ => Err("migrate takes only --reset".into()),
        },
        "create-admin" => match rest {
            [login, email] if !login.starts_with('-') && !email.starts_with('-') => {
                Ok(Command::CreateAdmin { login: login.clone(), email: email.clone() })
            }
            _ => Err("create-admin takes exactly <login> <email>".into()),
        },
        other => Err(format!("unknown command {other:?}")),
    }
}

/// Every store a command may touch.
pub struct Stores<'a, U, O, C, A, R, B, M, T: ?Sized, P, S> {
    pub users: &'a U,
    pub orgs: &'a O,
    pub org_creator: &'a C,
    pub apps: &'a A,
    pub roles: &'a R,
    pub products: Option<&'a B>,
    pub migrations: &'a M,
    pub tokens: &'a T,
    pub repos: &'a P,
    /// Password hashes, for the one-time password of `create-admin`.
    pub signin: &'a S,
}

fn io(e: std::io::Error) -> SetupError {
    SetupError::Io(e.to_string())
}

/// Runs one command. Guards (`--reset`, `--dev`) are checked before any write.
pub async fn execute<U, O, C, A, R, B, M, T, P, S>(
    cmd: &Command,
    cfg: &Config,
    s: &Stores<'_, U, O, C, A, R, B, M, T, P, S>,
    out: &mut dyn Write,
) -> Result<(), SetupError>
where
    U: UserStore + Sync,
    O: OrgStore + Sync,
    C: OrgAccountCreator,
    A: OauthAppStore,
    R: RoleStore,
    B: ProductUuidStore,
    M: MigrationStore,
    T: TokenStore + ?Sized,
    P: RepoStore,
    S: SignInStore,
{
    let now = gitvault_setup::now();
    match cmd {
        Command::Migrate { reset } => {
            let reset_auth = if *reset { Some(ResetAuthorization::check(true, cfg.environment)?) } else { None };
            let domains = migrate::load_schemas(&cfg.schemas_dir)?;
            let mut reports = Vec::new();
            if let Some(auth) = &reset_auth {
                reports.extend(migrate::reset(s.migrations, &domains, auth).await?);
            }
            reports.extend(migrate::migrate(s.migrations, &domains).await?);
            for r in reports {
                writeln!(out, "{r}").map_err(io)?;
            }
        }
        Command::CreateAdmin { login, email } => {
            let policy = AdminPolicy::new(cfg.mode, now);
            let admin = InitialAdmin { login: login.clone(), email: email.clone() };
            let r = accounts::ensure_admin(s.users, &policy, &admin).await?;
            writeln!(out, "{r}").map_err(io)?;
            let user = s
                .users
                .find_by_login(login)
                .await?
                .ok_or_else(|| SetupError::Invalid(format!("admin @{login}: not found after creation")))?;
            let initial = InitialPassword::new(cfg.password_pepper.as_ref().map(|p| p.expose().to_vec()));
            match initial.issue(s.signin, user.id.0).await? {
                Some(password) => writeln!(
                    out,
                    "\none-time password for @{login} (shown once, it is not stored; change it after signing in):\n{password}"
                )
                .map_err(io)?,
                None => writeln!(out, "@{login} already has a password; it was left unchanged").map_err(io)?,
            }
        }
        Command::Setup { reset, dev: want_dev } => {
            let reset_auth = if *reset { Some(ResetAuthorization::check(true, cfg.environment)?) } else { None };
            let dev_auth = if *want_dev { Some(DevAuthorization::check(cfg.environment)?) } else { None };
            let domains = migrate::load_schemas(&cfg.schemas_dir)?;
            let mut reports = Vec::new();
            if let Some(auth) = &reset_auth {
                reports.extend(migrate::reset(s.migrations, &domains, auth).await?);
            }
            reports.extend(migrate::migrate(s.migrations, &domains).await?);
            let setup = SetupConfig {
                environment: cfg.environment,
                mode: cfg.mode,
                storage_root: cfg.git_root.clone(),
                staff_user: cfg.staff_user,
                initial_admins: cfg.initial_admins.clone(),
                gist: cfg.gist.clone(),
                now,
            };
            let ports = Ports {
                users: s.users,
                orgs: s.orgs,
                org_creator: s.org_creator,
                apps: s.apps,
                roles: s.roles,
                products: s.products,
            };
            reports.extend(run_setup(&ports, &setup).await?);
            let mut token = None;
            if let Some(auth) = &dev_auth {
                let seed =
                    dev::seed_dev(auth, s.users, s.orgs, s.org_creator, s.tokens, s.repos, &cfg.git_root, now).await?;
                reports.extend(seed.reports);
                token = Some(seed.token);
            }
            for r in &reports {
                writeln!(out, "{r}").map_err(io)?;
            }
            if let Some(t) = token {
                writeln!(out, "\ndevelopment token for @{} (shown once, it is not stored):\n{}", dev::DEV_LOGIN, t.raw)
                    .map_err(io)?;
            }
        }
    }
    Ok(())
}

/// The first password of a new admin, so an install without email can sign in.
///
/// # Note
/// It is set only when the user has no password yet: running `create-admin`
/// again never replaces a password the admin chose.
pub struct InitialPassword {
    hasher: PasswordHasher,
}

impl InitialPassword {
    /// A setter that hashes like the server.
    ///
    /// # Parameters:
    /// - `pepper`: the server's password pepper, if it uses one.
    ///
    /// # Returns
    /// The setter.
    pub fn new(pepper: Option<Vec<u8>>) -> Self {
        Self { hasher: PasswordHasher::new(HashCost::default(), pepper) }
    }

    /// Sets a random password for `user` unless one is already stored.
    ///
    /// # Parameters:
    /// - `store`: the sign-in store the server reads.
    /// - `user`: the user id.
    ///
    /// # Returns
    /// The new password, to show once; `None` when the user already had one.
    ///
    /// # Errors
    /// When the store cannot be read or written, or hashing fails.
    pub async fn issue<S: SignInStore>(&self, store: &S, user: u64) -> Result<Option<String>, SetupError> {
        if store.password_hash(user).await?.is_some() {
            return Ok(None);
        }
        let password = gitvault_signin::secret::SecretToken::generate().raw;
        let hash = self.hasher.hash(&password).ok_or_else(|| SetupError::Invalid("password could not be hashed".into()))?;
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        store.set_password_hash(user, &hash, now).await?;
        Ok(Some(password))
    }
}

/// In-memory stores: nothing persists past the process.
#[derive(Default)]
pub struct MemoryBackend {
    pub users: MemUserStore,
    pub orgs: MemOrgStore,
    pub apps: MemOauthAppStore,
    pub roles: MemRoleStore,
    pub products: MemProductUuidStore,
    pub migrations: MemMigrations,
    pub tokens: MemTokenStore,
    pub repos: MemRepoStore,
    pub signin: MemSignInStore,
}

impl MemoryBackend {
    pub async fn execute(&self, cmd: &Command, cfg: &Config, out: &mut dyn Write) -> Result<(), SetupError> {
        let creator = UserRowThenOrg { users: &self.users, orgs: &self.orgs };
        let stores = Stores {
            users: &self.users,
            orgs: &self.orgs,
            org_creator: &creator,
            apps: &self.apps,
            roles: &self.roles,
            products: Some(&self.products),
            migrations: &self.migrations,
            tokens: &self.tokens,
            repos: &self.repos,
            signin: &self.signin,
        };
        execute(cmd, cfg, &stores, out).await
    }
}

/// MySQL stores, every keyspace in the database of one URL.
pub async fn execute_mysql(cmd: &Command, cfg: &Config, url: &str, out: &mut dyn Write) -> Result<(), SetupError> {
    use gitvault_store_mysql::accounts::{MysqlOrgStore, MysqlUserStore, OrgPools, UserPools};
    use gitvault_store_mysql::credentials::{CredentialPools, MysqlTokenStore};

    // The URL holds a password: connection errors are reported by kind only.
    let pool = gitvault_store_mysql::MysqlConnection::from_env(url)
        .map_err(|e| SetupError::Io(format!("cannot connect to MySQL ({})", error_kind(&e))))?
        .pool(4)
        .await
        .map_err(|e| SetupError::Io(format!("cannot connect to MySQL ({})", error_kind(&e))))?;
    let users = MysqlUserStore::new(UserPools { users: pool.clone(), ballast: pool.clone() });
    let orgs = MysqlOrgStore::new(OrgPools { users: pool.clone(), abilities: pool.clone(), repositories: pool.clone() });
    let creator = MysqlOrgAccountCreator { users_pool: pool.clone(), orgs: &orgs };
    let apps = MysqlOauthAppStore { pool: pool.clone() };
    let roles = MysqlRoleStore { pool: pool.clone() };
    let migrations = MysqlMigrations::single(pool.clone());
    let signin = gitvault_store_mysql::MysqlSignInStore::new(pool.clone());
    let tokens = MysqlTokenStore::new(CredentialPools::single(pool.clone()), tokio::runtime::Handle::current());
    let repos = gitvault_store_mysql::repos::MysqlRepoStore::new(gitvault_store_mysql::repos::Pools {
        repositories: pool.clone(),
        users: pool.clone(),
        configurations: pool.clone(),
        abilities: pool.clone(),
        ballast: pool.clone(),
    });
    let stores = Stores {
        users: &users,
        orgs: &orgs,
        org_creator: &creator,
        apps: &apps,
        roles: &roles,
        products: None::<&MemProductUuidStore>,
        migrations: &migrations,
        tokens: &tokens,
        repos: &repos,
        signin: &signin,
    };
    execute(cmd, cfg, &stores, out).await
}

fn error_kind(e: &sqlx::Error) -> &'static str {
    match e {
        sqlx::Error::Configuration(_) => "invalid URL",
        sqlx::Error::Io(_) => "network error",
        sqlx::Error::Tls(_) => "TLS error",
        sqlx::Error::Database(_) => "rejected by the server",
        sqlx::Error::PoolTimedOut => "timed out",
        _ => "error",
    }
}

