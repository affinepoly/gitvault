//! Request steps: the caller, the repository, and `control_access`.
//!
//! `deliver_authorization_error!` (app/platform/authorization.rb:423): a
//! challenged anonymous caller gets 401; a forbidden message gives 403;
//! otherwise 404. A narrowing credential whose user would be allowed gets the
//! credential's 403 message (`server_to_server_authorizer.rb:37`,
//! `user_programmatic_access_authorizer.rb:10`).

use axum::http::HeaderMap;

use gitvault_api::shared::request::{allowed, principal, Authed};
use gitvault_api::Backend;
use gitvault_core::auth::{Action, Credential, CredentialKind, Principal};
use gitvault_core::RepoId;
use gitvault_repos::service::find_active;
use gitvault_repos::{Account, AccountLookup, Repository, StoreError};

use crate::error::Fail;
use crate::{AdminPolicy, RepoAdminBackend, UserGrant};

/// `forbid: true` default message (authorization.rb:1897).
pub const FORBID_MESSAGE: &str = "Must have admin rights to Repository.";

pub fn store(e: StoreError) -> Fail {
    match e {
        StoreError::Unavailable(_) => Fail::status(503),
        _ => Fail::status(500),
    }
}

pub fn who<B: RepoAdminBackend>(b: &B, authed: &Authed, headers: &HeaderMap) -> Result<Principal, Fail> {
    Ok(principal(authed, b.api().authn(), headers)?)
}

/// `int_id_param!`: digits only, anything else finds nothing.
pub fn int_id(s: &str) -> Option<u64> {
    if !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit()) {
        s.parse().ok()
    } else {
        None
    }
}

/// `find_repo!`: an unknown or deleted repository is a 404.
pub async fn find_repo<B: RepoAdminBackend>(b: &B, id: &str) -> Result<Repository, Fail> {
    let id = int_id(id).and_then(RepoId::new).ok_or_else(Fail::not_found)?;
    find_active(b.repos(), id).await.map_err(store)?.ok_or_else(Fail::not_found)
}

pub fn can<B: RepoAdminBackend>(b: &B, p: &Principal, action: Action, repo: &Repository) -> bool {
    allowed(b.api(), p, Action::ReadRefs, repo.id) && (action == Action::ReadRefs || allowed(b.api(), p, action, repo.id))
}

/// The user behind a narrowing credential, as a full-credential principal.
fn user_layer(p: &Principal) -> Option<Principal> {
    match p {
        Principal::Actor { id, credential: Credential::Grant(_) } => Some(Principal::actor(*id)),
        _ => None,
    }
}

/// How a denied `control_access` answers.
#[derive(Clone, Copy, Debug, Default)]
pub struct Deny {
    /// `forbid:` set: 403 with [`FORBID_MESSAGE`] instead of 404.
    pub forbid: bool,
    /// `challenge:` set: anonymous callers get 401.
    pub challenge: bool,
}

pub fn denied<B: RepoAdminBackend>(b: &B, p: &Principal, action: Action, repo: &Repository, how: Deny) -> Fail {
    if how.challenge && matches!(p, Principal::Anonymous) {
        return Fail::status(401);
    }
    // An installation that can see the repository lacks the permission.
    if let Principal::Installation { grant, .. } = p {
        if action != Action::ReadRefs && allowed(b.api(), p, Action::ReadRefs, repo.id) {
            return Fail::new(403, grant.0.kind().forbidden_message());
        }
    }
    if let (Some(user), Some(g)) = (user_layer(p), p.grant()) {
        if can(b, &user, action, repo) {
            return Fail::new(403, g.kind().forbidden_message());
        }
    }
    if how.forbid {
        return Fail::new(403, FORBID_MESSAGE);
    }
    Fail::not_found()
}

/// `control_access action, resource: repo, allow_integrations: true,
/// allow_user_via_granular_actor: true`.
pub fn control<B: RepoAdminBackend>(b: &B, p: &Principal, action: Action, repo: &Repository, how: Deny) -> Result<(), Fail> {
    if can(b, p, action, repo) {
        Ok(())
    } else {
        Err(denied(b, p, action, repo, how))
    }
}

/// `forbids_when_user_has_limited_repo_access?` (repository_invitations.rb:149):
/// the repository is public or the caller can read it.
pub fn forbids_limited<B: RepoAdminBackend>(b: &B, p: &Principal, repo: &Repository) -> bool {
    repo.visibility.is_public() || can(b, p, Action::ReadRefs, repo)
}

/// A user-level endpoint with `allow_integrations: false`: anonymous callers
/// get 401 when challenged (else 404), installations the integration 403,
/// and credentials without the grant the credential 403.
pub fn user_only<B: RepoAdminBackend>(b: &B, p: &Principal, grant: Option<UserGrant>, challenge: bool) -> Result<Account, Fail> {
    let id = match p {
        Principal::Anonymous => return Err(if challenge { Fail::status(401) } else { Fail::not_found() }),
        Principal::Installation { .. } => return Err(Fail::new(403, CredentialKind::App.forbidden_message())),
        Principal::Actor { id, .. } => *id,
    };
    if let Some(g) = grant {
        if !b.policy().user_grant(p, g) {
            let kind = p.grant().map_or(CredentialKind::PersonalAccessToken, |g| g.kind());
            return Err(Fail::new(403, kind.forbidden_message()));
        }
    }
    b.accounts().by_id(id).ok_or_else(Fail::not_found)
}

/// `require_authentication!`: 401 for anonymous callers.
pub fn require_authentication(p: &Principal) -> Result<(), Fail> {
    match p {
        Principal::Anonymous => Err(Fail::status(401)),
        _ => Ok(()),
    }
}

/// The viewer's user id for list filtering and serializer options.
pub fn viewer(p: &Principal) -> Option<u64> {
    match p {
        Principal::Actor { id, .. } => Some(*id),
        Principal::Installation { bot_id, .. } => Some(*bot_id),
        Principal::Anonymous => None,
    }
}
