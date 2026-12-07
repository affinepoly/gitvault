//! Which store backs each domain: in memory, or MySQL (roadmap item 1).
//!
//! [`Persistence`] is the selection: without a pool every domain is in
//! memory; with one, every domain in [`Domain::ALL`] whose adapter is wired
//! persists. Every legacy keyspace is one database here (each adapter's
//! `*Pools` gets the same pool), which is how a single-database deployment
//! runs.

use std::path::Path;
use std::sync::Arc;

use gitvault_api::app::Stores;
use gitvault_api::stores::{AnyAbilities, AnyAccounts, AnyOrgs, AnyReconcile, AnyRepos, AnyTokens, AnyTx, GitHeads};
use gitvault_store_mysql::accounts::{AbilityPools, MysqlAbilityStore, MysqlOrgStore, MysqlUserStore, OrgPools, UserPools};
use gitvault_store_mysql::credentials::{CredentialPools, MysqlTokenStore};
use gitvault_store_mysql::jobs::MysqlReconcileQueue;
use gitvault_store_mysql::repos::{MysqlAccounts, MysqlRepoStore, Pools};
use gitvault_store_mysql::MysqlTransactional;
use sqlx::MySqlPool;

/// Where a domain's data lives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backend {
    /// Lost on exit.
    Memory,
    /// Persisted in the MySQL database.
    Mysql,
}

/// One domain of the application with a store.
#[derive(Clone, Copy, Debug)]
pub struct Domain {
    /// The name the server logs.
    pub name: &'static str,
    /// A MySQL adapter is wired for it.
    pub mysql: bool,
    /// The core write flows depend on it: while it is in memory, mutating
    /// requests need `GITVAULT_ALLOW_EPHEMERAL_WRITES`.
    pub write_path: bool,
}

impl Domain {
    const fn new(name: &'static str, mysql: bool, write_path: bool) -> Self {
        Self { name, mysql, write_path }
    }

    /// Every domain with a store, in the order the server logs them.
    pub const ALL: &'static [Domain] = &[
        Domain::new("repositories", true, true),
        Domain::new("repository settings (discussions, merge settings)", true, true),
        Domain::new("accounts (users, organizations, emails)", true, true),
        Domain::new("abilities (collaborators, org roles, teams)", true, true),
        Domain::new("tokens (OAuth and personal access tokens)", true, true),
        Domain::new("sign-in (passwords, sessions, two-factor, passkeys)", true, true),
        Domain::new("ref history and outbox", true, true),
        Domain::new("reconcile queue", true, true),
        Domain::new("issues (labels, milestones, assignees)", true, true),
        Domain::new("timeline (comments, reactions, events)", true, true),
        Domain::new("branch protections", true, true),
        Domain::new("rulesets", true, true),
        Domain::new("pull requests and reviews", true, true),
        Domain::new("review comments", true, true),
        Domain::new("commit comments", true, true),
        Domain::new("checks, statuses and deployments", true, true),
        Domain::new("apps and installations", false, false),
        Domain::new("webhooks (hooks, delivery queue and log)", true, true),
        Domain::new("notifications (subscriptions, watching, inbox)", true, true),
        Domain::new("releases and release assets (content under GITVAULT_LFS_ROOT)", true, true),
        Domain::new("gists", false, false),
        Domain::new("repository admin (deploy keys, stars, topics, autolinks, invitations)", true, true),
        Domain::new("git LFS objects and locks (content under GITVAULT_LFS_ROOT)", true, true),
        Domain::new("discussions", false, false),
        Domain::new("projects", false, false),
        Domain::new("packages", false, false),
        Domain::new("pages (sites, builds, deployments, build queue, deployment statuses; built files under the Pages root)", true, true),
        Domain::new("wikis", false, false),
        Domain::new("actions", false, false),
        Domain::new("activity events", false, false),
        Domain::new("audit log", false, false),
        Domain::new("billing", false, false),
        Domain::new("keys (SSH, GPG)", false, false),
        Domain::new("search index", false, false),
        Domain::new("security", false, false),
        Domain::new("moderation (blocks, interaction limits)", false, false),
        Domain::new("migrations", false, false),
        Domain::new("sso and scim (SAML providers, identities, groups, credential authorizations, sessions)", true, true),
    ];
}

/// The MySQL pool of the mounted crates' stores, for
/// [`crate::Full::with_persistence`].
#[derive(Clone)]
pub struct MysqlCollab {
    /// The application database.
    pub pool: MySqlPool,
}

/// The store selection: in memory, or over one MySQL pool.
#[derive(Clone, Default)]
pub struct Persistence {
    pool: Option<MySqlPool>,
    /// Encrypts secrets at rest (hook config); `None`: a process-local key.
    codec: Option<std::sync::Arc<gitvault_secrets::AeadCodec>>,
}

impl Persistence {
    /// Every domain in memory.
    ///
    /// # Returns
    /// The in-memory selection.
    pub fn memory() -> Self {
        Self { pool: None, codec: None }
    }

    /// Connects to MySQL.
    ///
    /// # Parameters:
    /// - `url`: the connection URL (it holds a password: it is never logged).
    ///
    /// # Returns
    /// Ok() and the MySQL selection on success, Err() otherwise.
    ///
    /// # Errors
    /// When the database cannot be reached or refuses the login. The message
    /// names the kind of failure only, never the URL.
    pub async fn connect(url: &str) -> Result<Self, String> {
        let pool = gitvault_store_mysql::MysqlConnection::from_env(url)
            .map_err(|e| format!("cannot connect to MySQL ({})", Self::error_kind(&e)))?
            .pool(16)
            .await
            .map_err(|e| format!("cannot connect to MySQL ({})", Self::error_kind(&e)))?;
        Ok(Self { pool: Some(pool), codec: None })
    }

    /// Over an existing pool (tests).
    ///
    /// # Parameters:
    /// - `pool`: the application database.
    ///
    /// # Returns
    /// The MySQL selection.
    pub fn with_pool(pool: MySqlPool) -> Self {
        Self { pool: Some(pool), codec: None }
    }

    /// `self` with the codec for secrets at rest (the deployment's key
    /// ring).
    ///
    /// # Parameters:
    /// - `codec`: the codec.
    ///
    /// # Note
    /// Without one, secrets stored on MySQL use a process-local key and do
    /// not decrypt after a restart; the server always sets it.
    ///
    /// # Returns
    /// The selection.
    pub fn with_codec(mut self, codec: std::sync::Arc<gitvault_secrets::AeadCodec>) -> Self {
        self.codec = Some(codec);
        self
    }

    /// The codec for secrets at rest.
    ///
    /// # Returns
    /// The configured codec, or a process-local one.
    pub fn codec(&self) -> std::sync::Arc<gitvault_secrets::AeadCodec> {
        self.codec.clone().unwrap_or_else(|| std::sync::Arc::new(gitvault_secrets::AeadCodec::ephemeral()))
    }

    /// The pool, when on MySQL.
    ///
    /// # Returns
    /// The pool, or `None` in memory.
    pub fn pool(&self) -> Option<&MySqlPool> {
        self.pool.as_ref()
    }

    /// Whether the database has any account (a `users` row).
    ///
    /// # Returns
    /// Ok(false) in memory or on an empty database, Ok(true) when a user
    /// exists, Err() otherwise.
    ///
    /// # Errors
    /// When the query fails (for example, the schema is not migrated).
    pub async fn has_users(&self) -> Result<bool, String> {
        let Some(pool) = &self.pool else { return Ok(false) };
        sqlx::query_scalar::<_, i64>("SELECT EXISTS (SELECT 1 FROM users)")
            .fetch_one(pool)
            .await
            .map(|n| n != 0)
            .map_err(|e| format!("cannot read the users table ({})", Self::error_kind(&e)))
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

    /// The backend of every domain.
    ///
    /// # Returns
    /// Each domain of [`Domain::ALL`] with where its data lives.
    pub fn backends(&self) -> Vec<(Domain, Backend)> {
        let on = self.pool.is_some();
        Domain::ALL.iter().map(|d| (*d, if on && d.mysql { Backend::Mysql } else { Backend::Memory })).collect()
    }

    /// The write-path domains that are in memory.
    ///
    /// # Returns
    /// Their names; empty when every write-path domain persists.
    pub fn ephemeral_write_path(&self) -> Vec<&'static str> {
        self.backends()
            .into_iter()
            .filter(|(d, b)| d.write_path && *b == Backend::Memory)
            .map(|(d, _)| d.name)
            .collect()
    }

    /// The mounted crates' MySQL pool.
    ///
    /// # Returns
    /// The pool wrapper, or `None` in memory.
    pub fn collab(&self) -> Option<MysqlCollab> {
        self.pool.clone().map(|pool| MysqlCollab { pool })
    }

    /// The core stores of `gitvault_api::app::AppState`.
    ///
    /// # Parameters:
    /// - `git_root`: the bare repositories' directory, whose `HEAD` files
    ///   are the default branches.
    ///
    /// # Note
    /// Call it inside the multi-threaded runtime that serves the
    /// application: the synchronous MySQL ports block on it.
    ///
    /// # Returns
    /// The MySQL stores, or the in-memory defaults without a pool.
    pub fn core_stores(&self, git_root: &Path) -> Stores {
        let Some(pool) = &self.pool else { return Stores::default() };
        let repo_pools = Pools {
            repositories: pool.clone(),
            users: pool.clone(),
            configurations: pool.clone(),
            abilities: pool.clone(),
            ballast: pool.clone(),
        };
        Stores {
            tx: AnyTx::Mysql(MysqlTransactional::new(pool.clone())),
            reconcile: AnyReconcile::Mysql(MysqlReconcileQueue::new(pool.clone())),
            repos: AnyRepos::Mysql(MysqlRepoStore::with_default_branches(repo_pools.clone(), GitHeads::new(git_root))),
            abilities: AnyAbilities::Mysql(MysqlAbilityStore::new(AbilityPools {
                abilities: pool.clone(),
                repositories: pool.clone(),
                users: pool.clone(),
                configurations: pool.clone(),
            })),
            accounts: AnyAccounts::Mysql(MysqlAccounts::new(&repo_pools)),
            orgs: AnyOrgs::Mysql(MysqlOrgStore::new(OrgPools {
                users: pool.clone(),
                abilities: pool.clone(),
                repositories: pool.clone(),
            })),
            tokens: AnyTokens::Mysql(MysqlTokenStore::new(
                CredentialPools::single(pool.clone()),
                tokio::runtime::Handle::current(),
            )),
            users: Some(Arc::new(MysqlUserStore::new(UserPools { users: pool.clone(), ballast: pool.clone() }))),
            repo_settings: gitvault_api::stores::AnyRepoSettings::Mysql(
                gitvault_store_mysql::repos::MysqlRepoSettings::new(repo_pools.clone()),
            ),
            releases: gitvault_api::stores::AnyReleases::Mysql(gitvault_store_mysql::releases::MysqlReleaseStore::new(
                pool.clone(),
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn in_memory_every_write_path_domain_is_ephemeral() {
        let p = Persistence::memory();
        assert!(p.backends().iter().all(|(_, b)| *b == Backend::Memory));
        assert_eq!(p.ephemeral_write_path().len(), Domain::ALL.iter().filter(|d| d.write_path).count());
    }

    #[test]
    fn every_write_path_domain_has_a_mysql_adapter() {
        assert!(Domain::ALL.iter().filter(|d| d.write_path).all(|d| d.mysql));
    }
}
