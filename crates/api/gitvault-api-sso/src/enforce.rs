//! The SAML enforcement responses.

use axum::http::header::CONTENT_TYPE;
use axum::http::{HeaderName, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};

use gitvault_api::response::ApiError;
use gitvault_api::ApiConfig;
use gitvault_orgs::{OrgId, OrgStore};
use gitvault_sso::enforcement::{check_credential, partial_results_header, CredentialCheck, SsoDecision, HELP_PATH, SSO_HEADER};
use gitvault_sso::store::{AccountFacts, AuthorizationRequests, SsoStore};

/// The 403 (authorization.rb:1820-1872): the message, the SSO help page as
/// `documentation_url`, and `X-GitVault-SSO`.
pub fn sso_forbidden(cfg: &ApiConfig, header: &str, message: &str) -> Response {
    // serde_json maps sort keys; the body is built in legacy order instead.
    let body = format!(
        "{{\"message\":{},\"documentation_url\":{},\"status\":\"403\"}}",
        serde_json::to_string(message).expect("json"),
        serde_json::to_string(&format!("{}{HELP_PATH}", cfg.docs_base)).expect("json"),
    );
    let mut res = (StatusCode::FORBIDDEN, body).into_response();
    res.headers_mut().insert(CONTENT_TYPE, HeaderValue::from_static("application/json; charset=utf-8"));
    if let Ok(v) = HeaderValue::from_str(header) {
        res.headers_mut().insert(HeaderName::from_static(SSO_HEADER), v);
    }
    res
}

/// Runs the credential rule for a request against an organization
/// resource. `Err` is the response to send: the SSO 403, or the endpoint's
/// 404 for a browser session without SSO.
pub async fn enforce<S, O, F, A>(
    cfg: &ApiConfig,
    store: &S,
    orgs: &O,
    facts: &F,
    requests: &A,
    check: &CredentialCheck<'_>,
) -> Result<(), Response>
where
    S: SsoStore,
    O: OrgStore + Sync,
    F: AccountFacts,
    A: AuthorizationRequests,
{
    match check_credential(store, orgs, facts, requests, check).await {
        Ok(SsoDecision::Allow) => Ok(()),
        Ok(SsoDecision::Forbidden { header, message }) => Err(sso_forbidden(cfg, &header, &message)),
        Ok(SsoDecision::NotFound) => Err(ApiError::not_found().render(cfg)),
        Err(_) => Err(ApiError::status(500).render(cfg)),
    }
}

/// The partial-results header for a list that left out the resources of
/// these organizations; `None` when it left out nothing.
pub fn partial_results(org_ids: &[OrgId]) -> Option<(HeaderName, HeaderValue)> {
    if org_ids.is_empty() {
        return None;
    }
    let v = HeaderValue::from_str(&partial_results_header(org_ids)).ok()?;
    Some((HeaderName::from_static(SSO_HEADER), v))
}
