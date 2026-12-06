//! Gist access rules (`config/access_control/gists_access.rb`, roles in
//! `config/access_control/roles.rb:2444-2560`).
//!
//! Every gist endpoint passes `allow_integrations: false`, so installations
//! are refused. Credentials only narrow: a token user needs the gist write
//! permission ([`GistCredentials`]) on top of the user rule.

use gitvault_core::auth::Principal;

use crate::error::GistError;
use crate::model::{Gist, GistComment};
use crate::ports::GistCredentials;

/// The signed-in user, `None` for anonymous callers.
pub fn viewer(principal: &Principal) -> Result<Option<u64>, GistError> {
    match principal {
        Principal::Anonymous => Ok(None),
        Principal::Actor { id, .. } => Ok(Some(*id)),
        Principal::Installation { .. } => Err(GistError::Integration),
    }
}

/// `challenge: true` endpoints: anonymous callers get 401.
pub fn require_user(principal: &Principal) -> Result<u64, GistError> {
    viewer(principal)?.ok_or(GistError::AuthenticationRequired)
}

/// The scope part shared by the writer roles: sessions pass, token users
/// need the gist write permission.
fn credential_writes<C: GistCredentials + ?Sized>(principal: &Principal, creds: &C) -> bool {
    match principal.grant() {
        None => true,
        Some(_) => creds.may_write_gists(principal),
    }
}

/// `:gist_creator`, `:gist_forker`, `:gist_starrer`, `:gist_comment_creator`:
/// a user whose credential may write gists.
pub fn writer<C: GistCredentials + ?Sized>(principal: &Principal, creds: &C) -> Result<u64, GistError> {
    let user = require_user(principal)?;
    if credential_writes(principal, creds) {
        Ok(user)
    } else {
        Err(GistError::Denied)
    }
}

/// `:gist_editor` (`update_gist`, `delete_gist`): the owner, with a credential
/// that may write gists.
pub fn editor<C: GistCredentials + ?Sized>(principal: &Principal, creds: &C, gist: &Gist) -> Result<u64, GistError> {
    let user = require_user(principal)?;
    if gist.owner_id == Some(user) && credential_writes(principal, creds) {
        Ok(user)
    } else {
        Err(GistError::Denied)
    }
}

/// `:gist_comment_editor` (`update_gist_comment`, `delete_gist_comment`):
/// the comment's author.
pub fn comment_editor<C: GistCredentials + ?Sized>(
    principal: &Principal,
    creds: &C,
    comment: &GistComment,
) -> Result<u64, GistError> {
    let user = require_user(principal)?;
    if comment.user_id == user && credential_writes(principal, creds) {
        Ok(user)
    } else {
        Err(GistError::Denied)
    }
}

/// `:gist_private_lister` (`list_user_secret_gists`): the user themself,
/// with a credential that may read their gists (OAuth `gist` scope).
pub fn may_list_secret<C: GistCredentials + ?Sized>(principal: &Principal, creds: &C, target: u64) -> bool {
    matches!(viewer(principal), Ok(Some(u)) if u == target) && credential_writes(principal, creds)
}
