//! `gitvault-web-sso`: SAML and OIDC sign-in for organizations and
//! enterprises, recovery codes and the provider settings, on the web paths
//! (roadmap item 3).
//!
//! - Providers, identities, SSO sessions and credential authorizations are
//!   the SSO identity store `gitvault-api-sso` and SCIM already use
//!   (`people.sso.sso`), so what the settings save is what the API
//!   enforces ([`super::sso_enforce`]).
//! - SAML responses are verified with libxmlsec1 when the crate is built
//!   with the `saml` feature (the server enables it by default); otherwise
//!   every response is refused.
//! - OpenID providers are reached through [`IdpClient`] (TLS, the webhook
//!   address rules; `http://` and loopback only when
//!   [`WebSsoSettings::allow_insecure_idp`] is set for development).
//! - OIDC client secrets and token authorization requests are sealed with
//!   the sign-in keyring codec.
//! - Pending requests, the replay cache, OIDC providers and recovery codes
//!   are in MySQL when the persistence has a pool
//!   (`gitvault_store_mysql::sso`), in memory otherwise.
//!
//! The routes are served outside the API middleware, like web sign-in:
//! they authenticate with the session cookie.

use std::sync::Arc;

use axum::Router;
use sqlx::MySqlPool;

use gitvault_core::StorageError;
use gitvault_orgs::{Business, BusinessId, OrgError, OrgId, OrgStore, Organization};
use gitvault_outbound::{HttpsSender, IdpClient};
use gitvault_repos::model::AccountKind;
use gitvault_repos::store::AccountLookup;
use gitvault_secrets::AeadCodec;
use gitvault_sso::assertion::{AssertionVerifier, FailClosedVerifier};
use gitvault_sso::ids::ProviderTarget;
use gitvault_sso::login::{LoginStateStore, MemLoginStateStore, PendingSsoRequest, SsoLogin};
use gitvault_sso::memory::MemSso;
use gitvault_sso::oidc::{MemOidcProviders, OidcClient, OidcProvider, OidcProviderStore};
use gitvault_sso::recovery::{MemRecoveryCodes, RecoveryCodeStore};
use gitvault_store_mysql::sso::MysqlSsoLogin;
use gitvault_web_sso::{SsoWebConfig, WebSso, WebSsoBackend};

use crate::state::Full;

/// Deployment settings for SSO sign-in.
#[derive(Clone, Debug, Default)]
pub struct WebSsoSettings {
    /// Accept `http://` and private-address OpenID providers (development
    /// and tests only).
    pub allow_insecure_idp: bool,
    /// Extra PEM roots trusted for OpenID providers.
    pub extra_roots_pem: Option<Vec<u8>>,
}

/// The in-memory SSO sign-in stores.
#[derive(Default)]
pub struct MemSsoLogin {
    pub requests: MemLoginStateStore,
    pub recovery: MemRecoveryCodes,
    pub oidc: MemOidcProviders,
}

/// Pending requests, the replay cache, recovery codes and OIDC providers:
/// MySQL or memory.
#[derive(Clone)]
pub enum AnySsoLogin {
    Memory(Arc<MemSsoLogin>),
    Mysql(MysqlSsoLogin),
}

impl LoginStateStore for AnySsoLogin {
    async fn put_request(&self, request: PendingSsoRequest) -> Result<(), StorageError> {
        match self {
            Self::Memory(m) => m.requests.put_request(request).await,
            Self::Mysql(s) => s.put_request(request).await,
        }
    }
    async fn take_request(&self, state_hash: &str) -> Result<Option<PendingSsoRequest>, StorageError> {
        match self {
            Self::Memory(m) => m.requests.take_request(state_hash).await,
            Self::Mysql(s) => s.take_request(state_hash).await,
        }
    }
    async fn claim_assertion(&self, key: &str, until: i64, now: i64) -> Result<bool, StorageError> {
        match self {
            Self::Memory(m) => m.requests.claim_assertion(key, until, now).await,
            Self::Mysql(s) => s.claim_assertion(key, until, now).await,
        }
    }
}

impl RecoveryCodeStore for AnySsoLogin {
    async fn replace_codes(&self, target: ProviderTarget, hashes: Vec<String>) -> Result<(), StorageError> {
        match self {
            Self::Memory(m) => m.recovery.replace_codes(target, hashes).await,
            Self::Mysql(s) => s.replace_codes(target, hashes).await,
        }
    }
    async fn redeem_code<'a>(&'a self, target: ProviderTarget, hash: &'a str) -> Result<bool, StorageError> {
        match self {
            Self::Memory(m) => m.recovery.redeem_code(target, hash).await,
            Self::Mysql(s) => s.redeem_code(target, hash).await,
        }
    }
    async fn remaining_codes(&self, target: ProviderTarget) -> Result<usize, StorageError> {
        match self {
            Self::Memory(m) => m.recovery.remaining_codes(target).await,
            Self::Mysql(s) => s.remaining_codes(target).await,
        }
    }
}

impl OidcProviderStore for AnySsoLogin {
    async fn oidc_provider(&self, business: BusinessId) -> Result<Option<OidcProvider>, StorageError> {
        match self {
            Self::Memory(m) => m.oidc.oidc_provider(business).await,
            Self::Mysql(s) => s.oidc_provider(business).await,
        }
    }
    async fn save_oidc_provider(&self, provider: OidcProvider) -> Result<(), StorageError> {
        match self {
            Self::Memory(m) => m.oidc.save_oidc_provider(provider).await,
            Self::Mysql(s) => s.save_oidc_provider(provider).await,
        }
    }
    async fn delete_oidc_provider(&self, business: BusinessId) -> Result<bool, StorageError> {
        match self {
            Self::Memory(m) => m.oidc.delete_oidc_provider(business).await,
            Self::Mysql(s) => s.delete_oidc_provider(business).await,
        }
    }
}

/// The SSO sign-in state.
pub struct WebSsoMount {
    pub config: SsoWebConfig,
    pub login: SsoLogin<AnySsoLogin>,
    pub oidc: OidcClient<IdpClient>,
    pub verifier: Arc<dyn AssertionVerifier>,
    /// The database, when persistence has one (kept for [`Full::with_sso`]).
    pub pool: Option<MySqlPool>,
}

impl WebSsoMount {
    /// The SAML verifier: libxmlsec1 with the `saml` feature, else one that
    /// refuses every response.
    ///
    /// # Returns
    /// The verifier.
    pub fn verifier() -> Arc<dyn AssertionVerifier> {
        #[cfg(feature = "saml")]
        if let Ok(v) = gitvault_saml::XmlSecVerifier::new() {
            return Arc::new(v);
        }
        Arc::new(FailClosedVerifier)
    }

    /// Builds the mount.
    ///
    /// # Parameters:
    /// - `web_base`: `GitVault.url`.
    /// - `settings`: deployment settings.
    /// - `pool`: the MySQL pool, if persistence has one.
    ///
    /// # Returns
    /// The mount.
    ///
    /// # Errors
    /// When the extra roots are not PEM.
    pub fn new(web_base: &str, settings: &WebSsoSettings, pool: Option<MySqlPool>) -> std::io::Result<Self> {
        let sender = HttpsSender::new(settings.extra_roots_pem.as_deref()).map_err(std::io::Error::other)?;
        let stores = match &pool {
            Some(p) => AnySsoLogin::Mysql(MysqlSsoLogin::new(p.clone())),
            None => AnySsoLogin::Memory(Arc::default()),
        };
        Ok(Self {
            config: SsoWebConfig {
                web_base: web_base.trim_end_matches('/').to_owned(),
                docs_base: format!("{}/docs", web_base.trim_end_matches('/')),
                allow_insecure_idp: settings.allow_insecure_idp,
            },
            login: SsoLogin::new(stores),
            oidc: OidcClient::new(IdpClient::new(sender, settings.allow_insecure_idp)),
            verifier: Self::verifier(),
            pool,
        })
    }

    /// The routes, over the application.
    ///
    /// # Parameters:
    /// - `full`: the application.
    ///
    /// # Returns
    /// The router, with state applied.
    pub fn routes(full: &Arc<Full>) -> Router {
        WebSso::routes::<Full>().with_state(full.clone())
    }

    /// Maps not-found to `None`.
    ///
    /// # Parameters:
    /// - `r`: an organization store result.
    ///
    /// # Returns
    /// The value, `None` when missing.
    ///
    /// # Errors
    /// Other store failures.
    pub fn found<T>(r: Result<T, OrgError>) -> Result<Option<T>, StorageError> {
        match r {
            Ok(v) => Ok(Some(v)),
            Err(OrgError::OrgNotFound(_) | OrgError::BusinessNotFound(_)) => Ok(None),
            Err(OrgError::Storage(e)) => Err(e),
            Err(e) => Err(StorageError::Other(format!("{e:?}"))),
        }
    }
}

impl WebSsoBackend for Full {
    type Sso = MemSso;
    type Login = AnySsoLogin;
    type OidcProviders = AnySsoLogin;
    type Http = IdpClient;
    type Recovery = AnySsoLogin;
    type Codec = AeadCodec;

    fn sso(&self) -> &MemSso {
        &self.people.sso.sso
    }
    fn sso_login(&self) -> &SsoLogin<AnySsoLogin> {
        &self.web_sso.login
    }
    fn oidc_providers(&self) -> &AnySsoLogin {
        &self.web_sso.login.store
    }
    fn oidc_client(&self) -> &OidcClient<IdpClient> {
        &self.web_sso.oidc
    }
    fn recovery_codes(&self) -> &AnySsoLogin {
        &self.web_sso.login.store
    }
    fn secrets(&self) -> &AeadCodec {
        &self.signin.service.ports.codec
    }
    fn assertion_verifier(&self) -> &dyn AssertionVerifier {
        &*self.web_sso.verifier
    }
    fn sso_config(&self) -> &SsoWebConfig {
        &self.web_sso.config
    }

    async fn org_by_login(&self, login: &str) -> Result<Option<Organization>, StorageError> {
        let Some(account) = self.core.accounts.by_login(login).filter(|a| a.kind == AccountKind::Organization) else {
            return Ok(None);
        };
        WebSsoMount::found(self.core.orgs.get_org(OrgId(account.id)).await)
    }

    /// Enterprises are addressed by id (see `Owner::segment`).
    async fn business_by_slug(&self, slug: &str) -> Result<Option<Business>, StorageError> {
        match slug.parse::<u64>() {
            Ok(id) if !slug.starts_with('0') => self.business_by_id(BusinessId(id)).await,
            _ => Ok(None),
        }
    }

    async fn business_by_id(&self, id: BusinessId) -> Result<Option<Business>, StorageError> {
        WebSsoMount::found(self.core.orgs.get_business(id).await)
    }
}
