//! Request steps every repository endpoint runs first: who is calling, which
//! repository, and may the caller see it.
//!
//! Authentication happens once, in [`crate::auth::middleware`], which puts an
//! [`AuthOutcome`] in the request extensions. Handlers take [`Authed`] and
//! call [`principal`]. A module router mounted on its own, without the
//! middleware (the per-module tests do this), falls back to reading
//! `Authorization: token|Bearer <t>` through the backend's `Authenticator`,
//! which was the behaviour before the routers were joined.
//!
//! `Principal` is passed through as an opaque value here.

use std::convert::Infallible;

use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use axum::http::{header, HeaderMap};

use gitvault_core::auth::{Action, Authenticator, Authorizer, Decision, Principal};
use gitvault_core::ids::RepoId;
use gitvault_core::ports::{RepoDirectory, RepoInfo};

use crate::auth::AuthOutcome;
use crate::response::ApiError;
use crate::Backend;

/// The outcome of [`crate::auth::middleware`], when it ran for this request.
#[derive(Clone, Debug, Default)]
pub struct Authed(pub Option<AuthOutcome>);

impl<S: Send + Sync> FromRequestParts<S> for Authed {
    type Rejection = Infallible;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Self::Rejection> {
        Ok(Self(parts.extensions.get::<AuthOutcome>().cloned()))
    }
}

pub fn bad_credentials() -> ApiError {
    ApiError::new(401, "Bad credentials")
}

/// The caller. Taken from the middleware's outcome; without it, from the
/// `Authorization` header (see the module docs).
pub fn principal<A: Authenticator + ?Sized>(
    authed: &Authed,
    authn: &A,
    headers: &HeaderMap,
) -> Result<Principal, ApiError> {
    match &authed.0 {
        Some(outcome) => Ok(outcome.principal.clone()),
        None => header_principal(authn, headers),
    }
}

/// `Authorization: token <t>` or `Authorization: Bearer <t>`; anything else
/// in the header is bad credentials. Only for routers mounted without the
/// auth middleware.
fn header_principal<A: Authenticator + ?Sized>(authn: &A, headers: &HeaderMap) -> Result<Principal, ApiError> {
    let credential = match headers.get(header::AUTHORIZATION) {
        None => None,
        Some(v) => {
            let v = v.to_str().map_err(|_| bad_credentials())?;
            let (scheme, token) = v.split_once(' ').ok_or_else(bad_credentials)?;
            if !scheme.eq_ignore_ascii_case("token") && !scheme.eq_ignore_ascii_case("bearer") {
                return Err(bad_credentials());
            }
            Some(token.trim().to_owned())
        }
    };
    authn
        .authenticate(credential.as_deref())
        .map_err(|e| ApiError::from_auth(&e))
}

/// The repository id in the path; anything else is a 404.
pub fn parse_repo_id(id: &str) -> Result<RepoId, ApiError> {
    id.parse::<u64>().ok().and_then(RepoId::new).ok_or_else(ApiError::not_found)
}

/// `find_repo!`: an unknown id is a 404.
pub async fn find_repo<B: Backend + ?Sized>(b: &B, id: &str) -> Result<RepoInfo, ApiError> {
    let repo_id = parse_repo_id(id)?;
    b.directory().get(repo_id).await.ok_or_else(ApiError::not_found)
}

pub fn allowed<B: Backend + ?Sized>(b: &B, p: &Principal, action: Action, repo: RepoId) -> bool {
    b.authz().decide(p, action, repo) == Decision::Allow
}

/// `control_access`: a repository the caller cannot read, or a denied
/// action, is a 404 (fundamental 07, decision 9).
pub fn control_access<B: Backend + ?Sized>(
    b: &B,
    p: &Principal,
    repo: &RepoInfo,
    action: Action,
) -> Result<(), ApiError> {
    if !allowed(b, p, Action::ReadRefs, repo.id) {
        return Err(ApiError::not_found());
    }
    if action != Action::ReadRefs && !allowed(b, p, action, repo.id) {
        return Err(ApiError::not_found());
    }
    Ok(())
}

/// [`find_repo`] then [`control_access`].
pub async fn repo_for<B: Backend + ?Sized>(
    b: &B,
    p: &Principal,
    id: &str,
    action: Action,
) -> Result<RepoInfo, ApiError> {
    let repo = find_repo(b, id).await?;
    control_access(b, p, &repo, action)?;
    Ok(repo)
}
