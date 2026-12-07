//! Provider settings (legacy `orgs/security_settings`,
//! `orgs/saml_provider_controller.rb`, `businesses/saml_provider` and
//! `businesses/oidc_provider`): owners only, in sudo mode.
//!
//! Saving a SAML provider issues a fresh set of recovery codes when it has
//! none; they are shown once, and only hashes are kept.

use std::marker::PhantomData;
use std::sync::Arc;

use axum::extract::{Path, Request, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::{json, Value};

use gitvault_saml::IdpCertificate;
use gitvault_signin::CurrentSession;
use gitvault_sso::ids::{ProviderId, ProviderTarget};
use gitvault_sso::oidc::{OidcProvider, OidcProviderStore, OidcSecrets};
use gitvault_sso::provider::{validate, DigestMethod, SamlProvider, SettingsContext, SignatureMethod};
use gitvault_sso::recovery::{RecoveryCodeStore, RecoveryCodes};
use gitvault_sso::store::SsoStore;
use gitvault_web_signin::request::{Reply, WebRequest};

use crate::handlers::SsoHandlers;
use crate::owner::Owner;
use crate::WebSsoBackend;

/// The settings endpoints, as associated functions over a backend.
pub struct SettingsHandlers<B>(PhantomData<B>);

impl<B: WebSsoBackend> SettingsHandlers<B> {
    /// Reads the request and checks: signed in, CSRF (writes), an owner,
    /// and sudo mode for writes.
    async fn admin(b: &B, kind: &str, name: &str, req: Request) -> Result<(WebRequest, CurrentSession, Owner), Response> {
        let r = SsoHandlers::<B>::read(b, req).await?;
        let Some(current) = SsoHandlers::<B>::current(b, &r).await? else { return Err(Reply::sign_in_required()) };
        let write = r.method != axum::http::Method::GET;
        if write {
            r.verify_csrf(true)?;
        }
        let owner = match kind {
            "orgs" => Owner::org(b, name).await,
            _ => Owner::business(b, name).await,
        };
        let owner = match owner {
            Ok(Some(o)) if o.is_admin(current.account.id) => o,
            Ok(_) => return Err(Reply::error(StatusCode::NOT_FOUND, "Not Found")),
            Err(_) => return Err(Reply::unavailable()),
        };
        if write {
            match b.signin().use_sudo(&current).await {
                Ok(true) => {}
                Ok(false) => return Err(Reply::sudo_required()),
                Err(_) => return Err(Reply::unavailable()),
            }
        }
        Ok((r, current, owner))
    }

    fn saml_json(b: &B, owner: &Owner, p: Option<&SamlProvider>, remaining: usize) -> Value {
        let sp = owner.service_provider(&b.sso_config().web_base);
        json!({
            "service_provider": {
                "entity_id": sp.entity_id,
                "acs_url": sp.acs_url,
                "metadata_url": format!("{}/saml/metadata", sp.entity_id),
            },
            "provider": p.map(|p| json!({
                "sso_url": p.sso_url,
                "issuer": p.issuer,
                "idp_certificate": p.idp_certificate,
                "signature_method": p.signature_method.uri(),
                "digest_method": p.digest_method.uri(),
                "enforced": p.is_enforced(),
                "session_length_in_minutes": p.session_length_in_minutes,
                "updated_at": p.updated_at,
            })),
            "recovery_codes_remaining": remaining,
        })
    }

    async fn show(b: &B, kind: &str, name: &str, req: Request) -> Response {
        let (_, _, owner) = match Self::admin(b, kind, name, req).await {
            Ok(x) => x,
            Err(e) => return e,
        };
        let provider = match b.sso().provider(owner.target()).await {
            Ok(p) => p,
            Err(_) => return Reply::unavailable(),
        };
        let remaining = match b.recovery_codes().remaining_codes(owner.target()).await {
            Ok(n) => n,
            Err(_) => return Reply::unavailable(),
        };
        Reply::ok(Self::saml_json(b, &owner, provider.as_ref(), remaining)).into_response()
    }

    fn invalid(messages: Vec<String>) -> Response {
        Reply::new(StatusCode::UNPROCESSABLE_ENTITY, json!({ "error": messages.join(", "), "errors": messages })).into_response()
    }

    async fn update(b: &B, kind: &str, name: &str, req: Request) -> Response {
        let (r, _, owner) = match Self::admin(b, kind, name, req).await {
            Ok(x) => x,
            Err(e) => return e,
        };
        let target = owner.target();
        let now = b.signin().now() as i64;
        let previous = match b.sso().provider(target).await {
            Ok(p) => p,
            Err(_) => return Reply::unavailable(),
        };
        let mut p = previous.clone().unwrap_or_else(|| SamlProvider::new(ProviderId(0), target, "", "", now));
        p.sso_url = r.param("sso_url").trim().to_owned();
        let issuer = r.param("issuer").trim();
        p.issuer = (!issuer.is_empty()).then(|| issuer.to_owned());
        p.idp_certificate = r.param("idp_certificate").trim().to_owned();
        let mut errors = Vec::new();
        if let Some(v) = r.params.get("signature_method") {
            match SignatureMethod::from_uri(v) {
                Some(m) => p.signature_method = m,
                None => errors.push("Signature method is not included in the list".to_owned()),
            }
        }
        if let Some(v) = r.params.get("digest_method") {
            match DigestMethod::from_uri(v) {
                Some(m) => p.digest_method = m,
                None => errors.push("Digest method is not included in the list".to_owned()),
            }
        }
        if let ProviderTarget::Org(_) = target {
            p.enforced = matches!(r.param("enforced"), "1" | "true" | "on");
            p.session_length_in_minutes = match r.param("session_length_in_minutes") {
                "" => None,
                s => match s.parse::<i64>() {
                    Ok(n) => Some(n),
                    Err(_) => {
                        errors.push("Session length in minutes is not a number".to_owned());
                        None
                    }
                },
            };
        }
        let business_oidc_enabled = match target {
            ProviderTarget::Business(id) => match b.oidc_providers().oidc_provider(id).await {
                Ok(o) => o.is_some(),
                Err(_) => return Reply::unavailable(),
            },
            ProviderTarget::Org(_) => false,
        };
        let ctx = SettingsContext { previous: previous.as_ref(), must_test: false, tested: false, business_oidc_enabled };
        errors.extend(validate(&p, &ctx).iter().map(|e| e.full_message()));
        if errors.is_empty() && IdpCertificate::der(&p.idp_certificate).is_none() {
            errors.push("Idp certificate must be a valid X509 formatted certificate".to_owned());
        }
        if !errors.is_empty() {
            return Self::invalid(errors);
        }
        p.updated_at = now;
        if b.sso().save_provider(p.clone()).await.is_err() {
            return Reply::unavailable();
        }
        let mut body = Self::saml_json(b, &owner, Some(&p), 0);
        let remaining = match b.recovery_codes().remaining_codes(target).await {
            Ok(n) => n,
            Err(_) => return Reply::unavailable(),
        };
        if remaining == 0 {
            let (shown, hashes) = RecoveryCodes::generate();
            if b.recovery_codes().replace_codes(target, hashes).await.is_err() {
                return Reply::unavailable();
            }
            body["recovery_codes"] = json!(shown);
            body["recovery_codes_remaining"] = json!(RecoveryCodes::COUNT);
        } else {
            body["recovery_codes_remaining"] = json!(remaining);
        }
        Reply::ok(body).into_response()
    }

    async fn delete(b: &B, kind: &str, name: &str, req: Request) -> Response {
        let (_, _, owner) = match Self::admin(b, kind, name, req).await {
            Ok(x) => x,
            Err(e) => return e,
        };
        match b.sso().delete_provider(owner.target()).await {
            Ok(_) => {}
            Err(_) => return Reply::unavailable(),
        }
        if b.recovery_codes().replace_codes(owner.target(), Vec::new()).await.is_err() {
            return Reply::unavailable();
        }
        Reply::ok(json!({ "status": "deleted" })).into_response()
    }

    async fn regenerate(b: &B, kind: &str, name: &str, req: Request) -> Response {
        let (_, _, owner) = match Self::admin(b, kind, name, req).await {
            Ok(x) => x,
            Err(e) => return e,
        };
        match b.sso().provider(owner.target()).await {
            Ok(Some(_)) => {}
            Ok(None) => return Reply::error(StatusCode::NOT_FOUND, "Not Found"),
            Err(_) => return Reply::unavailable(),
        }
        let (shown, hashes) = RecoveryCodes::generate();
        if b.recovery_codes().replace_codes(owner.target(), hashes).await.is_err() {
            return Reply::unavailable();
        }
        Reply::ok(json!({ "recovery_codes": shown, "recovery_codes_remaining": RecoveryCodes::COUNT })).into_response()
    }

    /// `GET /organizations/{org}/settings/saml_provider`.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `org`: the organization login.
    /// - `req`: the request.
    ///
    /// # Returns
    /// The SP URLs, the provider (or `null`) and how many recovery codes
    /// remain; 404 for non-owners.
    pub async fn org_show(State(b): State<Arc<B>>, Path(org): Path<String>, req: Request) -> Response {
        Self::show(&b, "orgs", &org, req).await
    }

    /// `PUT /organizations/{org}/settings/saml_provider` with `sso_url`,
    /// `issuer`, `idp_certificate`, `signature_method`, `digest_method`,
    /// `enforced` and `session_length_in_minutes`.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `org`: the organization login.
    /// - `req`: the request (CSRF token, sudo mode).
    ///
    /// # Returns
    /// As show, plus `recovery_codes` when new ones were issued; 422 with
    /// the legacy validation messages.
    pub async fn org_update(State(b): State<Arc<B>>, Path(org): Path<String>, req: Request) -> Response {
        Self::update(&b, "orgs", &org, req).await
    }

    /// `DELETE /organizations/{org}/settings/saml_provider`: disables SAML
    /// SSO and drops the recovery codes.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `org`: the organization login.
    /// - `req`: the request (CSRF token, sudo mode).
    ///
    /// # Returns
    /// `{"status": "deleted"}`.
    pub async fn org_delete(State(b): State<Arc<B>>, Path(org): Path<String>, req: Request) -> Response {
        Self::delete(&b, "orgs", &org, req).await
    }

    /// `POST /organizations/{org}/settings/saml_provider/regenerate_recovery_codes`.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `org`: the organization login.
    /// - `req`: the request (CSRF token, sudo mode).
    ///
    /// # Returns
    /// The new codes, shown once; the old ones stop working.
    pub async fn org_regenerate(State(b): State<Arc<B>>, Path(org): Path<String>, req: Request) -> Response {
        Self::regenerate(&b, "orgs", &org, req).await
    }

    /// `GET /enterprises/{slug}/settings/saml_provider`.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `slug`: the enterprise slug.
    /// - `req`: the request.
    ///
    /// # Returns
    /// As [`Self::org_show`].
    pub async fn business_show(State(b): State<Arc<B>>, Path(slug): Path<String>, req: Request) -> Response {
        Self::show(&b, "enterprises", &slug, req).await
    }

    /// `PUT /enterprises/{slug}/settings/saml_provider`.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `slug`: the enterprise slug.
    /// - `req`: the request.
    ///
    /// # Returns
    /// As [`Self::org_update`]; refused while OIDC is configured.
    pub async fn business_update(State(b): State<Arc<B>>, Path(slug): Path<String>, req: Request) -> Response {
        Self::update(&b, "enterprises", &slug, req).await
    }

    /// `DELETE /enterprises/{slug}/settings/saml_provider`.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `slug`: the enterprise slug.
    /// - `req`: the request.
    ///
    /// # Returns
    /// As [`Self::org_delete`].
    pub async fn business_delete(State(b): State<Arc<B>>, Path(slug): Path<String>, req: Request) -> Response {
        Self::delete(&b, "enterprises", &slug, req).await
    }

    /// `POST /enterprises/{slug}/settings/saml_provider/regenerate_recovery_codes`.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `slug`: the enterprise slug.
    /// - `req`: the request.
    ///
    /// # Returns
    /// As [`Self::org_regenerate`].
    pub async fn business_regenerate(State(b): State<Arc<B>>, Path(slug): Path<String>, req: Request) -> Response {
        Self::regenerate(&b, "enterprises", &slug, req).await
    }

    fn oidc_json(p: Option<&OidcProvider>) -> Value {
        json!({
            "provider": p.map(|p| json!({
                "issuer": p.issuer,
                "client_id": p.client_id,
                "has_client_secret": p.client_secret.is_some(),
                "subject_claim": p.subject_claim,
                "updated_at": p.updated_at,
            })),
        })
    }

    /// `GET /enterprises/{slug}/settings/oidc_provider`.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `slug`: the enterprise slug.
    /// - `req`: the request.
    ///
    /// # Returns
    /// The provider without its secret (only whether one is set).
    pub async fn oidc_show(State(b): State<Arc<B>>, Path(slug): Path<String>, req: Request) -> Response {
        let (_, _, owner) = match Self::admin(&b, "enterprises", &slug, req).await {
            Ok(x) => x,
            Err(e) => return e,
        };
        let Owner::Business(biz) = owner else { return Reply::error(StatusCode::NOT_FOUND, "Not Found") };
        match b.oidc_providers().oidc_provider(biz.id).await {
            Ok(p) => Reply::ok(Self::oidc_json(p.as_ref())).into_response(),
            Err(_) => Reply::unavailable(),
        }
    }

    /// `PUT /enterprises/{slug}/settings/oidc_provider` with `issuer`,
    /// `client_id`, `client_secret` (empty keeps the stored one) and
    /// `subject_claim` (default `sub`).
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `slug`: the enterprise slug.
    /// - `req`: the request (CSRF token, sudo mode).
    ///
    /// # Returns
    /// The saved provider; 422 when SAML is configured or a field is
    /// invalid. The issuer must be `https://` (or `http://` when the
    /// deployment allows insecure IdPs).
    pub async fn oidc_update(State(b): State<Arc<B>>, Path(slug): Path<String>, req: Request) -> Response {
        let (r, _, owner) = match Self::admin(&b, "enterprises", &slug, req).await {
            Ok(x) => x,
            Err(e) => return e,
        };
        let Owner::Business(biz) = owner else { return Reply::error(StatusCode::NOT_FOUND, "Not Found") };
        let now = b.signin().now() as i64;
        let mut errors = Vec::new();
        match b.sso().provider(ProviderTarget::Business(biz.id)).await {
            Ok(Some(_)) => errors.push("Business cannot enable both SAML and OIDC single sign-on".to_owned()),
            Ok(None) => {}
            Err(_) => return Reply::unavailable(),
        }
        let issuer = r.param("issuer").trim().trim_end_matches('/').to_owned();
        let scheme_ok = match url::Url::parse(&issuer) {
            Ok(u) => {
                (u.scheme() == "https" || (u.scheme() == "http" && b.sso_config().allow_insecure_idp))
                    && u.host().is_some()
                    && u.username().is_empty()
                    && u.password().is_none()
                    && u.query().is_none()
                    && u.fragment().is_none()
            }
            Err(_) => false,
        };
        if !scheme_ok || issuer.len() > 255 {
            errors.push("Issuer must be a valid https URL".to_owned());
        }
        let client_id = r.param("client_id").trim().to_owned();
        if client_id.is_empty() || client_id.len() > 255 {
            errors.push("Client can't be blank".to_owned());
        }
        let claim = match r.param("subject_claim").trim() {
            "" => "sub".to_owned(),
            c if c.len() <= 64 && c.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '_') => c.to_owned(),
            _ => {
                errors.push("Subject claim is invalid".to_owned());
                String::new()
            }
        };
        if !errors.is_empty() {
            return Self::invalid(errors);
        }
        let previous = match b.oidc_providers().oidc_provider(biz.id).await {
            Ok(p) => p,
            Err(_) => return Reply::unavailable(),
        };
        let client_secret = match r.param("client_secret") {
            "" => previous.as_ref().and_then(|p| p.client_secret.clone()),
            s => match OidcSecrets::seal(b.secrets(), biz.id, s) {
                Ok(sealed) => Some(sealed),
                Err(_) => return Reply::unavailable(),
            },
        };
        let p = OidcProvider {
            business: biz.id,
            issuer,
            client_id,
            client_secret,
            subject_claim: claim,
            created_at: previous.as_ref().map_or(now, |p| p.created_at),
            updated_at: now,
        };
        if b.oidc_providers().save_oidc_provider(p.clone()).await.is_err() {
            return Reply::unavailable();
        }
        Reply::ok(Self::oidc_json(Some(&p))).into_response()
    }

    /// `DELETE /enterprises/{slug}/settings/oidc_provider`.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `slug`: the enterprise slug.
    /// - `req`: the request (CSRF token, sudo mode).
    ///
    /// # Returns
    /// `{"status": "deleted"}`.
    pub async fn oidc_delete(State(b): State<Arc<B>>, Path(slug): Path<String>, req: Request) -> Response {
        let (_, _, owner) = match Self::admin(&b, "enterprises", &slug, req).await {
            Ok(x) => x,
            Err(e) => return e,
        };
        let Owner::Business(biz) = owner else { return Reply::error(StatusCode::NOT_FOUND, "Not Found") };
        match b.oidc_providers().delete_oidc_provider(biz.id).await {
            Ok(_) => Reply::ok(json!({ "status": "deleted" })).into_response(),
            Err(_) => Reply::unavailable(),
        }
    }
}
