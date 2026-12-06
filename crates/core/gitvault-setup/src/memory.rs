//! In-memory adapters for the setup ports, for tests and store-less runs.

use std::collections::BTreeMap;
use std::future::{ready, Future};
use std::sync::Mutex;

use gitvault_core::StorageError;

use crate::apps::{ClientSecretHash, NewOauthApp, OauthApp, OauthAppStore};
use crate::billing::{ProductUuidDef, ProductUuidStore};
use crate::migrate::{AppliedMigration, Migration, MigrationStore};
use crate::roles::{PresetRole, RoleStore};

/// Records applied migrations per keyspace; does not execute SQL.
#[derive(Default)]
pub struct MemMigrations {
    state: Mutex<BTreeMap<String, Vec<AppliedMigration>>>,
}

impl MemMigrations {
    pub fn new() -> Self {
        Self::default()
    }

    /// Every applied file of a keyspace, in apply order.
    pub fn applied_files(&self, keyspace: &str) -> Vec<String> {
        let s = self.state.lock().unwrap();
        s.get(keyspace).map(|v| v.iter().map(|a| format!("{}/{}", a.domain, a.file)).collect()).unwrap_or_default()
    }
}

impl MigrationStore for MemMigrations {
    fn applied<'a>(&'a self, keyspace: &'a str) -> impl Future<Output = Result<Vec<AppliedMigration>, StorageError>> + Send + 'a {
        ready(Ok(self.state.lock().unwrap().get(keyspace).cloned().unwrap_or_default()))
    }

    fn apply<'a>(&'a self, keyspace: &'a str, m: &'a Migration) -> impl Future<Output = Result<(), StorageError>> + Send + 'a {
        let mut s = self.state.lock().unwrap();
        let list = s.entry(keyspace.to_owned()).or_default();
        let r = if list.iter().any(|a| a.domain == m.domain && a.file == m.file) {
            Err(StorageError::Conflict { table: "gitvault_schema_migrations" })
        } else {
            list.push(AppliedMigration { domain: m.domain.clone(), file: m.file.clone(), checksum: m.checksum.clone() });
            Ok(())
        };
        ready(r)
    }

    fn drop_all<'a>(&'a self, keyspace: &'a str) -> impl Future<Output = Result<(), StorageError>> + Send + 'a {
        self.state.lock().unwrap().remove(keyspace);
        ready(Ok(()))
    }
}

#[derive(Default)]
struct RoleState {
    next: u64,
    roles: BTreeMap<u64, PresetRole>,
}

#[derive(Default)]
pub struct MemRoleStore {
    state: Mutex<RoleState>,
}

impl MemRoleStore {
    pub fn new() -> Self {
        Self::default()
    }

    fn with<T>(&self, f: impl FnOnce(&mut RoleState) -> Result<T, StorageError>) -> impl Future<Output = Result<T, StorageError>> + Send
    where
        T: Send,
    {
        ready(f(&mut self.state.lock().unwrap()))
    }
}

fn role(s: &mut RoleState, id: u64) -> Result<&mut PresetRole, StorageError> {
    s.roles.get_mut(&id).ok_or_else(|| StorageError::Other(format!("no role {id}")))
}

impl RoleStore for MemRoleStore {
    fn preset_roles(&self) -> impl Future<Output = Result<Vec<PresetRole>, StorageError>> + Send + '_ {
        self.with(|s| Ok(s.roles.values().cloned().collect()))
    }

    fn create_role<'a>(&'a self, name: &'a str) -> impl Future<Output = Result<u64, StorageError>> + Send + 'a {
        self.with(move |s| {
            if s.roles.values().any(|r| r.name == name) {
                return Err(StorageError::Conflict { table: "roles" });
            }
            s.next += 1;
            let id = s.next;
            s.roles.insert(id, PresetRole { id, name: name.into(), base_role_id: None, target_type: None, permissions: vec![] });
            Ok(id)
        })
    }

    fn delete_role(&self, id: u64) -> impl Future<Output = Result<(), StorageError>> + Send + '_ {
        self.with(move |s| {
            s.roles.remove(&id);
            Ok(())
        })
    }

    fn set_base_role(&self, id: u64, base: Option<u64>) -> impl Future<Output = Result<(), StorageError>> + Send + '_ {
        self.with(move |s| {
            role(s, id)?.base_role_id = base;
            Ok(())
        })
    }

    fn set_target_type<'a>(&'a self, id: u64, t: &'a str) -> impl Future<Output = Result<(), StorageError>> + Send + 'a {
        self.with(move |s| {
            role(s, id)?.target_type = Some(t.into());
            Ok(())
        })
    }

    fn add_permission<'a>(&'a self, id: u64, action: &'a str) -> impl Future<Output = Result<(), StorageError>> + Send + 'a {
        self.with(move |s| {
            let r = role(s, id)?;
            if !r.permissions.iter().any(|p| p == action) {
                r.permissions.push(action.into());
            }
            Ok(())
        })
    }

    fn remove_permission<'a>(&'a self, id: u64, action: &'a str) -> impl Future<Output = Result<(), StorageError>> + Send + 'a {
        self.with(move |s| {
            role(s, id)?.permissions.retain(|p| p != action);
            Ok(())
        })
    }
}

#[derive(Default)]
pub struct MemOauthAppStore {
    apps: Mutex<Vec<OauthApp>>,
    secrets: Mutex<Vec<(u64, ClientSecretHash)>>,
}

impl MemOauthAppStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn all(&self) -> Vec<OauthApp> {
        self.apps.lock().unwrap().clone()
    }

    pub fn secrets_of(&self, app_id: u64) -> Vec<ClientSecretHash> {
        self.secrets.lock().unwrap().iter().filter(|(id, _)| *id == app_id).map(|(_, s)| s.clone()).collect()
    }
}

impl OauthAppStore for MemOauthAppStore {
    fn find_by_key<'a>(&'a self, key: &'a str) -> impl Future<Output = Result<Option<OauthApp>, StorageError>> + Send + 'a {
        ready(Ok(self.apps.lock().unwrap().iter().find(|a| a.app.key == key).cloned()))
    }

    fn create<'a>(&'a self, app: &'a NewOauthApp) -> impl Future<Output = Result<u64, StorageError>> + Send + 'a {
        let mut apps = self.apps.lock().unwrap();
        let r = if apps.iter().any(|a| a.app.key == app.key) {
            Err(StorageError::Conflict { table: "oauth_applications" })
        } else {
            let id = apps.len() as u64 + 1;
            apps.push(OauthApp { id, app: app.clone() });
            Ok(id)
        };
        ready(r)
    }

    fn add_client_secret<'a>(&'a self, app_id: u64, secret: &'a ClientSecretHash) -> impl Future<Output = Result<(), StorageError>> + Send + 'a {
        self.secrets.lock().unwrap().push((app_id, secret.clone()));
        ready(Ok(()))
    }
}

#[derive(Default)]
pub struct MemProductUuidStore {
    rows: Mutex<Vec<ProductUuidDef>>,
}

impl MemProductUuidStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.rows.lock().unwrap().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl ProductUuidStore for MemProductUuidStore {
    fn exists<'a>(&'a self, rate_plan_id: &'a str) -> impl Future<Output = Result<bool, StorageError>> + Send + 'a {
        let rows = self.rows.lock().unwrap();
        ready(Ok(rows.iter().any(|r| r.zuora_product_rate_plan_id.eq_ignore_ascii_case(rate_plan_id))))
    }

    fn insert<'a>(&'a self, def: &'a ProductUuidDef) -> impl Future<Output = Result<(), StorageError>> + Send + 'a {
        let mut rows = self.rows.lock().unwrap();
        let r = if rows.iter().any(|r| r.zuora_product_rate_plan_id.eq_ignore_ascii_case(def.zuora_product_rate_plan_id)) {
            Err(StorageError::Conflict { table: "billing_product_uuids" })
        } else {
            rows.push(*def);
            Ok(())
        };
        ready(r)
    }
}
