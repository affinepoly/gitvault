//! `gitvault-api-keys`: SSH authentication keys, SSH signing keys and GPG
//! keys of users.
//!
//! Accounts and emails ([`KeyUsers`]) are the core accounts and the users
//! domain's emails ([`CoreUsers`]); authentication is the core token
//! authenticator, and the credential policy the crate's `TokenPolicy`
//! (classic scopes and fine-grained permissions from the token). The key
//! tables, the blocklist and gpgverify are the domain's in-memory adapters:
//! gpgverify only knows the keys put into it, so creating a GPG key answers
//! 422 ("no PGP packets found") until a real gpgverify adapter exists.

use std::sync::Arc;

use axum::Router;

use gitvault_api::ApiConfig;
use gitvault_api_accounts::gitvault_users::{EmailRole, EmailState, UserEmail as UsersEmail};
use gitvault_api_keys::gitvault_keys::blocklist::MemBlocklist;
use gitvault_api_keys::gitvault_keys::gpgverify::MemGpgVerify;
use gitvault_api_keys::gitvault_keys::memory::{MemGpgKeys, MemPublicKeys, MemSigningKeys};
use gitvault_api_keys::gitvault_keys::ports::{Account, UserDirectory, UserEmail};
use gitvault_api_keys::gitvault_keys::service::KeyPorts;
use gitvault_api_keys::gitvault_keys::validate::KeyRules;
use gitvault_api_keys::{KeysBackend, KeysConfig, TokenPolicy};
use gitvault_auth::{MemTokenStore, TokenAuthenticator};
use gitvault_core::StorageError;

use super::users::CoreUsers;
use crate::state::{Core, Full};

pub struct Stores {
    pub ports: Ports,
    pub config: KeysConfig,
}

impl Stores {
    pub fn new(core: &Arc<Core>, accounts: &super::accounts::Stores) -> Self {
        let host = core.config.web_base.split("://").nth(1).unwrap_or(&core.config.web_base).trim_end_matches('/');
        Self {
            ports: Ports {
                public_keys: MemPublicKeys::default(),
                signing_keys: MemSigningKeys::default(),
                gpg_keys: MemGpgKeys::default(),
                users: KeyUsers { users: accounts.users.store.clone(), stealth_host: format!("users.noreply.{host}") },
                blocklist: MemBlocklist::default(),
                gpg: MemGpgVerify::default(),
            },
            config: KeysConfig {
                api: ApiConfig { api_base: core.config.api_base.clone(), docs_base: core.config.docs_base.clone() },
                auth_name: "GitVault".into(),
                enterprise_admin_help_url: format!("{}/enterprise", core.config.docs_base),
                rules: KeyRules::default(),
                email_verification_enabled: true,
            },
        }
    }
}

/// The domain's in-memory key tables with [`KeyUsers`].
pub struct Ports {
    pub public_keys: MemPublicKeys,
    pub signing_keys: MemSigningKeys,
    pub gpg_keys: MemGpgKeys,
    pub users: KeyUsers,
    pub blocklist: MemBlocklist,
    pub gpg: MemGpgVerify,
}

impl KeyPorts for Ports {
    type PublicKeys = MemPublicKeys;
    type SigningKeys = MemSigningKeys;
    type GpgKeys = MemGpgKeys;
    type Users = KeyUsers;
    type Blocklist = MemBlocklist;
    type Gpg = MemGpgVerify;

    fn public_keys(&self) -> &MemPublicKeys {
        &self.public_keys
    }
    fn signing_keys(&self) -> &MemSigningKeys {
        &self.signing_keys
    }
    fn gpg_keys(&self) -> &MemGpgKeys {
        &self.gpg_keys
    }
    fn users(&self) -> &KeyUsers {
        &self.users
    }
    fn blocklist(&self) -> &MemBlocklist {
        &self.blocklist
    }
    fn gpg(&self) -> &MemGpgVerify {
        &self.gpg
    }
}

/// Accounts and emails as the key rules need them.
pub struct KeyUsers {
    users: CoreUsers,
    /// `StealthEmail` host: `users.noreply.<web host>`.
    stealth_host: String,
}

fn key_email(e: UsersEmail) -> UserEmail {
    UserEmail { id: e.id.0, user_id: e.user_id.0, email: e.email, verified: e.state == EmailState::Verified }
}

impl UserDirectory for KeyUsers {
    async fn account(&self, id: u64) -> Result<Option<Account>, StorageError> {
        let Some(u) = self.users.user_now(id) else { return Ok(None) };
        let emails = self.users.emails_now(id);
        let primary = emails.iter().find(|e| e.roles.contains(&EmailRole::Primary));
        Ok(Some(Account {
            id,
            is_user: u.account_type.is_user(),
            is_bot: u.account_type.is_bot(),
            spammy: u.spammy,
            email_verified: primary.is_some_and(|e| e.state == EmailState::Verified),
            has_email: primary.is_some(),
        }))
    }

    async fn emails(&self, user_id: u64) -> Result<Vec<UserEmail>, StorageError> {
        Ok(self.users.emails_now(user_id).into_iter().map(key_email).collect())
    }

    async fn user_email(&self, id: u64) -> Result<Option<UserEmail>, StorageError> {
        Ok(self.users.email_now(id).map(key_email))
    }

    async fn find_by_emails<'a>(
        &'a self,
        _business: Option<u64>,
        emails: &'a [String],
    ) -> Result<Vec<(String, Account)>, StorageError> {
        let all = self.users.all_emails_now();
        let mut found = Vec::new();
        for e in emails {
            let wanted = e.to_lowercase();
            if let Some(row) = all.iter().find(|r| r.email.to_lowercase() == wanted) {
                if let Some(account) = self.account(row.user_id.0).await? {
                    found.push((wanted, account));
                }
            }
        }
        Ok(found)
    }

    async fn legacy_stealth_email(&self, user_id: u64) -> Result<String, StorageError> {
        let login = self.users.user_now(user_id).map(|u| u.login).unwrap_or_default();
        Ok(format!("{login}@{}", self.stealth_host))
    }

    /// No enterprise managed users: the address as given.
    async fn emu_email<'a>(&'a self, _user_id: u64, email: &'a str) -> Result<String, StorageError> {
        Ok(email.to_owned())
    }
}

impl KeysBackend for Full {
    type Authn = TokenAuthenticator<MemTokenStore>;
    type Ports = Ports;
    type Policy = TokenPolicy;

    fn authn(&self) -> &Self::Authn {
        &self.core.tokens
    }
    fn ports(&self) -> &Ports {
        &self.people.keys.ports
    }
    fn policy(&self) -> &TokenPolicy {
        &TokenPolicy
    }
    fn config(&self) -> &KeysConfig {
        &self.people.keys.config
    }
    fn now(&self) -> i64 {
        Full::now(self)
    }
}

pub fn routes() -> Router<Arc<Full>> {
    gitvault_api_keys::routes::<Full>()
}
