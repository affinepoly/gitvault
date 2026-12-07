//! `gitvault-web-signin`: password sign-in, two-factor authentication,
//! browser sessions, sudo mode and password reset (roadmap item 3).
//!
//! - Accounts ([`AppAccounts`]) are the core accounts through
//!   [`CoreUsers`]: a person (not an organization or bot), not suspended,
//!   not spammy, may sign in; only verified emails receive reset mail.
//! - Revocation on password reset ([`AppRevoker`]) reaches the core token
//!   store, the OAuth authorizations (with their accesses and refresh
//!   tokens) and the SSH authentication and signing keys. It needs the
//!   application, which [`SignInMount::bind`] gives it when the router is
//!   built; unbound, it fails closed and a reset is refused.
//! - The store is in memory; mail goes to memory (tests) or, in
//!   development, to a directory ([`SignInSettings::mail_dir`]).
//! - [`gitvault_web_signin::ApiSessions`] is installed in the API state
//!   when the router is built, so the web app's session cookie (with its
//!   CSRF header on writes) authenticates API calls.
//!
//! The routes are served outside the API middleware (they authenticate
//! with the session cookie).

use std::path::PathBuf;
use std::sync::{Arc, OnceLock, Weak};

use axum::Router;
use serde_json::Value;

use gitvault_auth::{Clock, SystemClock, TokenStore};
use gitvault_core::StorageError;
use gitvault_keys::ports::{PublicKeyStore, SigningKeyStore};
use gitvault_signin::memory::{DirMailer, MemMailer, MemSignInStore};
use gitvault_signin::{
    CommonPasswords, CredentialRevoker, HashCost, Mail, Mailer, PasswordHasher, Revoked, SignInAccount,
    SignInAccounts, SignInConfig, SignInPorts, SignInService, SignInStore,
};
use gitvault_secrets::AeadCodec;
use gitvault_users::EmailState;
use gitvault_web_signin::{ApiSessions, WebConfig, WebSignIn, WebSignInBackend};

use super::people::users::CoreUsers;
use crate::state::Full;
use crate::stores::AnySignInStore;

/// Deployment settings for web sign-in.
#[derive(Clone)]
pub struct SignInSettings {
    /// `Secure`, `__Host-` cookies (off only for plain-HTTP development).
    pub secure_cookies: bool,
    /// Trust `X-Client-IP` for the client address.
    pub trust_client_ip_header: bool,
    /// Development mail directory; `None` keeps mail in memory.
    pub mail_dir: Option<PathBuf>,
    /// Server-side password pepper, if configured.
    pub pepper: Option<Vec<u8>>,
    /// Argon2id cost.
    pub hash_cost: HashCost,
    /// The clock (tests advance it).
    pub clock: Arc<dyn Clock>,
    /// The codec for TOTP seeds at rest (the deployment's keyring).
    pub codec: Arc<AeadCodec>,
    /// An SMTP relay for account mail; takes precedence over `mail_dir`.
    pub smtp: Option<gitvault_outbound::SmtpConfig>,
}

impl std::fmt::Debug for SignInSettings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SignInSettings")
            .field("secure_cookies", &self.secure_cookies)
            .field("trust_client_ip_header", &self.trust_client_ip_header)
            .field("mail_dir", &self.mail_dir)
            .field("pepper", &self.pepper.as_ref().map(|_| "[REDACTED]"))
            .field("hash_cost", &self.hash_cost)
            .field("smtp", &self.smtp.as_ref().map(|c| (&c.host, c.port, c.security)))
            .finish_non_exhaustive()
    }
}

impl SignInSettings {
    /// Defaults for a web base: secure cookies on an `https://` base, mail
    /// in memory, no pepper, the default Argon2id cost, the system clock,
    /// a process-local key for secrets at rest.
    ///
    /// # Parameters:
    /// - `web_base`: `GitVault.url`.
    ///
    /// # Returns
    /// The settings.
    pub fn for_web_base(web_base: &str) -> Self {
        Self {
            secure_cookies: web_base.starts_with("https://"),
            trust_client_ip_header: false,
            mail_dir: None,
            pepper: None,
            hash_cost: HashCost::default(),
            clock: Arc::new(SystemClock),
            codec: Arc::new(AeadCodec::ephemeral()),
            smtp: None,
        }
    }
}

/// Mail: kept in memory, written to a development directory, or sent
/// through an SMTP relay.
pub enum AppMailer {
    Memory(MemMailer),
    Directory(DirMailer),
    Smtp(Box<gitvault_outbound::SmtpMailer>),
}

impl Mailer for AppMailer {
    async fn send(&self, mail: Mail) -> Result<(), StorageError> {
        match self {
            AppMailer::Memory(m) => m.send(mail).await,
            AppMailer::Directory(m) => m.send(mail).await,
            AppMailer::Smtp(m) => m.send(mail).await,
        }
    }
}

/// Accounts over the core accounts.
#[derive(Clone)]
pub struct AppAccounts(pub CoreUsers);

impl AppAccounts {
    fn account(&self, user: gitvault_users::User) -> SignInAccount {
        let verified_emails =
            self.0.emails_now(user.id.0).into_iter().filter(|e| e.state == EmailState::Verified).map(|e| e.email).collect();
        SignInAccount {
            id: user.id.0,
            can_sign_in: user.account_type.is_user() && !user.is_suspended() && !user.spammy,
            login: user.login,
            verified_emails,
        }
    }

    fn by_verified_email(&self, email: &str) -> Option<SignInAccount> {
        let owner = self
            .0
            .all_emails_now()
            .into_iter()
            .find(|e| e.state == EmailState::Verified && e.email.eq_ignore_ascii_case(email.trim()))?
            .user_id;
        self.0.user_now(owner.0).map(|u| self.account(u))
    }
}

impl SignInAccounts for AppAccounts {
    async fn find_for_sign_in(&self, login_or_email: &str) -> Result<Option<SignInAccount>, StorageError> {
        if login_or_email.contains('@') {
            return Ok(self.by_verified_email(login_or_email));
        }
        Ok(self.0.by_login_now(login_or_email).map(|u| self.account(u)))
    }

    async fn find_by_verified_email(&self, email: &str) -> Result<Option<SignInAccount>, StorageError> {
        Ok(self.by_verified_email(email))
    }

    async fn account(&self, id: u64) -> Result<Option<SignInAccount>, StorageError> {
        Ok(self.0.user_now(id).map(|u| self.account(u)))
    }
}

/// Revokes tokens, OAuth grants and SSH keys through the application.
pub struct AppRevoker {
    full: OnceLock<Weak<Full>>,
}

impl AppRevoker {
    /// How many keys are fetched per page while deleting.
    const PAGE: u64 = 100;
}

impl CredentialRevoker for AppRevoker {
    async fn revoke_all(&self, user: u64, now: u64) -> Result<Revoked, StorageError> {
        let full = self.full.get().and_then(Weak::upgrade).ok_or(StorageError::Unavailable)?;
        let tokens = full.core.tokens.store().revoke_all_for_actor(user, now).map_err(|_| StorageError::Unavailable)?;
        let oauth_grants = full.people.oauth.service.destroy_user_authorizations(user)?;
        let ports = &full.people.keys.ports;
        let mut ssh_keys = 0;
        loop {
            let page = ports.public_keys.list_for_user(user, false, 0, Self::PAGE).await?;
            if page.items.is_empty() {
                break;
            }
            for k in page.items {
                ports.public_keys.delete(k.id).await?;
                ssh_keys += 1;
            }
        }
        loop {
            let page = ports.signing_keys.list_for_user(user, 0, Self::PAGE).await?;
            if page.items.is_empty() {
                break;
            }
            for k in page.items {
                ports.signing_keys.delete(k.id).await?;
                ssh_keys += 1;
            }
        }
        Ok(Revoked { tokens, oauth_grants, ssh_keys })
    }
}

/// The adapters of the application's sign-in service.
pub struct AppPorts {
    pub store: AnySignInStore,
    pub accounts: AppAccounts,
    pub revoker: AppRevoker,
    pub mailer: AppMailer,
    pub codec: Arc<AeadCodec>,
    pub weak: CommonPasswords,
}

impl SignInPorts for AppPorts {
    type Store = AnySignInStore;
    type Accounts = AppAccounts;
    type Revoker = AppRevoker;
    type Mailer = AppMailer;
    type Codec = Arc<AeadCodec>;
    type Weak = CommonPasswords;

    fn store(&self) -> &AnySignInStore {
        &self.store
    }
    fn accounts(&self) -> &AppAccounts {
        &self.accounts
    }
    fn revoker(&self) -> &AppRevoker {
        &self.revoker
    }
    fn mailer(&self) -> &AppMailer {
        &self.mailer
    }
    fn codec(&self) -> &Arc<AeadCodec> {
        &self.codec
    }
    fn weak(&self) -> &CommonPasswords {
        &self.weak
    }
}

/// Web sign-in for the application.
pub struct SignInMount {
    pub service: SignInService<AppPorts>,
    pub web: WebConfig,
}

impl SignInMount {
    /// Builds the mount over the core accounts.
    ///
    /// # Parameters:
    /// - `users`: the core accounts.
    /// - `web_base`: `GitVault.url`, for links in mail.
    /// - `settings`: deployment settings.
    ///
    /// # Returns
    /// The mount.
    ///
    /// # Errors
    /// When the development mail directory cannot be created, or the SMTP
    /// settings are unusable (such as CA roots that are not PEM).
    pub fn new(users: CoreUsers, web_base: &str, settings: SignInSettings) -> std::io::Result<Self> {
        Self::with_store(users, web_base, settings, AnySignInStore::Memory(Box::new(MemSignInStore::new())))
    }

    /// Builds the mount over the core accounts and a sign-in store.
    ///
    /// # Parameters:
    /// - `users`: the core accounts.
    /// - `web_base`: `GitVault.url`, for links in mail.
    /// - `settings`: deployment settings.
    /// - `store`: sessions, passwords, two-factor credentials and counters.
    ///
    /// # Returns
    /// The mount.
    ///
    /// # Errors
    /// As [`SignInMount::new`].
    pub fn with_store(
        users: CoreUsers,
        web_base: &str,
        settings: SignInSettings,
        store: AnySignInStore,
    ) -> std::io::Result<Self> {
        let mailer = match (&settings.smtp, &settings.mail_dir) {
            (Some(cfg), _) => AppMailer::Smtp(Box::new(gitvault_outbound::SmtpMailer::new(cfg).map_err(std::io::Error::other)?)),
            (None, Some(dir)) => AppMailer::Directory(DirMailer::new(dir)?),
            (None, None) => AppMailer::Memory(MemMailer::default()),
        };
        let ports = AppPorts {
            store,
            accounts: AppAccounts(users),
            revoker: AppRevoker { full: OnceLock::new() },
            mailer,
            codec: settings.codec.clone(),
            weak: CommonPasswords,
        };
        let service = SignInService::new(
            ports,
            SignInConfig::new(web_base),
            PasswordHasher::new(settings.hash_cost, settings.pepper.clone()),
            settings.clock.clone(),
        );
        Ok(Self { service, web: WebConfig { secure_cookies: settings.secure_cookies, trust_client_ip_header: settings.trust_client_ip_header } })
    }

    /// Gives the mount the application (for revocation and user JSON) and
    /// installs the browser-session authenticator in the API state. Called
    /// when the router is built; later calls change nothing.
    ///
    /// # Parameters:
    /// - `full`: the application.
    pub fn bind(full: &Arc<Full>) {
        let _ = full.signin.service.ports.revoker.full.set(Arc::downgrade(full));
        let _ = full.core.sessions.set(Arc::new(ApiSessions(Arc::downgrade(&full.signin))));
    }

    /// Sets a user's password (seeds and tests; the reset flow is the user
    /// path).
    ///
    /// # Parameters:
    /// - `user`: the user id.
    /// - `password`: the plaintext.
    ///
    /// # Errors
    /// When the password cannot be hashed or stored.
    pub async fn set_password(&self, user: u64, password: &str) -> Result<(), StorageError> {
        let hash = self.service.hasher.hash(password).ok_or_else(|| StorageError::Other("password too long".into()))?;
        self.service.ports.store.set_password_hash(user, &hash, self.service.now()).await
    }

    /// Mail kept in memory (tests); empty when mail goes to a directory.
    ///
    /// # Returns
    /// The messages sent so far.
    pub fn sent_mail(&self) -> Vec<Mail> {
        match &self.service.ports.mailer {
            AppMailer::Memory(m) => m.sent(),
            AppMailer::Directory(_) | AppMailer::Smtp(_) => Vec::new(),
        }
    }

    /// The routes, over the mount.
    ///
    /// # Parameters:
    /// - `full`: the application.
    ///
    /// # Returns
    /// The router, with state applied.
    pub fn routes(full: &Arc<Full>) -> Router {
        Self::bind(full);
        WebSignIn::routes::<Full>().with_state(full.clone())
    }
}

impl WebSignInBackend for Full {
    type Ports = AppPorts;

    fn signin(&self) -> &SignInService<AppPorts> {
        &self.signin.service
    }

    fn web_config(&self) -> &WebConfig {
        &self.signin.web
    }

    fn user_json(&self, user: u64) -> Value {
        super::people::simple_user_json(self, user)
    }
}

impl WebSignInBackend for SignInMount {
    type Ports = AppPorts;

    fn signin(&self) -> &SignInService<AppPorts> {
        &self.service
    }

    fn web_config(&self) -> &WebConfig {
        &self.web
    }

    /// Only the id: the API session authenticator never renders users.
    fn user_json(&self, user: u64) -> Value {
        serde_json::json!({ "id": user })
    }
}
