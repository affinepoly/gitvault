//! Authentication as an app: `Authorization: Bearer <JWT>`.
//!
//! `login_from_integration_assertion` (app/api/app/user_login_dependency.rb:298-308):
//! the assertion is `Api::RequestCredentials.token_from_scheme(env, "bearer")`
//! (request_credentials.rb:37-45: Rack splits the header once on a space and
//! lowercases the scheme; anything but `bearer` with a value is no
//! assertion, which then fails to decode). Verification is
//! `AppService::authenticate_app` (`Api::IntegrationAssertion#valid?`). A
//! failure is a 401 with the assertion's message, or a 404 for
//! `:not_found` ("Integration not found").
//!
//! The JWT is never logged or echoed.

use std::sync::Arc;

use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use axum::http::{header, HeaderMap};
use axum::response::Response;

use gitvault_api::response::ApiError;
use gitvault_apps::{Integration, JwtError, TokenError};

use crate::AppsBackend;

/// The app the request is authenticated as.
#[derive(Clone, Debug)]
pub struct AppJwt(pub Integration);

/// `token_from_scheme(env, "bearer")`.
fn bearer(headers: &HeaderMap) -> Option<&str> {
    let v = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let (scheme, value) = v.split_once(' ')?;
    scheme.eq_ignore_ascii_case("bearer").then_some(value)
}

/// The error for a failed assertion.
pub fn jwt_error(e: &TokenError) -> ApiError {
    match e {
        TokenError::Unauthenticated(JwtError::NotFound) => ApiError::new(404, JwtError::NotFound.message()),
        TokenError::Unauthenticated(j) => ApiError::new(401, j.message()),
        TokenError::Storage(s) => ApiError::from_service(&gitvault_core::ServiceError::from(s.clone())),
        other => ApiError::new(other.status(), other.message()),
    }
}

impl<B: AppsBackend> FromRequestParts<Arc<B>> for AppJwt {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, b: &Arc<B>) -> Result<Self, Self::Rejection> {
        let assertion = bearer(&parts.headers).unwrap_or("");
        b.service()
            .authenticate_app(assertion, b.now())
            .await
            .map(AppJwt)
            .map_err(|e| jwt_error(&e).render(&b.config().api))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bearer_scheme_only() {
        let mut h = HeaderMap::new();
        assert_eq!(bearer(&h), None);
        h.insert(header::AUTHORIZATION, "BEARER a.b.c".parse().unwrap());
        assert_eq!(bearer(&h), Some("a.b.c"));
        h.insert(header::AUTHORIZATION, "token a.b.c".parse().unwrap());
        assert_eq!(bearer(&h), None);
    }
}
