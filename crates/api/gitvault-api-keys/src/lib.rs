//! User key endpoints over `gitvault-keys`, ported from
//! `app/api/user_public_keys.rb`, `app/api/user_gpg_keys.rb` and
//! `app/api/user_ssh_signing_keys.rb`.
//!
//! Paths are the legacy internal ones: `/user/...` for the authenticated
//! user and `/user/{user_id}/...` for another account (the edge rewrites
//! `/users/{login}/keys` to the numeric form). Mount with
//! `.merge(gitvault_api_keys::routes::<B>().with_state(backend))`.
//!
//! Authorization: the caller comes from the shared `Principal`; ownership
//! of the key is checked first (another user's key is a 404), then the
//! credential through [`policy::KeyCredentialPolicy`] (classic scopes,
//! fine-grained `keys` / `gpg_keys` / `git_signing_ssh_public_keys`
//! permissions; installations are refused).

pub mod error;
mod handlers;
pub mod input;
pub mod json;
pub mod memory;
pub mod policy;

use std::sync::Arc;

use axum::routing::get;
use axum::Router;

use gitvault_api::ApiConfig;
use gitvault_core::auth::Authenticator;
use gitvault_keys::service::KeyPorts;
use gitvault_keys::validate::KeyRules;

pub use policy::{CredentialDecision, KeyCredentialPolicy, KeyKind, Need, TokenPolicy};
/// The keys domain whose ports [`KeysBackend`] names, for assemblies that
/// do not depend on it directly.
pub use gitvault_keys;

/// Deployment settings.
#[derive(Clone, Debug)]
pub struct KeysConfig {
    pub api: ApiConfig,
    /// `GitVault.auth.name`, in the LDAP sync messages.
    pub auth_name: String,
    /// `GitVault.enterprise_admin_help_url`.
    pub enterprise_admin_help_url: String,
    pub rules: KeyRules,
    /// `GitVault.email_verification_enabled?`.
    pub email_verification_enabled: bool,
}

/// Everything the key endpoints need.
pub trait KeysBackend: Send + Sync + 'static {
    type Authn: Authenticator;
    type Ports: KeyPorts;
    type Policy: KeyCredentialPolicy;

    fn authn(&self) -> &Self::Authn;
    fn ports(&self) -> &Self::Ports;
    fn policy(&self) -> &Self::Policy;
    fn config(&self) -> &KeysConfig;
    fn now(&self) -> i64;

    /// `!user.change_ssh_key_enabled?` / `!change_gpg_key_enabled?`: keys
    /// are synced from LDAP and cannot be changed through the API.
    fn managed_by_identity_provider(&self, _user_id: u64, _kind: KeyKind) -> bool {
        false
    }
}

/// The routes. Legacy operation ids in comments.
pub fn routes<B: KeysBackend>() -> Router<Arc<B>> {
    use handlers as h;
    Router::new()
        // users/list-public-ssh-keys-for-authenticated-user, users/create-public-ssh-key-for-authenticated-user
        .route("/user/keys", get(h::list_keys::<B>).post(h::create_key::<B>))
        // users/get-public-ssh-key-for-authenticated-user, users/delete-public-ssh-key-for-authenticated-user
        .route("/user/keys/{key_id}", get(h::get_key::<B>).delete(h::delete_key::<B>))
        // users/list-public-keys-for-user
        .route("/user/{user_id}/keys", get(h::user_keys::<B>))
        // users/list-gpg-keys-for-authenticated-user, users/create-gpg-key-for-authenticated-user
        .route("/user/gpg_keys", get(h::list_gpg::<B>).post(h::create_gpg::<B>))
        // users/get-gpg-key-for-authenticated-user, users/delete-gpg-key-for-authenticated-user
        .route("/user/gpg_keys/{gpg_key_id}", get(h::get_gpg::<B>).delete(h::delete_gpg::<B>))
        // users/list-gpg-keys-for-user
        .route("/user/{user_id}/gpg_keys", get(h::user_gpg::<B>))
        // users/list-ssh-signing-keys-for-authenticated-user, users/create-ssh-signing-key-for-authenticated-user
        .route("/user/ssh_signing_keys", get(h::list_signing::<B>).post(h::create_signing::<B>))
        // users/get-ssh-signing-key-for-authenticated-user, users/delete-ssh-signing-key-for-authenticated-user
        .route("/user/ssh_signing_keys/{ssh_signing_key_id}", get(h::get_signing::<B>).delete(h::delete_signing::<B>))
        // users/list-ssh-signing-keys-for-user
        .route("/user/{user_id}/ssh_signing_keys", get(h::user_signing::<B>))
}
