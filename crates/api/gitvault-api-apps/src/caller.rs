//! Who is calling a token-authenticated endpoint, in the terms the legacy
//! roles use (`using_basic_auth?`, `using_personal_access_token?`,
//! `using_auth_via_integration?`, `user.installation`).

use axum::http::HeaderMap;

use gitvault_api::response::ApiError;
use gitvault_api::shared::request::{principal, Authed};
use gitvault_apps::{AccessGrant, IntegrationId};
use gitvault_auth::format::TokenKind;
use gitvault_core::auth::{Credential, Principal};

use crate::AppsBackend;

/// How a user authenticated.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UserAuth {
    /// Basic auth or a session: does not narrow.
    Basic,
    /// Classic personal access token or OAuth app token, with its scopes.
    Scoped(Vec<String>),
    /// Fine-grained personal access token.
    FineGrained,
    /// User-to-server token of this app (`using_auth_via_integration?`).
    App(IntegrationId),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Caller {
    Anonymous,
    User { id: u64, auth: UserAuth },
    /// A server-to-server token (`user.installation`), acting as `bot_id`.
    Installation { grant: AccessGrant, bot_id: u64 },
}

impl Caller {
    pub fn user_id(&self) -> Option<u64> {
        match self {
            Caller::User { id, .. } => Some(*id),
            _ => None,
        }
    }

    /// `scope?(user, scope)`: true unless the credential has scopes that do
    /// not satisfy `scope`.
    pub fn scope(&self, scope: &str) -> bool {
        match self {
            Caller::User { auth: UserAuth::Scoped(s), .. } => gitvault_auth::scopes::satisfies(s, scope),
            _ => true,
        }
    }
}

/// The caller of this request: the middleware's outcome, else the header.
pub fn caller<B: AppsBackend>(b: &B, authed: &Authed, headers: &HeaderMap) -> Result<Caller, ApiError> {
    let p = principal(authed, b.authn(), headers)?;
    let token = authed.0.as_ref().and_then(|o| o.token.as_ref());
    Ok(match &p {
        Principal::Anonymous => Caller::Anonymous,
        Principal::Installation { bot_id, .. } => match b.installation_grant(&p) {
            Some(grant) => Caller::Installation { grant, bot_id: *bot_id },
            None => return Err(ApiError::new(401, "Bad credentials")),
        },
        Principal::Actor { id, credential: Credential::Full } => Caller::User { id: *id, auth: UserAuth::Basic },
        Principal::Actor { id, credential: Credential::Grant(_) } => {
            let auth = match token {
                Some(t) if t.kind == TokenKind::UserToServer => match b.user_token_app(t) {
                    Some(app) => UserAuth::App(app),
                    None => return Err(ApiError::new(401, "Bad credentials")),
                },
                Some(t) if t.kind == TokenKind::FineGrained => UserAuth::FineGrained,
                Some(t) => UserAuth::Scoped(t.scopes.clone().unwrap_or_default()),
                // A grant without token facts (header fallback): treat as the
                // narrowest classic token.
                None => UserAuth::Scoped(Vec::new()),
            };
            Caller::User { id: *id, auth }
        }
    })
}
