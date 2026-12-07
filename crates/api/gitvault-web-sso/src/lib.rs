//! Organization and enterprise single sign-on on the legacy web paths
//! (`config/routes.rb:82,1281-1292,3092-3097`,
//! `config/routes/enterprises.rb:1516-1534,1145-1158`), over
//! `gitvault-sso` and `gitvault-saml`.
//!
//! | Route | Legacy action |
//! |---|---|
//! | `GET /orgs/{org}/sso_status`, `GET /enterprises/{slug}/sso_status` | `identity_management#sso_status`, with what the prompt page shows |
//! | `POST /orgs/{org}/saml/initiate`, `POST /enterprises/{slug}/saml/initiate` | `saml#initiate`: AuthnRequest, browser-bound `RelayState` |
//! | `POST /orgs/{org}/saml/consume`, `POST /enterprises/{slug}/saml/consume` | `saml#consume` (the ACS) |
//! | `GET /orgs/{org}/saml/metadata`, `GET /enterprises/{slug}/saml/metadata` | `saml#metadata` |
//! | `POST /orgs/{org}/saml/recover`, `POST /enterprises/{slug}/saml/recover` | `saml#recover` |
//! | `POST /orgs/{org}/sso/authorize`, `POST /enterprises/{slug}/sso/authorize` | the credential branch of the SSO page (`authorization_request`) |
//! | `POST /enterprises/{slug}/oidc/initiate`, `POST /auth/oidc/callback` | `oidc#initiate`, `oidc#callback` |
//! | `GET`/`PUT`/`DELETE /organizations/{org}/settings/saml_provider`, `POST .../regenerate_recovery_codes` | `orgs/saml_provider#update`, `#delete`, `#regenerate_recovery_codes` |
//! | the same under `/enterprises/{slug}/settings/saml_provider` | `businesses/saml_provider` |
//! | `GET`/`PUT`/`DELETE /enterprises/{slug}/settings/oidc_provider` | `businesses/oidc_provider` |
//!
//! The sign-in steps:
//! - initiate needs a signed-in browser and the session's CSRF token; it
//!   sets the SSO cookie (`__Host-gv_sso`, `SameSite=Lax`, 65 minutes) whose
//!   hash the pending request keeps, and redirects to the IdP;
//! - the IdP's POST is cross-site, so the browser omits `SameSite=Lax`
//!   cookies; the endpoint answers with a page that posts the same fields
//!   back from this origin (legacy `repost_saml_response`), and the second
//!   POST carries the session and SSO cookies;
//! - the answer must be verified (`AssertionVerifier`, the ID token
//!   checks), answer the pending request of this browser (`InResponseTo`,
//!   `state`, `nonce`, single use) and, for SAML, not be a replay; the
//!   identity is then linked to the signed-in user and an SSO session is
//!   recorded for the browser session.
//!
//! Answers are JSON for the web app where legacy renders HTML, except the
//! browser steps (redirects, the repost page and the metadata XML).

mod handlers;
mod owner;
mod pages;
mod settings;

use std::future::Future;
use std::sync::Arc;

use axum::routing::{get, post};
use axum::Router;

use gitvault_core::StorageError;
use gitvault_orgs::{Business, Organization};
use gitvault_secrets::SecretCodec;
use gitvault_sso::assertion::AssertionVerifier;
use gitvault_sso::login::{LoginStateStore, SsoLogin};
use gitvault_sso::oidc::{IdpHttp, OidcClient, OidcProviderStore};
use gitvault_sso::recovery::RecoveryCodeStore;
use gitvault_sso::store::SsoStore;
use gitvault_web_signin::WebSignInBackend;

pub use handlers::SsoHandlers;
pub use owner::Owner;
pub use settings::SettingsHandlers;

/// Deployment settings for SSO.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SsoWebConfig {
    /// The web base (`GitVault.url`), without a trailing slash: SP entity
    /// ids, ACS and callback URLs are built on it.
    pub web_base: String,
    /// The documentation base, for the identity conflict message.
    pub docs_base: String,
    /// Accept `http://` IdP URLs (development only).
    pub allow_insecure_idp: bool,
}

/// What the endpoints need.
pub trait WebSsoBackend: WebSignInBackend {
    /// Providers, identities, sessions, credential authorizations.
    type Sso: SsoStore;
    /// Pending requests and the replay cache.
    type Login: LoginStateStore;
    /// Enterprise OIDC providers.
    type OidcProviders: OidcProviderStore;
    /// Outbound HTTP to OpenID providers.
    type Http: IdpHttp;
    /// Recovery code hashes.
    type Recovery: RecoveryCodeStore;
    /// The keyring codec (OIDC client secrets, authorization requests).
    type Codec: SecretCodec;

    /// The identity store.
    fn sso(&self) -> &Self::Sso;
    /// Request state and the replay cache.
    fn sso_login(&self) -> &SsoLogin<Self::Login>;
    /// OIDC provider settings.
    fn oidc_providers(&self) -> &Self::OidcProviders;
    /// The OIDC client (discovery and JWKS caches).
    fn oidc_client(&self) -> &OidcClient<Self::Http>;
    /// Recovery codes.
    fn recovery_codes(&self) -> &Self::Recovery;
    /// The keyring codec.
    fn secrets(&self) -> &Self::Codec;
    /// The SAML verifier (libxmlsec1 when built with it, else one that
    /// refuses everything).
    fn assertion_verifier(&self) -> &dyn AssertionVerifier;
    /// The settings.
    fn sso_config(&self) -> &SsoWebConfig;

    /// An organization by login.
    ///
    /// # Parameters:
    /// - `login`: the login (any case).
    ///
    /// # Returns
    /// The organization, if it exists.
    ///
    /// # Errors
    /// When the store is unavailable.
    fn org_by_login<'a>(&'a self, login: &'a str) -> impl Future<Output = Result<Option<Organization>, StorageError>> + Send + 'a;

    /// An enterprise by slug.
    ///
    /// # Parameters:
    /// - `slug`: the slug.
    ///
    /// # Returns
    /// The enterprise, if it exists.
    ///
    /// # Errors
    /// When the store is unavailable.
    fn business_by_slug<'a>(&'a self, slug: &'a str) -> impl Future<Output = Result<Option<Business>, StorageError>> + Send + 'a;

    /// An enterprise by id (an organization's owner).
    ///
    /// # Parameters:
    /// - `id`: the enterprise id.
    ///
    /// # Returns
    /// The enterprise, if it exists.
    ///
    /// # Errors
    /// When the store is unavailable.
    fn business_by_id(&self, id: gitvault_orgs::BusinessId) -> impl Future<Output = Result<Option<Business>, StorageError>> + Send + '_;
}

/// The routes.
pub struct WebSso;

impl WebSso {
    /// Every route in the module docs.
    ///
    /// # Returns
    /// The router over `Arc<B>`.
    pub fn routes<B: WebSsoBackend>() -> Router<Arc<B>> {
        type H<B> = SsoHandlers<B>;
        type S<B> = SettingsHandlers<B>;
        Router::new()
            .route("/orgs/{org}/sso_status", get(H::<B>::org_status))
            .route("/orgs/{org}/saml/initiate", post(H::<B>::org_initiate))
            .route("/orgs/{org}/saml/consume", post(H::<B>::org_consume))
            .route("/orgs/{org}/saml/metadata", get(H::<B>::org_metadata))
            .route("/orgs/{org}/saml/recover", post(H::<B>::org_recover))
            .route("/orgs/{org}/sso/authorize", post(H::<B>::org_authorize))
            .route("/enterprises/{slug}/sso_status", get(H::<B>::business_status))
            .route("/enterprises/{slug}/saml/initiate", post(H::<B>::business_initiate))
            .route("/enterprises/{slug}/saml/consume", post(H::<B>::business_consume))
            .route("/enterprises/{slug}/saml/metadata", get(H::<B>::business_metadata))
            .route("/enterprises/{slug}/saml/recover", post(H::<B>::business_recover))
            .route("/enterprises/{slug}/sso/authorize", post(H::<B>::business_authorize))
            .route("/enterprises/{slug}/oidc/initiate", post(H::<B>::oidc_initiate))
            .route("/auth/oidc/callback", post(H::<B>::oidc_callback))
            .route(
                "/organizations/{org}/settings/saml_provider",
                get(S::<B>::org_show).put(S::<B>::org_update).delete(S::<B>::org_delete),
            )
            .route("/organizations/{org}/settings/saml_provider/regenerate_recovery_codes", post(S::<B>::org_regenerate))
            .route(
                "/enterprises/{slug}/settings/saml_provider",
                get(S::<B>::business_show).put(S::<B>::business_update).delete(S::<B>::business_delete),
            )
            .route("/enterprises/{slug}/settings/saml_provider/regenerate_recovery_codes", post(S::<B>::business_regenerate))
            .route(
                "/enterprises/{slug}/settings/oidc_provider",
                get(S::<B>::oidc_show).put(S::<B>::oidc_update).delete(S::<B>::oidc_delete),
            )
    }
}
