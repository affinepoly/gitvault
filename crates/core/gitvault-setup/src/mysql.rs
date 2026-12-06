//! MySQL adapters for the setup-local ports. Integration tests are
//! `#[ignore]`d and need `GITVAULT_TEST_MYSQL_URL`.
//!
//! - [`MysqlMigrations`]: runs SQL files and tracks them in
//!   `gitvault_schema_migrations`, one table per keyspace pool.
//! - [`MysqlRoleStore`]: `roles` / `role_permissions` / `user_roles`
//!   (`iam_abilities`); preset roles are those with no owner
//!   (`Role.presets`, packages/app_security/app/models/role.rb:178).
//! - [`MysqlOauthAppStore`]: `oauth_applications` (`credentials`). Client
//!   secrets have no table in `schemas/` yet, so `add_client_secret` fails
//!   with `Unsupported`-style storage error.
//! - [`MysqlOrgAccountCreator`]: allocates an account id and lets
//!   `MysqlOrgStore::create_org` insert the `users` row.
//!
//! There is no `billing_product_uuids` table in `schemas/`, so there is no
//! MySQL product store; setup skips that step on MySQL.

use std::collections::BTreeMap;
use std::future::Future;

use gitvault_core::StorageError;
use gitvault_orgs::{OrgId, OrgStore, Organization};
use gitvault_store_mysql::map_error;
use gitvault_store_mysql_accounts::MysqlOrgStore;
use gitvault_users::UserId;
use sqlx::{MySqlPool, Row};

use crate::accounts::OrgAccountCreator;
use crate::apps::{ClientSecretHash, NewOauthApp, OauthApp, OauthAppStore};
use crate::migrate::{AppliedMigration, Migration, MigrationStore};
use crate::outcome::SetupError;
use crate::roles::{PresetRole, RoleStore};

const TRACKING_DDL: &str = "CREATE TABLE IF NOT EXISTS `gitvault_schema_migrations` (\
  `domain` varchar(100) NOT NULL,\
  `filename` varchar(255) NOT NULL,\
  `checksum` char(64) NOT NULL,\
  `applied_at` datetime(6) NOT NULL,\
  PRIMARY KEY (`domain`, `filename`)\
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_520_ci";

/// One pool per keyspace; keyspaces without their own pool use `default`.
#[derive(Clone)]
pub struct MysqlMigrations {
    pub default: MySqlPool,
    pub keyspaces: BTreeMap<String, MySqlPool>,
}

impl MysqlMigrations {
    /// Every keyspace in one database.
    pub fn single(pool: MySqlPool) -> Self {
        Self { default: pool, keyspaces: BTreeMap::new() }
    }

    fn pool(&self, keyspace: &str) -> &MySqlPool {
        self.keyspaces.get(keyspace).unwrap_or(&self.default)
    }
}

fn se(table: &'static str) -> impl Fn(sqlx::Error) -> StorageError {
    move |e| map_error(&e, table)
}

impl MigrationStore for MysqlMigrations {
    fn applied<'a>(&'a self, keyspace: &'a str) -> impl Future<Output = Result<Vec<AppliedMigration>, StorageError>> + Send + 'a {
        async move {
            let pool = self.pool(keyspace);
            sqlx::raw_sql(TRACKING_DDL).execute(pool).await.map_err(se("gitvault_schema_migrations"))?;
            let rows = sqlx::query("SELECT domain, filename, checksum FROM gitvault_schema_migrations ORDER BY domain, filename")
                .fetch_all(pool)
                .await
                .map_err(se("gitvault_schema_migrations"))?;
            rows.iter()
                .map(|r| {
                    Ok(AppliedMigration {
                        domain: r.try_get("domain")?,
                        file: r.try_get("filename")?,
                        checksum: r.try_get("checksum")?,
                    })
                })
                .collect::<Result<_, sqlx::Error>>()
                .map_err(|e| map_error(&e, "gitvault_schema_migrations"))
        }
    }

    /// MySQL DDL is not transactional: a file that fails half way leaves the
    /// statements before the failure applied and the file unrecorded.
    fn apply<'a>(&'a self, keyspace: &'a str, m: &'a Migration) -> impl Future<Output = Result<(), StorageError>> + Send + 'a {
        async move {
            let pool = self.pool(keyspace);
            sqlx::raw_sql(sqlx::AssertSqlSafe(m.sql.clone()))
                .execute(pool)
                .await
                .map_err(|e| StorageError::Other(format!("{}/{}: {}", m.domain, m.file, map_error(&e, "migration").to_string_lossy())))?;
            sqlx::query("INSERT INTO gitvault_schema_migrations (domain, filename, checksum, applied_at) VALUES (?, ?, ?, UTC_TIMESTAMP(6))")
                .bind(&m.domain)
                .bind(&m.file)
                .bind(&m.checksum)
                .execute(pool)
                .await
                .map_err(se("gitvault_schema_migrations"))?;
            Ok(())
        }
    }

    fn drop_all<'a>(&'a self, keyspace: &'a str) -> impl Future<Output = Result<(), StorageError>> + Send + 'a {
        async move {
            let pool = self.pool(keyspace);
            let mut conn = pool.acquire().await.map_err(se("information_schema"))?;
            let tables: Vec<String> = sqlx::query_scalar(
                "SELECT CAST(table_name AS CHAR) FROM information_schema.tables \
                 WHERE table_schema = DATABASE() AND table_type = 'BASE TABLE'",
            )
            .fetch_all(&mut *conn)
            .await
            .map_err(se("information_schema"))?;
            sqlx::raw_sql("SET FOREIGN_KEY_CHECKS = 0").execute(&mut *conn).await.map_err(se("information_schema"))?;
            for t in tables {
                let sql = format!("DROP TABLE `{}`", t.replace('`', "``"));
                sqlx::raw_sql(sqlx::AssertSqlSafe(sql)).execute(&mut *conn).await.map_err(se("information_schema"))?;
            }
            sqlx::raw_sql("SET FOREIGN_KEY_CHECKS = 1").execute(&mut *conn).await.map_err(se("information_schema"))?;
            Ok(())
        }
    }
}

trait Lossy {
    fn to_string_lossy(&self) -> String;
}

impl Lossy for StorageError {
    fn to_string_lossy(&self) -> String {
        match self {
            StorageError::Other(m) => m.clone(),
            other => format!("{other:?}"),
        }
    }
}

/// `iam_abilities` pool.
#[derive(Clone)]
pub struct MysqlRoleStore {
    pub pool: MySqlPool,
}

impl RoleStore for MysqlRoleStore {
    fn preset_roles(&self) -> impl Future<Output = Result<Vec<PresetRole>, StorageError>> + Send + '_ {
        async move {
            let rows = sqlx::query(
                "SELECT id, name, base_role_id, target_type FROM roles \
                 WHERE owner_id IS NULL AND owner_type IS NULL ORDER BY id",
            )
            .fetch_all(&self.pool)
            .await
            .map_err(se("roles"))?;
            let mut roles = Vec::with_capacity(rows.len());
            for r in &rows {
                let name: Vec<u8> = r.try_get("name").map_err(se("roles"))?;
                roles.push(PresetRole {
                    id: r.try_get("id").map_err(se("roles"))?,
                    name: String::from_utf8(name).map_err(|_| StorageError::Other("roles.name is not UTF-8".into()))?,
                    base_role_id: r.try_get("base_role_id").map_err(se("roles"))?,
                    target_type: r.try_get("target_type").map_err(se("roles"))?,
                    permissions: vec![],
                });
            }
            for role in &mut roles {
                role.permissions = sqlx::query_scalar("SELECT action FROM role_permissions WHERE role_id = ? ORDER BY id")
                    .bind(role.id)
                    .fetch_all(&self.pool)
                    .await
                    .map_err(se("role_permissions"))?;
            }
            Ok(roles)
        }
    }

    fn create_role<'a>(&'a self, name: &'a str) -> impl Future<Output = Result<u64, StorageError>> + Send + 'a {
        async move {
            let r = sqlx::query("INSERT INTO roles (name, created_at, updated_at) VALUES (?, UTC_TIMESTAMP(6), UTC_TIMESTAMP(6))")
                .bind(name.as_bytes())
                .execute(&self.pool)
                .await
                .map_err(se("roles"))?;
            Ok(r.last_insert_id())
        }
    }

    /// `has_many :user_roles, :permissions, dependent: :destroy` (role.rb:169-170).
    fn delete_role(&self, id: u64) -> impl Future<Output = Result<(), StorageError>> + Send + '_ {
        async move {
            let mut tx = self.pool.begin().await.map_err(se("roles"))?;
            for sql in [
                "DELETE FROM user_roles WHERE role_id = ?",
                "DELETE FROM role_permissions WHERE role_id = ?",
                "DELETE FROM roles WHERE id = ? AND owner_id IS NULL AND owner_type IS NULL",
            ] {
                sqlx::query(sql).bind(id).execute(&mut *tx).await.map_err(se("roles"))?;
            }
            tx.commit().await.map_err(se("roles"))
        }
    }

    fn set_base_role(&self, id: u64, base: Option<u64>) -> impl Future<Output = Result<(), StorageError>> + Send + '_ {
        async move {
            sqlx::query("UPDATE roles SET base_role_id = ?, updated_at = UTC_TIMESTAMP(6) WHERE id = ?")
                .bind(base)
                .bind(id)
                .execute(&self.pool)
                .await
                .map_err(se("roles"))?;
            Ok(())
        }
    }

    fn set_target_type<'a>(&'a self, id: u64, t: &'a str) -> impl Future<Output = Result<(), StorageError>> + Send + 'a {
        async move {
            sqlx::query("UPDATE roles SET target_type = ?, updated_at = UTC_TIMESTAMP(6) WHERE id = ?")
                .bind(t)
                .bind(id)
                .execute(&self.pool)
                .await
                .map_err(se("roles"))?;
            Ok(())
        }
    }

    fn add_permission<'a>(&'a self, id: u64, action: &'a str) -> impl Future<Output = Result<(), StorageError>> + Send + 'a {
        async move {
            sqlx::query(
                "INSERT INTO role_permissions (role_id, action, created_at, updated_at) \
                 VALUES (?, ?, UTC_TIMESTAMP(6), UTC_TIMESTAMP(6))",
            )
            .bind(id)
            .bind(action)
            .execute(&self.pool)
            .await
            .map_err(se("role_permissions"))?;
            Ok(())
        }
    }

    fn remove_permission<'a>(&'a self, id: u64, action: &'a str) -> impl Future<Output = Result<(), StorageError>> + Send + 'a {
        async move {
            sqlx::query("DELETE FROM role_permissions WHERE role_id = ? AND action = ?")
                .bind(id)
                .bind(action)
                .execute(&self.pool)
                .await
                .map_err(se("role_permissions"))?;
            Ok(())
        }
    }
}

/// `credentials` pool (oauth_applications).
#[derive(Clone)]
pub struct MysqlOauthAppStore {
    pub pool: MySqlPool,
}

impl OauthAppStore for MysqlOauthAppStore {
    fn find_by_key<'a>(&'a self, key: &'a str) -> impl Future<Output = Result<Option<OauthApp>, StorageError>> + Send + 'a {
        async move {
            let row = sqlx::query(
                "SELECT id, name, user_id, url, callback_url, `key`, domain, device_flow_enabled \
                 FROM oauth_applications WHERE `key` = ?",
            )
            .bind(key)
            .fetch_optional(&self.pool)
            .await
            .map_err(se("oauth_applications"))?;
            let Some(r) = row else { return Ok(None) };
            let get = |e: sqlx::Error| map_error(&e, "oauth_applications");
            Ok(Some(OauthApp {
                id: r.try_get("id").map_err(get)?,
                app: NewOauthApp {
                    name: r.try_get::<Option<String>, _>("name").map_err(get)?.unwrap_or_default(),
                    owner_id: r.try_get::<Option<u64>, _>("user_id").map_err(get)?.unwrap_or_default(),
                    url: r.try_get::<Option<String>, _>("url").map_err(get)?.unwrap_or_default(),
                    callback_url: r.try_get::<Option<String>, _>("callback_url").map_err(get)?.unwrap_or_default(),
                    key: r.try_get::<Option<String>, _>("key").map_err(get)?.unwrap_or_default(),
                    domain: r.try_get("domain").map_err(get)?,
                    device_flow_enabled: r.try_get("device_flow_enabled").map_err(get)?,
                },
            }))
        }
    }

    fn create<'a>(&'a self, app: &'a NewOauthApp) -> impl Future<Output = Result<u64, StorageError>> + Send + 'a {
        async move {
            let r = sqlx::query(
                "INSERT INTO oauth_applications (name, url, callback_url, `key`, user_id, domain, device_flow_enabled, \
                 created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?, ?, UTC_TIMESTAMP(), UTC_TIMESTAMP())",
            )
            .bind(&app.name)
            .bind(&app.url)
            .bind(&app.callback_url)
            .bind(&app.key)
            .bind(app.owner_id)
            .bind(&app.domain)
            .bind(app.device_flow_enabled)
            .execute(&self.pool)
            .await
            .map_err(se("oauth_applications"))?;
            Ok(r.last_insert_id())
        }
    }

    fn add_client_secret<'a>(&'a self, _app_id: u64, _secret: &'a ClientSecretHash) -> impl Future<Output = Result<(), StorageError>> + Send + 'a {
        std::future::ready(Err(StorageError::Other(
            "oauth_application_client_secrets has no table in schemas/ yet".into(),
        )))
    }
}

/// Allocates `MAX(users.id) + 1` and lets the org adapter insert the row.
/// Setup runs once, so the race with concurrent signups is handled by retry
/// on a conflict, not by a sequence.
pub struct MysqlOrgAccountCreator<'a> {
    pub users_pool: MySqlPool,
    pub orgs: &'a MysqlOrgStore,
}

impl OrgAccountCreator for MysqlOrgAccountCreator<'_> {
    fn create_org_account<'a>(&'a self, login: &'a str, owner: UserId) -> impl Future<Output = Result<u64, SetupError>> + Send + 'a {
        async move {
            for _ in 0..3 {
                let next: u64 = sqlx::query_scalar("SELECT CAST(COALESCE(MAX(id), 0) + 1 AS UNSIGNED) FROM users")
                    .fetch_one(&self.users_pool)
                    .await
                    .map_err(se("users"))?;
                let org = Organization::new(OrgId(next), login, gitvault_orgs::UserId(owner.0));
                match self.orgs.create_org(&org).await {
                    Ok(()) => return Ok(next),
                    Err(gitvault_orgs::OrgError::Storage(StorageError::Conflict { .. })) => {
                        let taken: Option<u64> = sqlx::query_scalar("SELECT id FROM users WHERE login = ?")
                            .bind(login)
                            .fetch_optional(&self.users_pool)
                            .await
                            .map_err(se("users"))?;
                        if taken.is_some() {
                            return Err(SetupError::Conflict(format!("login {login} is taken")));
                        }
                    }
                    Err(e) => return Err(e.into()),
                }
            }
            Err(SetupError::Conflict(format!("could not allocate an id for {login}")))
        }
    }
}
