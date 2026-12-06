//! Accounts, apps, credentials and site-wide endpoints: accounts, apps,
//! oauth, keys, meta, billing, audit, moderation, gists, sso, scim.
//!
//! Users are one set of rows: [`users::CoreUsers`] puts the users domain's
//! `UserStore` over the core accounts (which the URL rewrite and the
//! repository endpoints read), and every crate's user port goes through it.
//! Organizations and teams are the core `MemOrgStore`, grants and
//! repositories the core ability and repository stores, tokens the core
//! token store. Within the group: one audit log (audit reads, sso and scim
//! record), one set of SSO identity stores (sso and scim), one block store
//! (moderation and gists).
//!
//! Mounted: accounts, apps, audit, billing, gists, keys, meta, moderation,
//! oauth, scim, sso.
//!
//! Held back: meta's `POST /markdown` and `POST /markdown/raw` (see
//! [`meta`]). Each submodule documents its wiring and what fails closed.
//!
//! The endpoint crates re-export the domain crates their backend traits
//! name (`gitvault_users`, `gitvault_apps`, ...), which this crate does not
//! depend on directly.

pub mod accounts;
pub mod apps;
pub mod audit;
pub mod billing;
pub mod gists;
pub mod keys;
pub mod meta;
pub mod moderation;
pub mod oauth;
pub mod scim;
pub mod sso;
pub mod users;

use std::sync::Arc;

use axum::http::Method;
use axum::Router;
use serde_json::Value;

use gitvault_api_audit::gitvault_audit::MemAuditLog;

use crate::state::{Core, Full};

pub struct Stores {
    pub accounts: accounts::Stores,
    pub apps: apps::Stores,
    pub audit: audit::Stores,
    pub billing: billing::Stores,
    pub gists: gists::Stores,
    pub keys: keys::Stores,
    pub meta: meta::Stores,
    pub moderation: moderation::Stores,
    pub oauth: oauth::Stores,
    pub scim: scim::Stores,
    pub sso: sso::Stores,
    /// The audit log: audit reads it, sso and scim record into it.
    pub audit_log: MemAuditLog,
}

impl Stores {
    pub fn new(core: &Arc<Core>) -> Self {
        let accounts = accounts::Stores::new(core);
        let moderation = moderation::Stores::new(core, &accounts);
        Stores {
            apps: apps::Stores::new(core, &accounts),
            gists: gists::Stores::new(core, &accounts, &moderation),
            audit: audit::Stores::default(),
            billing: billing::Stores::new(core),
            keys: keys::Stores::new(core, &accounts),
            meta: meta::Stores::new(core),
            moderation,
            oauth: oauth::Stores::new(core, &accounts),
            scim: scim::Stores::default(),
            sso: sso::Stores::new(core, &accounts),
            audit_log: MemAuditLog::default(),
            accounts,
        }
    }
}

pub fn routes() -> Router<Arc<Full>> {
    Router::new()
        .merge(accounts::routes())
        .merge(apps::routes())
        .merge(audit::routes())
        .merge(billing::routes())
        .merge(gists::routes())
        .merge(keys::routes())
        .merge(meta::routes())
        .merge(moderation::routes())
        .merge(oauth::routes())
        .merge(scim::routes())
        .merge(sso::routes())
}

/// Paths whose handlers authenticate on their own (the auth middleware
/// lets them through): the app JWT routes, the OAuth routes.
pub fn skip_auth(path: &str) -> bool {
    gitvault_api_apps::is_jwt_route(path) || gitvault_api_oauth::is_oauth_route(path)
}

/// Mutating-verb paths that change no state (allowed when ephemeral writes
/// are off): oauth's check-token, `POST /applications/{client_id}/token`
/// (applications.rb:43-53), which only reads the token.
pub fn write_exempt(method: &Method, path: &str) -> bool {
    let segs: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    *method == Method::POST && matches!(segs.as_slice(), ["applications", id, "token"] if !id.is_empty())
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
