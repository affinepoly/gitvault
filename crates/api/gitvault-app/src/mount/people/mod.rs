//! Accounts, apps, credentials and site-wide endpoints: accounts, apps,
//! oauth, keys, meta, billing, audit, moderation, gists, sso, scim.
//!
//! Users are one set of rows: [`users::CoreUsers`] puts the users domain's
//! `UserStore` over the core accounts (which the URL rewrite and the
//! repository endpoints read), and every crate's user port goes through it.
//! Organizations and teams are the core `MemOrgStore`, tokens the core
//! token store.
//!
//! Mounted: accounts, meta (without `POST /markdown[/raw]`).
//!
//! Held back: see each submodule.

pub mod accounts;
pub mod meta;
pub mod users;

use std::sync::Arc;

use axum::http::Method;
use axum::Router;
use serde_json::Value;

use crate::state::{Core, Full};

// Crates of this group not mounted yet (remove each line when mounting).
use gitvault_api_apps as _;
use gitvault_api_oauth as _;
use gitvault_api_keys as _;
use gitvault_api_billing as _;
use gitvault_api_audit as _;
use gitvault_api_moderation as _;
use gitvault_api_gists as _;
use gitvault_api_sso as _;
use gitvault_api_scim as _;

pub struct Stores {
    pub accounts: accounts::Stores,
    pub meta: meta::Stores,
}

impl Stores {
    pub fn new(core: &Arc<Core>) -> Self {
        Stores { accounts: accounts::Stores::new(core), meta: meta::Stores::new(core) }
    }
}

pub fn routes() -> Router<Arc<Full>> {
    Router::new().merge(accounts::routes()).merge(meta::routes())
}

/// Paths whose handlers authenticate on their own (the auth middleware
/// lets them through): the app JWT routes, the OAuth routes.
pub fn skip_auth(_path: &str) -> bool {
    false
}

/// Mutating-verb paths that change no state (allowed when ephemeral writes
/// are off).
pub fn write_exempt(_method: &Method, _path: &str) -> bool {
    false
}

/// `simple_user_hash(user)` for user id `id` (accounts' serializer over the
/// core accounts), `null` when unknown. Every crate's user rendering should
/// go through this.
pub fn simple_user_json(full: &Full, id: u64) -> Value {
    match full.people.accounts.users.store.user_now(id) {
        Some(u) => {
            let json = gitvault_api_accounts::simple_user(&full.people.accounts.config.urls, &u).to_json();
            serde_json::from_str(&json).unwrap_or(Value::Null)
        }
        None => Value::Null,
    }
}
