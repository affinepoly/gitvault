//! Startup steps for the store selection: connecting to MySQL, migrating
//! the schema in development, saying where each domain's data lives, and
//! deciding whether the development seed runs.

use std::path::Path;

use gitvault_app::persistence::{Backend, Persistence};
use gitvault_setup::migrate;
use gitvault_setup::mysql::MysqlMigrations;

use crate::config::Config;

/// What the development seed should do on this start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SeedPlan {
    /// No `GITVAULT_DEV_SEED_TOKEN_FILE`.
    Off,
    /// Seed the stores and write the token file.
    Seed,
    /// MySQL already has accounts: leave the data and the token file alone.
    AlreadySeeded,
}

/// The startup steps, over the parsed configuration.
pub struct Startup<'a> {
    cfg: &'a Config,
}

impl<'a> Startup<'a> {
    /// The steps for one configuration.
    ///
    /// # Parameters:
    /// - `cfg`: the server configuration.
    ///
    /// # Returns
    /// The startup steps.
    pub fn new(cfg: &'a Config) -> Self {
        Self { cfg }
    }

    /// Connects to MySQL when a URL is configured.
    ///
    /// # Returns
    /// Ok() and the store selection (in memory without a URL) on success,
    /// Err() otherwise.
    ///
    /// # Errors
    /// When the database cannot be reached. The message never contains the
    /// URL.
    pub async fn persistence(&self) -> Result<Persistence, String> {
        match &self.cfg.mysql_url {
            Some(url) => Persistence::connect(url.expose()).await,
            None => Ok(Persistence::memory()),
        }
    }

    /// Applies pending migrations when `GITVAULT_MIGRATE_ON_START` is set
    /// (development and test only; the configuration enforces it).
    ///
    /// # Parameters:
    /// - `persistence`: the store selection.
    ///
    /// # Returns
    /// Ok() when nothing was asked or every migration applied, Err()
    /// otherwise.
    ///
    /// # Errors
    /// When the schema files cannot be read, an applied migration was
    /// edited (checksum mismatch), or a statement fails.
    pub async fn migrate(&self, persistence: &Persistence) -> Result<(), String> {
        if !self.cfg.migrate_on_start {
            return Ok(());
        }
        let Some(pool) = persistence.pool() else { return Ok(()) };
        let domains = migrate::load_schemas(&self.cfg.schemas_dir).map_err(|e| format!("cannot load schemas: {e}"))?;
        let reports = migrate::migrate(&MysqlMigrations::single(pool.clone()), &domains)
            .await
            .map_err(|e| format!("migration failed: {e}"))?;
        for r in reports {
            eprintln!("gitvault-server: migrate: {r}");
        }
        Ok(())
    }

    /// Prints where each domain's data lives, and which write-path domains
    /// are ephemeral.
    ///
    /// # Parameters:
    /// - `persistence`: the store selection.
    pub fn log_backends(&self, persistence: &Persistence) {
        let backends = persistence.backends();
        let (on, off): (Vec<_>, Vec<_>) = backends.iter().partition(|(_, b)| *b == Backend::Mysql);
        if on.is_empty() {
            eprintln!("gitvault-server: storage: every domain is in memory (lost on exit)");
        } else {
            for (d, _) in &on {
                eprintln!("gitvault-server: storage: {}: MySQL", d.name);
            }
            for (d, _) in &off {
                eprintln!("gitvault-server: storage: {}: in memory (EPHEMERAL, lost on exit)", d.name);
            }
        }
        let ephemeral = persistence.ephemeral_write_path();
        if !ephemeral.is_empty() && persistence.pool().is_some() {
            eprintln!("gitvault-server: storage: ephemeral write-path domains: {}", ephemeral.join(", "));
        }
    }

    /// Whether mutating requests are accepted: always when every
    /// write-path domain persists, otherwise only with
    /// `GITVAULT_ALLOW_EPHEMERAL_WRITES`.
    ///
    /// # Parameters:
    /// - `persistence`: the store selection.
    ///
    /// # Returns
    /// `true` when writes are accepted.
    pub fn writes_allowed(&self, persistence: &Persistence) -> bool {
        self.cfg.allow_ephemeral_writes || persistence.ephemeral_write_path().is_empty()
    }

    /// What the development seed should do.
    ///
    /// # Parameters:
    /// - `persistence`: the store selection.
    ///
    /// # Returns
    /// Ok() and the plan on success, Err() otherwise.
    ///
    /// # Errors
    /// When MySQL cannot be read, or the database is empty but the token
    /// file already exists (seeding would have to overwrite it).
    pub async fn seed_plan(&self, persistence: &Persistence) -> Result<SeedPlan, String> {
        let Some(file) = &self.cfg.dev_seed_token_file else { return Ok(SeedPlan::Off) };
        if persistence.has_users().await? {
            return Ok(SeedPlan::AlreadySeeded);
        }
        if Path::new(file).exists() {
            return Err(format!(
                "{} exists but the database is empty; remove the file to seed again",
                file.display()
            ));
        }
        Ok(SeedPlan::Seed)
    }
}
