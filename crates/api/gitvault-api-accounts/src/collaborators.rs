//! `app/api/repository_collaborators.rb` (read endpoints).

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;

use gitvault_api::repos::RError;
use gitvault_api::shared::request::{parse_repo_id, Authed};
use gitvault_authz::{effective_permission, AbilityAction, AbilityStore, RepoFacts, RepoRole, Visibility};
use gitvault_core::auth::{Action, Authorizer, Decision};
use gitvault_core::RepoId;
use gitvault_users::User;

use crate::body::{collaborator_hash, role_name};
use crate::common::*;
use crate::json::Obj;
use crate::AccountsBackend;

/// `find_repo!`, then `list_collaborators` / `see_user_permission`
/// (repos_access.rb:378-393: `repo_resources_writer`). A public repository
/// answers 403 with `public_message` (and 401 to anonymous callers); a
/// private one hides itself with a 404.
async fn repo_for_writer<B: AccountsBackend>(
    b: &B,
    auth: &Authed,
    headers: &HeaderMap,
    id: &str,
    public_message: &str,
) -> Res<(RepoId, RepoFacts)> {
    let p = caller(b, auth, headers)?;
    let repo = parse_repo_id(id)?;
    let facts = b.abilities().repo(repo).map_err(|_| RError::status(500))?.ok_or_else(RError::not_found)?;
    let public = facts.visibility == Visibility::Public;
    let allowed = |a| b.authz().decide(&p, a, repo) == Decision::Allow;
    if !allowed(Action::ReadRefs) {
        return Err(RError::not_found());
    }
    if !allowed(Action::WriteRef) {
        let message = credential_message(&p).unwrap_or(public_message);
        return Err(deny(&p, public, public.then_some(message)));
    }
    Ok((repo, facts))
}

fn not_a_user(login: &str, doc: Option<&str>) -> RError {
    let e = RError::new(404, format!("{login} is not a user"));
    match doc {
        Some(d) => e.with_doc(d),
        None => e,
    }
}

/// `role_based_access_level`: the effective role; a public repository gives
/// any person read (ability_dependency.rb:612-623). Accounts that are not
/// people have none (:614).
fn role_of<B: AccountsBackend>(b: &B, user: &User, repo: RepoId, facts: &RepoFacts) -> Res<Option<RepoRole>> {
    if !user.account_type.is_user() {
        return Ok(None);
    }
    let eff = effective_permission(b.abilities(), user.id.0, repo).map_err(|_| RError::status(500))?;
    let public = (facts.visibility == Visibility::Public).then_some(RepoRole::Read);
    Ok(eff.role.max(public))
}

/// `direct_or_team_member_ids(immediate_only: false)`: a direct grant, or a
/// grant to one of the user's teams or their ancestors.
fn direct_or_team_member<B: AccountsBackend>(b: &B, user: u64, repo: RepoId) -> Res<bool> {
    let a = b.abilities();
    let err = |_| RError::status(500);
    if a.user_grant(user, repo).map_err(err)?.is_some() {
        return Ok(true);
    }
    for team in a.teams_of(user).map_err(err)? {
        let mut cur = Some(team);
        let mut depth = 0;
        while let Some(t) = cur {
            if a.team_grant(t, repo).map_err(err)?.is_some() {
                return Ok(true);
            }
            cur = a.parent_team(t).map_err(err)?;
            depth += 1;
            if depth > 64 {
                break;
            }
        }
    }
    Ok(false)
}

/// repos/check-collaborator (repository_collaborators.rb:112-144).
pub async fn check<B: AccountsBackend>(
    State(b): State<Arc<B>>,
    Path((id, login)): Path<(String, String)>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    respond(&*b, async {
        let (repo, _) =
            repo_for_writer(&*b, &auth, &headers, &id, "Must have push access to view repository collaborators.").await?;
        let collab =
            user_by_login(&*b, &login).await?.ok_or_else(|| not_a_user(&login, Some("/v3/repos/collaborators/#get")))?;
        if direct_or_team_member(&*b, collab.id.0, repo)? {
            Ok(empty(StatusCode::NO_CONTENT))
        } else {
            Err(RError::not_found())
        }
    })
    .await
}

/// repos/get-collaborator-permission-level (repository_collaborators.rb:147-170),
/// body `repository_collaborator_permission` (repositories_dependency.rb:1043-1052).
pub async fn permission<B: AccountsBackend>(
    State(b): State<Arc<B>>,
    Path((id, login)): Path<(String, String)>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    respond(&*b, async {
        let (repo, facts) =
            repo_for_writer(&*b, &auth, &headers, &id, "Must have push access to view collaborator permission.").await?;
        let collab = user_by_login(&*b, &login).await?.ok_or_else(|| not_a_user(&login, None))?;
        let role = role_of(&*b, &collab, repo, &facts)?;
        // `access_level_for` collapses to the stored ability action.
        let permission = match role.map(RepoRole::ability_action) {
            Some(AbilityAction::Admin) => "admin",
            Some(AbilityAction::Write) => "write",
            Some(AbilityAction::Read) => "read",
            None => "none",
        };
        let mut h = Obj::new();
        h.set("permission", permission)
            .set("user", collaborator_hash(&b.config().urls, &collab, role))
            .set("role_name", role_name(role));
        Ok(obj(StatusCode::OK, &h))
    })
    .await
}
