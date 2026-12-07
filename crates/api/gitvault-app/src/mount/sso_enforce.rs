//! SAML SSO enforcement on organization resources
//! (`organization_credential_authorized?`, app/platform/authorization.rb:1808-1874,
//! and the conditional access `:saml` policy for web sessions).
//!
//! The layer runs after authentication, on the rewritten paths: requests
//! under `/organizations/{id}` and under `/repositories/{id}` of a
//! repository an organization owns are checked with
//! `gitvault_sso::enforcement::check_credential` when the caller is a user
//! the organization's SSO applies to:
//! - a token (classic, OAuth, user-to-server) needs an active credential
//!   authorization for the organization; without one the answer is 403
//!   with `X-GitVault-SSO: required; url=…/sso?authorization_request=…`
//!   (the request is sealed, bound to the user, valid one hour);
//! - a browser session needs an active SSO session; without one the answer
//!   is 403 with `X-GitVault-SSO: required; url=…/sso`, which the web app
//!   follows to the SSO page with its own `return_to` (legacy renders the
//!   SSO prompt in place);
//! - password basic authentication gets the legacy refusal;
//! - fine-grained tokens and app installations are exempt, as in legacy.
//!
//! Anonymous callers and people the organization's SSO does not apply to
//! (outside collaborators, non-members) pass unchanged.

use std::sync::Arc;

use axum::extract::{Request, State};
use axum::http::{header, HeaderValue, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

use gitvault_api::auth::AuthOutcome;
use gitvault_auth::format::TokenKind;
use gitvault_core::auth::Principal;
use gitvault_core::ids::RepoId;
use gitvault_orgs::{OrgId, OrgStore, Organization};
use gitvault_repos::model::{AccountKind, Visibility};
use gitvault_repos::store::RepoStore;
use gitvault_sso::authorize::SealedAuthorizationRequests;
use gitvault_sso::credential::{CredentialRef, ResourceVisibility};
use gitvault_sso::enforcement::{check_credential, session_owner, CredentialCheck, SsoCaller, SsoCredential, SsoDecision, HELP_PATH, SSO_HEADER};
use gitvault_sso::ids::{ProviderTarget, UserSessionId};
use gitvault_web_signin::cookies::{CookieNames, RequestCookies};
use gitvault_web_signin::WebSignInBackend;

use super::sso_web::WebSsoMount;
use crate::state::Full;

/// The enforcement layer.
pub struct SsoEnforcement;

impl SsoEnforcement {
    /// The organization a rewritten path belongs to, and the repository's
    /// visibility when it is a repository path.
    async fn org_of(full: &Full, path: &str) -> Option<(Organization, ResourceVisibility)> {
        let mut parts = path.trim_start_matches('/').split('/');
        let kind = parts.next()?;
        let id: u64 = parts.next()?.parse().ok()?;
        let (org_id, visibility) = match kind {
            "organizations" => (id, ResourceVisibility::None),
            "repositories" => {
                let repo = full.core.repos.get(RepoId::new(id)?).await.ok()??;
                if repo.owner_kind != AccountKind::Organization {
                    return None;
                }
                let v = match repo.visibility {
                    Visibility::Public => ResourceVisibility::Public,
                    Visibility::Internal => ResourceVisibility::Internal,
                    Visibility::Private => ResourceVisibility::Private,
                };
                (repo.owner_id, v)
            }
            _ => return None,
        };
        let org = WebSsoMount::found(full.core.orgs.get_org(OrgId(org_id)).await).ok()??;
        Some((org, visibility))
    }

    /// How the caller authenticated, as far as SSO cares.
    async fn caller(full: &Full, outcome: &AuthOutcome, session_key: Option<String>) -> SsoCaller {
        if let Some(t) = &outcome.token {
            return match t.kind {
                TokenKind::FineGrained => SsoCaller::Exempt,
                kind => SsoCaller::Token(SsoCredential {
                    reference: CredentialRef::OauthAccess(t.token_id),
                    personal_access_token: kind == TokenKind::ClassicPat,
                    saml_enforceable: true,
                }),
            };
        }
        match session_key {
            Some(key) => match full.signin().authenticate(&key, "").await {
                Ok(Some(current)) => SsoCaller::WebSession(UserSessionId(current.session.id)),
                _ => SsoCaller::Other,
            },
            None => SsoCaller::Other,
        }
    }

    fn forbidden(full: &Full, header_value: &str, message: &str) -> Response {
        let body = serde_json::json!({
            "message": message,
            "documentation_url": format!("{}{HELP_PATH}", full.api_config().docs_base.trim_end_matches('/')),
        });
        let mut res = (StatusCode::FORBIDDEN, axum::Json(body)).into_response();
        if let Ok(v) = HeaderValue::from_str(header_value) {
            res.headers_mut().insert(SSO_HEADER, v);
        }
        res.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
        res
    }

    /// The middleware.
    ///
    /// # Parameters:
    /// - `full`: the application.
    /// - `req`: the request (after authentication and path rewriting).
    /// - `next`: the rest of the stack.
    ///
    /// # Returns
    /// The endpoint's response, or the SSO refusal.
    pub async fn layer(State(full): State<Arc<Full>>, req: Request, next: Next) -> Response {
        let Some(outcome) = req.extensions().get::<AuthOutcome>().cloned() else { return next.run(req).await };
        let user = match outcome.principal {
            Principal::Actor { id, .. } => id,
            Principal::Anonymous | Principal::Installation { .. } => return next.run(req).await,
        };
        let path = req.uri().path().to_owned();
        let names = CookieNames::for_mode(full.web_config().secure_cookies);
        let session_key = RequestCookies::parse(req.headers()).get(names.session).map(str::to_owned);
        let Some((org, resource)) = Self::org_of(&full, &path).await else { return next.run(req).await };
        let caller = Self::caller(&full, &outcome, session_key).await;
        let store = &full.people.sso.sso;
        let facts = &full.people.sso.facts;
        let owner = match session_owner(store, facts, &org).await {
            Ok(o) => o,
            Err(_) => return Self::unavailable(),
        };
        let owner_name = match owner {
            ProviderTarget::Org(_) => org.login.clone(),
            ProviderTarget::Business(b) => b.0.to_string(),
        };
        let web_base = full.web_sso.config.web_base.clone();
        let check = CredentialCheck {
            org: &org,
            user: gitvault_orgs::UserId(user),
            caller: &caller,
            resource,
            web_base: &web_base,
            owner_name: &owner_name,
            now: full.signin().now() as i64,
        };
        let requests = SealedAuthorizationRequests { codec: &*full.signin.service.ports.codec };
        match check_credential(store, &*full.core.orgs, facts, &requests, &check).await {
            Ok(SsoDecision::Allow) => next.run(req).await,
            Ok(SsoDecision::Forbidden { header, message }) => Self::forbidden(&full, &header, &message),
            Ok(SsoDecision::NotFound) => {
                let kind = match owner {
                    ProviderTarget::Org(_) => "orgs",
                    ProviderTarget::Business(_) => "enterprises",
                };
                let url = format!("{web_base}/{kind}/{owner_name}/sso");
                Self::forbidden(&full, &format!("required; url={url}"), gitvault_sso::enforcement::ENFORCED_MESSAGE)
            }
            Err(_) => Self::unavailable(),
        }
    }

    fn unavailable() -> Response {
        (StatusCode::SERVICE_UNAVAILABLE, axum::Json(serde_json::json!({ "message": "Service unavailable" }))).into_response()
    }
}
