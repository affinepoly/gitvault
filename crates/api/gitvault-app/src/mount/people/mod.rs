//! Accounts, apps, credentials and site-wide endpoints: accounts, apps,
//! oauth, keys, meta, billing, audit, moderation, gists, sso, scim.
//!
//! Not mounted yet.

use std::sync::Arc;

use axum::http::Method;
use axum::Router;
use serde_json::Value;

use crate::state::{Core, Full};

// Crates of this group not mounted yet (remove each line when mounting).
use gitvault_api_accounts as _;
use gitvault_api_apps as _;
use gitvault_api_oauth as _;
use gitvault_api_keys as _;
use gitvault_api_meta as _;
use gitvault_api_billing as _;
use gitvault_api_audit as _;
use gitvault_api_moderation as _;
use gitvault_api_gists as _;
use gitvault_api_sso as _;
use gitvault_api_scim as _;

pub struct Stores {}

impl Stores {
    pub fn new(_core: &Arc<Core>) -> Self {
        Stores {}
    }
}

pub fn routes() -> Router<Arc<Full>> {
    Router::new()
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

/// `simple_user_hash(user)` for user id `id`, `null` when unknown. Every
/// crate's user rendering should go through this.
pub fn simple_user_json(_full: &Full, _id: u64) -> Value {
    Value::Null
}
