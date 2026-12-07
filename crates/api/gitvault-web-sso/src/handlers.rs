//! The sign-in endpoints: status, SAML initiate/consume/metadata,
//! recovery, token authorization, OIDC initiate/callback.

use std::marker::PhantomData;
use std::net::SocketAddr;
use std::sync::Arc;

use axum::extract::{ConnectInfo, Path, Request, State};
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use serde_json::{json, Value};

use gitvault_saml::{AuthnRequest, SpMetadata};
use gitvault_signin::limits::Limit;
use gitvault_signin::{CurrentSession, SignInPorts, SignInStore};
use gitvault_sso::assertion::AssertionError;
use gitvault_sso::authorize::{CredentialGrant, SealedAuthorizationRequests};
use gitvault_sso::credential::CredentialRef;
use gitvault_sso::ids::{ProviderTarget, UserId, UserSessionId};
use gitvault_sso::linking::{IdentityLinker, Linkee, LinkKey};
use gitvault_sso::login::SsoLoginError;
use gitvault_sso::oidc::{OidcClient, OidcProviderStore, OidcSecrets};
use gitvault_sso::recovery::{RecoveryCodeStore, RecoveryCodes, RECOVERY_SESSION_SECS};
use gitvault_sso::store::{IdentityQuery, SsoStore};
use gitvault_sso::user_data::UserData;
use gitvault_web_signin::request::{Reply, WebRequest};

use crate::owner::Owner;
use crate::pages::Pages;
use crate::WebSsoBackend;

/// Largest request body read, in bytes (a SAML response is base64).
const MAX_BODY: usize = 2 * 1024 * 1024;

/// Recovery code attempts per user: 10 per minute (legacy
/// `saml_recover_limiter`), then five minutes refused.
pub const RECOVER_LIMIT: Limit = Limit { name: "sso_recover", max: 10, window_secs: 60, ban_secs: 300 };

/// Why a sign-in ended on the SSO page; the page shows the legacy text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Failure {
    /// The IdP answered with a non-success status.
    Unsuccessful,
    /// The answer did not verify or did not belong to this browser.
    Invalid,
    /// The identity is linked to another account.
    Conflict,
    /// The request expired or was used.
    Expired,
    /// No provider is configured.
    NotConfigured,
}

impl Failure {
    fn code(self) -> &'static str {
        match self {
            Self::Unsuccessful => "unsuccessful",
            Self::Invalid => "invalid",
            Self::Conflict => "conflict",
            Self::Expired => "expired",
            Self::NotConfigured => "not_configured",
        }
    }
}

/// The endpoints, as associated functions over a backend.
pub struct SsoHandlers<B>(PhantomData<B>);

impl<B: WebSsoBackend> SsoHandlers<B> {
    fn now(b: &B) -> i64 {
        b.signin().now() as i64
    }

    pub(crate) async fn read(b: &B, req: Request) -> Result<WebRequest, Response> {
        let peer = req.extensions().get::<ConnectInfo<SocketAddr>>().map(|c| c.0.ip().to_string());
        let (parts, body) = req.into_parts();
        let bytes = axum::body::to_bytes(body, MAX_BODY)
            .await
            .map_err(|_| Reply::error(StatusCode::PAYLOAD_TOO_LARGE, "Request body too large."))?;
        Ok(WebRequest::parse(b.web_config(), parts.method, parts.headers, parts.uri.query(), &bytes, peer))
    }

    pub(crate) async fn current(b: &B, r: &WebRequest) -> Result<Option<CurrentSession>, Response> {
        r.current(b.signin()).await.map_err(|_| Reply::unavailable())
    }

    async fn owner_of(b: &B, kind: &str, name: &str) -> Result<Owner, Response> {
        let found = match kind {
            "orgs" => Owner::org(b, name).await,
            _ => Owner::business(b, name).await,
        };
        match found {
            Ok(Some(o)) => Ok(o),
            Ok(None) => Err(Reply::error(StatusCode::NOT_FOUND, "Not Found")),
            Err(_) => Err(Reply::unavailable()),
        }
    }

    fn fail(owner: &Owner, why: Failure) -> Response {
        Pages::redirect(&format!("{}?error={}", owner.sso_path(), why.code()), Vec::new())
    }

    fn sign_in_redirect(path: &str) -> Response {
        let q = url::form_urlencoded::Serializer::new(String::new()).append_pair("return_to", path).finish();
        Pages::redirect(&format!("/login?{q}"), Vec::new())
    }

    fn sso_cookie(r: &WebRequest, value: &str, max_age: u64) -> HeaderValue {
        r.names.set(Pages::cookie_name(&r.names), value, "Lax", Some(max_age))
    }

    // ------------------------------------------------------------ status

    async fn status(b: &B, kind: &str, name: &str, req: Request) -> Response {
        let r = match Self::read(b, req).await {
            Ok(r) => r,
            Err(e) => return e,
        };
        let current = match Self::current(b, &r).await {
            Ok(c) => c,
            Err(e) => return e,
        };
        let Some(current) = current else { return Reply::sign_in_required() };
        let owner = match Self::owner_of(b, kind, name).await {
            Ok(o) => o,
            Err(e) => return e,
        };
        let user = current.account.id;
        if !owner.is_affiliated(user) && !owner.is_admin(user) {
            return Reply::error(StatusCode::NOT_FOUND, "Not Found");
        }
        let now = Self::now(b);
        // An organization whose enterprise has SSO signs in there
        // (orgs/identity_management_controller.rb:211-218).
        if let Owner::Org(org) = &owner {
            if let Some(biz) = org.business {
                let saml = b.sso().provider(ProviderTarget::Business(biz)).await;
                let oidc = b.oidc_providers().oidc_provider(biz).await;
                match (saml, oidc, b.business_by_id(biz).await) {
                    (Ok(s), Ok(o), Ok(Some(business))) if s.is_some() || o.is_some() => {
                        return Reply::ok(json!({ "redirect": format!("/enterprises/{}/sso", business.id.0) })).into_response();
                    }
                    (Err(_), _, _) | (_, Err(_), _) | (_, _, Err(_)) => return Reply::unavailable(),
                    _ => {}
                }
            }
        }
        let target = owner.target();
        let saml = match b.sso().provider(target).await {
            Ok(p) => p,
            Err(_) => return Reply::unavailable(),
        };
        let oidc = match target {
            ProviderTarget::Business(id) => match b.oidc_providers().oidc_provider(id).await {
                Ok(p) => p,
                Err(_) => return Reply::unavailable(),
            },
            ProviderTarget::Org(_) => None,
        };
        let protocol = match (&saml, &oidc) {
            (Some(_), _) => Value::from("saml"),
            (None, Some(_)) => Value::from("oidc"),
            (None, None) => Value::Null,
        };
        let (linked, active) = match owner.session_state(b.sso(), user, current.session.id, now).await {
            Ok(s) => s,
            Err(_) => return Reply::unavailable(),
        };
        let authorization = match r.params.get("authorization_request") {
            None => Value::Null,
            Some(token) => {
                let sealed = SealedAuthorizationRequests { codec: b.secrets() };
                match sealed.open(token, UserId(user), now) {
                    Some(req) if ProviderTarget::Org(req.org) == target || Self::org_in_owner(&owner, req.org) => json!({
                        "valid": true,
                        "credential_type": Self::credential_noun(&req.credential),
                    }),
                    _ => json!({ "valid": false }),
                }
            }
        };
        Reply::ok(json!({
            "name": owner.name(),
            "path": owner.sso_path(),
            "kind": if owner.kind() == "orgs" { "organization" } else { "enterprise" },
            "protocol": protocol,
            "enforced": saml.as_ref().is_some_and(|p| p.is_enforced()) || oidc.is_some(),
            "linked": linked,
            "active": active,
            "admin": owner.is_admin(user),
            "authorization": authorization,
        }))
        .into_response()
    }

    fn org_in_owner(owner: &Owner, org: gitvault_orgs::OrgId) -> bool {
        matches!(owner, Owner::Business(b) if b.organizations.contains(&org))
    }

    fn credential_noun(c: &CredentialRef) -> &'static str {
        match c {
            CredentialRef::PublicKey(_) => "SSH key",
            CredentialRef::OauthAccess(_) | CredentialRef::Jti(_) => "personal access token",
        }
    }

    /// `GET /orgs/{org}/sso_status`.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `org`: the organization login.
    /// - `req`: the request (`authorization_request` may be in the query).
    ///
    /// # Returns
    /// What the SSO prompt shows: protocol, whether this browser has an
    /// active SSO session, whether the user is an owner, and the state of
    /// a token authorization request; or where to sign in instead.
    pub async fn org_status(State(b): State<Arc<B>>, Path(org): Path<String>, req: Request) -> Response {
        Self::status(&b, "orgs", &org, req).await
    }

    /// `GET /enterprises/{slug}/sso_status`.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `slug`: the enterprise slug.
    /// - `req`: the request.
    ///
    /// # Returns
    /// As [`Self::org_status`].
    pub async fn business_status(State(b): State<Arc<B>>, Path(slug): Path<String>, req: Request) -> Response {
        Self::status(&b, "enterprises", &slug, req).await
    }

    // ---------------------------------------------------------- initiate

    async fn initiate(b: &B, kind: &str, name: &str, req: Request) -> Response {
        let r = match Self::read(b, req).await {
            Ok(r) => r,
            Err(e) => return e,
        };
        let owner = match Self::owner_of(b, kind, name).await {
            Ok(o) => o,
            Err(e) => return e,
        };
        let current = match Self::current(b, &r).await {
            Ok(c) => c,
            Err(e) => return e,
        };
        let Some(current) = current else { return Self::sign_in_redirect(&owner.sso_path()) };
        if r.verify_csrf(true).is_err() {
            return Self::fail(&owner, Failure::Expired);
        }
        let provider = match b.sso().provider(owner.target()).await {
            Ok(Some(p)) => p,
            Ok(None) => return Self::fail(&owner, Failure::NotConfigured),
            Err(_) => return Reply::unavailable(),
        };
        let _ = current;
        let now = Self::now(b);
        let start = match b.sso_login().begin_saml(owner.target(), r.return_to(), now).await {
            Ok(s) => s,
            Err(_) => return Reply::unavailable(),
        };
        let sp = owner.service_provider(&b.sso_config().web_base);
        let authn = AuthnRequest {
            id: &start.request_id,
            sso_url: provider.sso_url.trim(),
            sp: &sp,
            now,
            force_authn: r.param("add_account") == "1",
        };
        let cookie = Self::sso_cookie(&r, &start.browser_cookie, Pages::COOKIE_SECS);
        Pages::redirect(&authn.redirect_url(&start.relay_state), vec![cookie])
    }

    /// `POST /orgs/{org}/saml/initiate`: a form post from the SSO page
    /// with the session's CSRF token (`authenticity_token`) and an optional
    /// `return_to`.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `org`: the organization login.
    /// - `req`: the request.
    ///
    /// # Returns
    /// A redirect to the IdP with the SSO cookie; to sign-in when signed
    /// out; back to the SSO page with an error otherwise.
    pub async fn org_initiate(State(b): State<Arc<B>>, Path(org): Path<String>, req: Request) -> Response {
        Self::initiate(&b, "orgs", &org, req).await
    }

    /// `POST /enterprises/{slug}/saml/initiate`.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `slug`: the enterprise slug.
    /// - `req`: the request.
    ///
    /// # Returns
    /// As [`Self::org_initiate`].
    pub async fn business_initiate(State(b): State<Arc<B>>, Path(slug): Path<String>, req: Request) -> Response {
        Self::initiate(&b, "enterprises", &slug, req).await
    }

    // ----------------------------------------------------------- consume

    async fn consume(b: &B, kind: &str, name: &str, req: Request) -> Response {
        let path = req.uri().path().to_owned();
        let r = match Self::read(b, req).await {
            Ok(r) => r,
            Err(e) => return e,
        };
        let owner = match Self::owner_of(b, kind, name).await {
            Ok(o) => o,
            Err(e) => return e,
        };
        let cookie_name = Pages::cookie_name(&r.names);
        let Some(browser) = r.cookies.get(cookie_name).map(str::to_owned) else {
            if r.param("gv_repost") == "1" {
                return Self::fail(&owner, Failure::Invalid);
            }
            return Pages::repost(&path, &[("SAMLResponse", r.param("SAMLResponse")), ("RelayState", r.param("RelayState"))]);
        };
        let current = match Self::current(b, &r).await {
            Ok(c) => c,
            Err(e) => return e,
        };
        let Some(current) = current else { return Self::sign_in_redirect(&owner.sso_path()) };
        let provider = match b.sso().provider(owner.target()).await {
            Ok(Some(p)) => p,
            Ok(None) => return Self::fail(&owner, Failure::NotConfigured),
            Err(_) => return Reply::unavailable(),
        };
        let now = Self::now(b);
        let sp = owner.service_provider(&b.sso_config().web_base);
        let assertion = match b.assertion_verifier().verify(&provider, &sp, r.param("SAMLResponse"), now) {
            Ok(a) => a,
            Err(AssertionError::Unsuccessful) => return Self::fail(&owner, Failure::Unsuccessful),
            Err(_) => return Self::fail(&owner, Failure::Invalid),
        };
        let finished = match b.sso_login().finish_saml(owner.target(), r.param("RelayState"), &browser, &assertion, now).await {
            Ok(Ok(f)) => f,
            Ok(Err(SsoLoginError::Expired | SsoLoginError::UnknownState)) => return Self::fail(&owner, Failure::Expired),
            Ok(Err(_)) => return Self::fail(&owner, Failure::Invalid),
            Err(_) => return Reply::unavailable(),
        };
        let mut data = assertion.attributes.clone();
        if let Some(format) = &assertion.name_id_format {
            data.append("NameID-Format", format.as_str(), Vec::new());
        }
        // Legacy: SessionNotOnOrAfter, else the provider's session length.
        let expires_at = match assertion.session_expires_at.filter(|t| *t > now) {
            Some(t) => t,
            None => provider.default_session_expiration(now, true),
        };
        let _ = finished.session_expires_at;
        Self::complete(b, &owner, &r, &current, LinkKey::NameId(&assertion.name_id), data, expires_at, finished.return_to).await
    }

    /// Links the identity, records the SSO session and redirects.
    #[allow(clippy::too_many_arguments)]
    async fn complete(
        b: &B,
        owner: &Owner,
        r: &WebRequest,
        current: &CurrentSession,
        key: LinkKey<'_>,
        data: UserData,
        expires_at: i64,
        return_to: Option<String>,
    ) -> Response {
        let now = Self::now(b);
        let who = Linkee { user: UserId(current.account.id), login: &current.account.login };
        let identity = match IdentityLinker::link(b.sso(), owner.target(), who, key, data, &b.sso_config().docs_base, now).await {
            Ok(Ok(i)) => i,
            Ok(Err(_conflict)) => return Self::fail(owner, Failure::Conflict),
            Err(_) => return Reply::unavailable(),
        };
        if IdentityLinker::start_session(b.sso(), identity.id, UserSessionId(current.session.id), expires_at, now).await.is_err() {
            return Reply::unavailable();
        }
        let clear = Self::sso_cookie(r, "", 0);
        Pages::redirect(&return_to.unwrap_or_else(|| match owner {
            Owner::Org(o) => format!("/{}", o.login),
            Owner::Business(_) => "/".to_owned(),
        }), vec![clear])
    }

    /// `POST /orgs/{org}/saml/consume`: the assertion consumer service.
    /// Cross-site, so no CSRF token: the answer is bound to this browser
    /// by the SSO cookie and the relay state instead.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `org`: the organization login.
    /// - `req`: the posted `SAMLResponse` and `RelayState`.
    ///
    /// # Returns
    /// The repost page when the browser's cookies were held back; then a
    /// redirect to `return_to` (or the organization) on success, or to the
    /// SSO page with an error code.
    pub async fn org_consume(State(b): State<Arc<B>>, Path(org): Path<String>, req: Request) -> Response {
        Self::consume(&b, "orgs", &org, req).await
    }

    /// `POST /enterprises/{slug}/saml/consume`.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `slug`: the enterprise slug.
    /// - `req`: the request.
    ///
    /// # Returns
    /// As [`Self::org_consume`].
    pub async fn business_consume(State(b): State<Arc<B>>, Path(slug): Path<String>, req: Request) -> Response {
        Self::consume(&b, "enterprises", &slug, req).await
    }

    // ---------------------------------------------------------- metadata

    async fn metadata(b: &B, kind: &str, name: &str) -> Response {
        let owner = match Self::owner_of(b, kind, name).await {
            Ok(o) => o,
            Err(e) => return e,
        };
        match b.sso().provider(owner.target()).await {
            Ok(Some(_)) => {}
            Ok(None) => return Reply::error(StatusCode::NOT_FOUND, "Not Found"),
            Err(_) => return Reply::unavailable(),
        }
        let xml = SpMetadata::xml(&owner.service_provider(&b.sso_config().web_base), Self::now(b) + 300);
        let mut res = (StatusCode::OK, xml).into_response();
        res.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static("application/samlmetadata+xml; charset=utf-8"));
        res
    }

    /// `GET /orgs/{org}/saml/metadata`.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `org`: the organization login.
    ///
    /// # Returns
    /// The SP metadata XML, 404 without a provider.
    pub async fn org_metadata(State(b): State<Arc<B>>, Path(org): Path<String>) -> Response {
        Self::metadata(&b, "orgs", &org).await
    }

    /// `GET /enterprises/{slug}/saml/metadata`.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `slug`: the enterprise slug.
    ///
    /// # Returns
    /// As [`Self::org_metadata`].
    pub async fn business_metadata(State(b): State<Arc<B>>, Path(slug): Path<String>) -> Response {
        Self::metadata(&b, "enterprises", &slug).await
    }

    // ----------------------------------------------------------- recover

    async fn recover(b: &B, kind: &str, name: &str, req: Request) -> Response {
        let r = match Self::read(b, req).await {
            Ok(r) => r,
            Err(e) => return e,
        };
        let current = match Self::current(b, &r).await {
            Ok(c) => c,
            Err(e) => return e,
        };
        let Some(current) = current else { return Reply::sign_in_required() };
        if let Err(e) = r.verify_csrf(true) {
            return e;
        }
        let owner = match Self::owner_of(b, kind, name).await {
            Ok(o) => o,
            Err(e) => return e,
        };
        let user = current.account.id;
        if !owner.is_admin(user) {
            return Reply::error(StatusCode::NOT_FOUND, "Not Found");
        }
        let now = Self::now(b);
        match b.signin().ports.store().hit(&RECOVER_LIMIT.key(&format!("user:{user}")), &RECOVER_LIMIT, now as u64).await {
            Ok(c) if !c.refused(&RECOVER_LIMIT, now as u64) => {}
            Ok(_) => return Reply::error(StatusCode::TOO_MANY_REQUESTS, "Too many attempts. Please wait a while and try again."),
            Err(_) => return Reply::unavailable(),
        }
        let identity = match b.sso().identities(owner.target(), IdentityQuery::User(UserId(user))).await {
            Ok(list) => list.into_iter().find(|i| i.deleted_at.is_none()),
            Err(_) => return Reply::unavailable(),
        };
        let Some(identity) = identity else {
            return Reply::error(StatusCode::UNPROCESSABLE_ENTITY, "You must have authenticated via SAML SSO at least once.");
        };
        match b.recovery_codes().redeem_code(owner.target(), &RecoveryCodes::hash(r.param("recovery_code"))).await {
            Ok(true) => {}
            Ok(false) => return Reply::error(StatusCode::UNPROCESSABLE_ENTITY, "Your recovery code was invalid."),
            Err(_) => return Reply::unavailable(),
        }
        if IdentityLinker::start_session(b.sso(), identity.id, UserSessionId(current.session.id), now + RECOVERY_SESSION_SECS, now)
            .await
            .is_err()
        {
            return Reply::unavailable();
        }
        Reply::ok(json!({ "status": "recovered", "message": "Your recovery code was accepted." })).into_response()
    }

    /// `POST /orgs/{org}/saml/recover` with `recovery_code`: an owner who
    /// has signed in with SSO before skips it for 24 hours.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `org`: the organization login.
    /// - `req`: the request (session CSRF token required).
    ///
    /// # Returns
    /// JSON; 422 with the legacy message for a wrong or used code, 429 over
    /// the attempt limit, 404 for non-owners.
    pub async fn org_recover(State(b): State<Arc<B>>, Path(org): Path<String>, req: Request) -> Response {
        Self::recover(&b, "orgs", &org, req).await
    }

    /// `POST /enterprises/{slug}/saml/recover`.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `slug`: the enterprise slug.
    /// - `req`: the request.
    ///
    /// # Returns
    /// As [`Self::org_recover`].
    pub async fn business_recover(State(b): State<Arc<B>>, Path(slug): Path<String>, req: Request) -> Response {
        Self::recover(&b, "enterprises", &slug, req).await
    }

    // --------------------------------------------------------- authorize

    async fn authorize(b: &B, kind: &str, name: &str, req: Request) -> Response {
        let r = match Self::read(b, req).await {
            Ok(r) => r,
            Err(e) => return e,
        };
        let current = match Self::current(b, &r).await {
            Ok(c) => c,
            Err(e) => return e,
        };
        let Some(current) = current else { return Reply::sign_in_required() };
        if let Err(e) = r.verify_csrf(true) {
            return e;
        }
        let owner = match Self::owner_of(b, kind, name).await {
            Ok(o) => o,
            Err(e) => return e,
        };
        let user = current.account.id;
        let now = Self::now(b);
        let sealed = SealedAuthorizationRequests { codec: b.secrets() };
        let Some(request) = sealed.open(r.param("authorization_request"), UserId(user), now) else {
            return Reply::error(StatusCode::UNPROCESSABLE_ENTITY, "Your authorization request is expired or invalid. Try again.");
        };
        if ProviderTarget::Org(request.org) != owner.target() && !Self::org_in_owner(&owner, request.org) {
            return Reply::error(StatusCode::UNPROCESSABLE_ENTITY, "Your authorization request is expired or invalid. Try again.");
        }
        match owner.session_state(b.sso(), user, current.session.id, now).await {
            Ok((_, true)) => {}
            Ok(_) => return Reply::error(StatusCode::FORBIDDEN, "Single sign-on is required first."),
            Err(_) => return Reply::unavailable(),
        }
        match CredentialGrant::grant(b.sso(), request.org, &request.credential, UserId(user), false, now).await {
            Ok(_) => Reply::ok(json!({
                "status": "authorized",
                "credential_type": Self::credential_noun(&request.credential),
            }))
            .into_response(),
            Err(_) => Reply::unavailable(),
        }
    }

    /// `POST /orgs/{org}/sso/authorize` with `authorization_request` (from
    /// the `X-GitVault-SSO` URL): authorizes the token or key for the
    /// organization once this browser has an active SSO session.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `org`: the organization login.
    /// - `req`: the request (session CSRF token required).
    ///
    /// # Returns
    /// JSON naming the credential type, or the refusal.
    pub async fn org_authorize(State(b): State<Arc<B>>, Path(org): Path<String>, req: Request) -> Response {
        Self::authorize(&b, "orgs", &org, req).await
    }

    /// `POST /enterprises/{slug}/sso/authorize`.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `slug`: the enterprise slug.
    /// - `req`: the request.
    ///
    /// # Returns
    /// As [`Self::org_authorize`].
    pub async fn business_authorize(State(b): State<Arc<B>>, Path(slug): Path<String>, req: Request) -> Response {
        Self::authorize(&b, "enterprises", &slug, req).await
    }

    // -------------------------------------------------------------- OIDC

    fn callback_url(b: &B) -> String {
        format!("{}/auth/oidc/callback", b.sso_config().web_base.trim_end_matches('/'))
    }

    /// `POST /enterprises/{slug}/oidc/initiate`: like SAML initiate, with
    /// `state`, `nonce` and PKCE.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `slug`: the enterprise slug.
    /// - `req`: the request.
    ///
    /// # Returns
    /// A redirect to the provider's authorization endpoint with the SSO
    /// cookie, or as SAML initiate.
    pub async fn oidc_initiate(State(b): State<Arc<B>>, Path(slug): Path<String>, req: Request) -> Response {
        let b = &*b;
        let r = match Self::read(b, req).await {
            Ok(r) => r,
            Err(e) => return e,
        };
        let owner = match Self::owner_of(b, "enterprises", &slug).await {
            Ok(o) => o,
            Err(e) => return e,
        };
        let Owner::Business(business) = &owner else { return Reply::error(StatusCode::NOT_FOUND, "Not Found") };
        let current = match Self::current(b, &r).await {
            Ok(c) => c,
            Err(e) => return e,
        };
        if current.is_none() {
            return Self::sign_in_redirect(&owner.sso_path());
        }
        if r.verify_csrf(true).is_err() {
            return Self::fail(&owner, Failure::Expired);
        }
        let provider = match b.oidc_providers().oidc_provider(business.id).await {
            Ok(Some(p)) => p,
            Ok(None) => return Self::fail(&owner, Failure::NotConfigured),
            Err(_) => return Reply::unavailable(),
        };
        let now = Self::now(b);
        let discovery = match b.oidc_client().discover(&provider.issuer, now).await {
            Ok(d) => d,
            Err(_) => return Self::fail(&owner, Failure::Invalid),
        };
        let start = match b.sso_login().begin_oidc(owner.target(), r.return_to(), now).await {
            Ok(s) => s,
            Err(_) => return Reply::unavailable(),
        };
        let url = OidcClient::<B::Http>::authorize_url(&discovery, &provider, &start, &Self::callback_url(b));
        Pages::redirect(&url, vec![Self::sso_cookie(&r, &start.browser_cookie, Pages::COOKIE_SECS)])
    }

    /// `POST /auth/oidc/callback` (`form_post`): `code` and `state`, or an
    /// `error`.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `req`: the posted fields.
    ///
    /// # Returns
    /// The repost page when cookies were held back; then a redirect to
    /// `return_to` (or the enterprise) on success, or to the SSO page with
    /// an error code. An unknown `state` goes to the home page.
    pub async fn oidc_callback(State(b): State<Arc<B>>, req: Request) -> Response {
        let b = &*b;
        let path = req.uri().path().to_owned();
        let r = match Self::read(b, req).await {
            Ok(r) => r,
            Err(e) => return e,
        };
        let Some(browser) = r.cookies.get(Pages::cookie_name(&r.names)).map(str::to_owned) else {
            if r.param("gv_repost") == "1" {
                return Pages::redirect("/", Vec::new());
            }
            let fields: Vec<(&str, &str)> =
                ["code", "state", "error", "error_description"].iter().map(|k| (*k, r.param(k))).filter(|(_, v)| !v.is_empty()).collect();
            return Pages::repost(&path, &fields);
        };
        let now = Self::now(b);
        let pending = match b.sso_login().take_oidc(r.param("state"), &browser, now).await {
            Ok(Ok(p)) => p,
            Ok(Err(_)) => return Pages::redirect("/", vec![Self::sso_cookie(&r, "", 0)]),
            Err(_) => return Reply::unavailable(),
        };
        let ProviderTarget::Business(biz) = pending.target else { return Pages::redirect("/", Vec::new()) };
        let business = match b.business_by_id(biz).await {
            Ok(Some(x)) => x,
            Ok(None) => return Pages::redirect("/", Vec::new()),
            Err(_) => return Reply::unavailable(),
        };
        let owner = Owner::Business(business);
        if !r.param("error").is_empty() || r.param("code").is_empty() {
            return Self::fail(&owner, Failure::Unsuccessful);
        }
        let current = match Self::current(b, &r).await {
            Ok(c) => c,
            Err(e) => return e,
        };
        let Some(current) = current else { return Self::sign_in_redirect(&owner.sso_path()) };
        let provider = match b.oidc_providers().oidc_provider(biz).await {
            Ok(Some(p)) => p,
            Ok(None) => return Self::fail(&owner, Failure::NotConfigured),
            Err(_) => return Reply::unavailable(),
        };
        let secret = match &provider.client_secret {
            Some(sealed) => match OidcSecrets::open(b.secrets(), biz, sealed) {
                Ok(s) => Some(s),
                Err(_) => return Self::fail(&owner, Failure::Invalid),
            },
            None => None,
        };
        let claims = match b
            .oidc_client()
            .redeem(&provider, secret.as_deref(), r.param("code"), &pending.code_verifier, &Self::callback_url(b), now)
            .await
        {
            Ok(c) => c,
            Err(_) => return Self::fail(&owner, Failure::Invalid),
        };
        let finished = match b.sso_login().finish_oidc(pending, claims.nonce.as_deref(), claims.expires_at) {
            Ok(f) => f,
            Err(_) => return Self::fail(&owner, Failure::Invalid),
        };
        let mut data = UserData::default();
        if let Some(e) = &claims.email {
            data.append("emails", e.as_str(), Vec::new());
        }
        if let Some(n) = &claims.name {
            data.append("full_name", n.as_str(), Vec::new());
        }
        data.append("sub", claims.subject.as_str(), Vec::new());
        Self::complete(b, &owner, &r, &current, LinkKey::ExternalId(&claims.link_id), data, finished.session_expires_at, finished.return_to)
            .await
    }
}
