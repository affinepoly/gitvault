//! Repository invitations (app/api/repository_invitations.rb) and the
//! invitation half of add-collaborator (app/api/repository_collaborators.rb:173).

use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, RawQuery, State};
use axum::http::HeaderMap;
use axum::response::Response;
use serde_json::Value;

use gitvault_api::shared::request::Authed;
use gitvault_core::auth::{Action, Principal};
use gitvault_repo_admin::invitation::{
    self, Collaborators, Invitation, InvitationStore, InviteError, InviteOutcome, InvitePermission, SetPermissionError,
};
use gitvault_repos::{Account, AccountKind, AccountLookup, RepoStore, Repository};

use super::{doc, run, R};
use crate::access::{control, find_repo, forbids_limited, int_id, store, user_only, viewer, who, Deny};
use crate::error::Fail;
use crate::input::{lenient_object, string_attr, LinkSchema, Ty};
use crate::json::J;
use crate::serial::{array, empty, fgp_invitation_hash, invitation_hash, ok, paginate, status_json, with_link};
use crate::{AdminPolicy, RepoAdminBackend, UserGrant};

/// `fgp-repository-invitation` link `update-legacy`.
const UPDATE: LinkSchema = LinkSchema {
    fragment: "links/0/schema",
    types: &[Ty::Object, Ty::Null],
    properties: &[("permissions", Ty::Str, None)],
    required: &[],
    any_of_required: &[&["permissions"]],
    closed: false,
};

/// `repository-invitation` link `accept`.
const ACCEPT: LinkSchema =
    LinkSchema { fragment: "links/1/schema", types: &[Ty::Null, Ty::Object], properties: &[], required: &[], any_of_required: &[], closed: true };

/// `repository-invitation` link `decline`.
const DECLINE: LinkSchema = LinkSchema { fragment: "links/3/schema", ..ACCEPT };

fn invitee_account<B: RepoAdminBackend>(b: &B, id: u64) -> Account {
    b.accounts().by_id(id).unwrap_or_else(|| Account::user(id, "ghost"))
}

/// The invitation administration guard: administration, with
/// `forbid: forbids_when_user_has_limited_repo_access?`.
async fn admin_repo<B: RepoAdminBackend>(b: &B, p: &Principal, id: &str) -> R<Repository> {
    let repo = find_repo(b, id).await?;
    let how = Deny { forbid: forbids_limited(b, p, &repo), challenge: false };
    control(b, p, Action::AdminRepo, &repo, how)?;
    Ok(repo)
}

/// `scope_invitation_by_repo`.
async fn repo_invitation<B: RepoAdminBackend>(b: &B, repo: &Repository, id: &str) -> R<Invitation> {
    let id = int_id(id).ok_or_else(Fail::not_found)?;
    b.invitations().get(id).await?.filter(|i| i.repository_id == repo.id).ok_or_else(Fail::not_found)
}

/// GET /repositories/{id}/invitations (repository_invitations.rb:14).
pub async fn list<B: RepoAdminBackend>(
    State(b): State<Arc<B>>,
    Path(id): Path<String>,
    RawQuery(q): RawQuery,
    authed: Authed,
    headers: HeaderMap,
) -> Response {
    run(&*b, doc::LIST_INVITATIONS, async {
        let p = who(&*b, &authed, &headers)?;
        let repo = admin_repo(&*b, &p, &id).await?;
        let invs = b.invitations().list_for_repo(repo.id).await?;
        let (page, link) = paginate(&*b, invs, &format!("/repositories/{}/invitations", repo.id.get()), q.as_deref());
        let body = array(page.iter().map(|i| fgp_invitation_hash(&*b, &repo, i)).collect());
        Ok(with_link(ok(&body), link))
    })
    .await
}

/// DELETE /repositories/{id}/invitations/{invitation_id} (repository_invitations.rb:28).
pub async fn rescind<B: RepoAdminBackend>(
    State(b): State<Arc<B>>,
    Path((id, invitation_id)): Path<(String, String)>,
    authed: Authed,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    run(&*b, doc::DELETE_INVITATION, async {
        let p = who(&*b, &authed, &headers)?;
        lenient_object(&body)?;
        let repo = admin_repo(&*b, &p, &id).await?;
        let inv = repo_invitation(&*b, &repo, &invitation_id).await?;
        invitation::rescind(b.invitations(), b.events(), &inv).await?;
        Ok(empty(204))
    })
    .await
}

/// PATCH /repositories/{id}/invitations/{invitation_id} (repository_invitations.rb:47).
///
/// Legacy quirk kept: when the new permission fails the record validations,
/// `deliver_error(422, ...)` does not halt and the handler goes on to
/// deliver the unsaved invitation with 200.
pub async fn update<B: RepoAdminBackend>(
    State(b): State<Arc<B>>,
    Path((id, invitation_id)): Path<(String, String)>,
    authed: Authed,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    run(&*b, doc::UPDATE_INVITATION, async {
        let p = who(&*b, &authed, &headers)?;
        let repo = admin_repo(&*b, &p, &id).await?;
        let data = UPDATE.receive(&body)?;
        let inv = repo_invitation(&*b, &repo, &invitation_id).await?;
        let permission = data.get("permissions").and_then(Value::as_str).unwrap_or_default();
        let invitee = invitee_account(&*b, inv.invitee_id);
        let facts = b.policy().invite_facts(&repo, &invitee, viewer(&p).unwrap_or(0));
        match invitation::set_permission(&inv, &repo, permission, &facts) {
            Ok((updated, errs)) => {
                if errs.is_empty() {
                    b.invitations().update(updated.clone()).await?;
                }
                Ok(ok(&fgp_invitation_hash(&*b, &repo, &updated)))
            }
            // `rescue ArgumentError => e; deliver_error(422, errors: e.message)`.
            Err(SetPermissionError::InvalidPermission(m)) => Err(Fail::status(422).with_errors(J::from(m))),
        }
    })
    .await
}

/// `ensure_repo_writable!` (repositories_dependency.rb:28) after
/// `control_access`.
fn ensure_writable(repo: &Repository) -> R<()> {
    if repo.archived {
        return Err(Fail::new(403, "Repository was archived so is read-only."));
    }
    if repo.locked {
        return Err(Fail::new(403, "Repository has been locked."));
    }
    Ok(())
}

/// PUT /repositories/{id}/collaborators/{username} (repository_collaborators.rb:173).
///
/// Existing collaborators get the new permission (204); an existing
/// invitation is answered (201), with its permission updated when the
/// owner has `api_updates_invite_permission`; otherwise the user is invited
/// (201) or, as a member of the owning organization, added (204).
pub async fn add_collaborator<B: RepoAdminBackend>(
    State(b): State<Arc<B>>,
    Path((id, username)): Path<(String, String)>,
    authed: Authed,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    run(&*b, doc::ADD_COLLABORATOR, async {
        let p = who(&*b, &authed, &headers)?;
        let repo = find_repo(&*b, &id).await?;
        let collaborator = b.accounts().by_login(&username);
        control(&*b, &p, Action::AdminRepo, &repo, Deny::default())?;
        ensure_writable(&repo)?;
        let data = lenient_object(&body)?;
        // `data["permission"] || data["permissions"]`
        let permission = string_attr(&data, "permission").or_else(|| string_attr(&data, "permissions"));
        let collaborator = match collaborator {
            Some(a) if !a.is_org() => a,
            _ => {
                return Err(Fail::new(404, format!("{username} is not a user")).with_doc(doc::ADD_COLLABORATOR_REF));
            }
        };
        let inviter = viewer(&p).unwrap_or(0);
        let facts = b.policy().invite_facts(&repo, &collaborator, inviter);
        let action = match permission.as_deref().filter(|s| !s.trim().is_empty()) {
            None => InvitePermission::Write,
            Some(name) => match InvitePermission::from_role_name(name) {
                Some(a) if a.plan_protected() && !facts.fine_grained_supported && repo.owner_kind == AccountKind::Organization => {
                    let m = format!("Role `{name}` is not supported under the current billing plan.");
                    return Err(Fail::new(422, m).with_doc(doc::ADD_COLLABORATOR_REF));
                }
                Some(a) => a,
                None if repo.owner_kind == AccountKind::Organization => {
                    let m = format!("`{name}` is not a valid permission.");
                    return Err(Fail::new(422, m).with_doc(doc::ADD_COLLABORATOR_REF));
                }
                // User-owned repositories pass the raw name on, which
                // `can_add_user?` refuses.
                None => {
                    let errs = [gitvault_repos::FieldError::new("base", "Invalid permission passed")];
                    return Err(Fail::validation("Repository", &errs).with_doc(doc::ADD_COLLABORATOR_REF));
                }
            },
        };
        if b.collaborators().permission(repo.id, collaborator.id).await?.is_some() {
            b.collaborators().update(repo.id, collaborator.id, action).await?;
            return Ok(empty(204));
        }
        if let Some(existing) = b.invitations().find(repo.id, collaborator.id).await? {
            let mut shown = existing.clone();
            if existing.permission != Some(action) && b.policy().updates_invite_permission(repo.owner_id) {
                match invitation::set_permission(&existing, &repo, action.as_str(), &facts) {
                    Ok((updated, errs)) => {
                        if errs.is_empty() {
                            b.invitations().update(updated.clone()).await?;
                        }
                        shown = updated;
                    }
                    Err(SetPermissionError::InvalidPermission(m)) => {
                        return Err(Fail::status(422).with_errors(J::from(m)).with_doc(doc::ADD_COLLABORATOR_REF));
                    }
                }
            }
            return Ok(status_json(201, &invitation_hash(&*b, &repo, &shown)));
        }
        let outcome = invitation::invite(
            b.invitations(),
            b.collaborators(),
            b.events(),
            &repo,
            &collaborator,
            inviter,
            action,
            &facts,
            b.now(),
        )
        .await;
        match outcome {
            Ok(InviteOutcome::Invited(inv)) => Ok(status_json(201, &invitation_hash(&*b, &repo, &inv))),
            Ok(InviteOutcome::Added) => Ok(empty(204)),
            Err(InviteError::Repository(errs)) => Err(Fail::validation("Repository", &errs).with_doc(doc::ADD_COLLABORATOR_REF)),
            Err(InviteError::Invitation(errs)) => {
                Err(Fail::validation("RepositoryInvitation", &errs).with_doc(doc::ADD_COLLABORATOR_REF))
            }
            Err(InviteError::Storage(e)) => Err(e.into()),
        }
    })
    .await
}

/// GET /user/repository_invitations (repository_invitations.rb:65).
/// Without the private-invitations grant only public repositories are listed.
pub async fn list_for_user<B: RepoAdminBackend>(
    State(b): State<Arc<B>>,
    RawQuery(q): RawQuery,
    authed: Authed,
    headers: HeaderMap,
) -> Response {
    run(&*b, doc::LIST_MY_INVITATIONS, async {
        let p = who(&*b, &authed, &headers)?;
        let user = user_only(&*b, &p, Some(UserGrant::RepositoryInvitations), true)?;
        let private = b.policy().user_grant(&p, UserGrant::PrivateRepositoryInvitations);
        let mut rows = Vec::new();
        for inv in b.invitations().list_for_invitee(user.id).await? {
            let Some(repo) = b.repos().get(inv.repository_id).await.map_err(store)?.filter(|r| r.active) else { continue };
            if private || repo.visibility.is_public() {
                rows.push((repo, inv));
            }
        }
        let (page, link) = paginate(&*b, rows, "/user/repository_invitations", q.as_deref());
        let body = array(page.iter().map(|(r, i)| fgp_invitation_hash(&*b, r, i)).collect());
        Ok(with_link(ok(&body), link))
    })
    .await
}

/// `scope_invitation_by_user` then `ensure_repository_for_invitation!` and
/// `control_access :accept_or_decline_repo_invitation`.
async fn own_invitation<B: RepoAdminBackend>(b: &B, p: &Principal, id: &str) -> R<(Invitation, Repository, Account)> {
    let user_id = viewer(p).ok_or_else(Fail::not_found)?;
    let id = int_id(id).ok_or_else(Fail::not_found)?;
    let inv = b.invitations().get(id).await?.filter(|i| i.invitee_id == user_id).ok_or_else(Fail::not_found)?;
    let Some(repo) = b.repos().get(inv.repository_id).await.map_err(store)?.filter(|r| r.active) else {
        b.invitations().delete(inv.id).await?;
        return Err(Fail::new(409, "The repository for this invitation has been deleted."));
    };
    let user = user_only(b, p, Some(UserGrant::RepositoryInvitations), false)?;
    Ok((inv, repo, user))
}

/// PATCH /user/repository_invitations/{invitation_id} (repository_invitations.rb:91).
pub async fn accept<B: RepoAdminBackend>(
    State(b): State<Arc<B>>,
    Path(invitation_id): Path<String>,
    authed: Authed,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    run(&*b, doc::ACCEPT_INVITATION, async {
        let p = who(&*b, &authed, &headers)?;
        ACCEPT.receive(&body)?;
        let (inv, repo, user) = own_invitation(&*b, &p, &invitation_id).await?;
        if !b.policy().two_factor_met(&repo, user.id) {
            let m = format!(
                "The {} organization requires all members to have two-factor authentication enabled.",
                repo.owner_login
            );
            return Err(Fail::new(403, m).with_doc("/v3/orgs/members/#edit-your-organization-membership"));
        }
        let facts = b.policy().invite_facts(&repo, &user, inv.inviter_id);
        invitation::accept(b.invitations(), b.collaborators(), b.events(), &inv, &repo, &user, &facts, b.now()).await?;
        Ok(empty(204))
    })
    .await
}

/// DELETE /user/repository_invitations/{invitation_id} (repository_invitations.rb:126).
pub async fn decline<B: RepoAdminBackend>(
    State(b): State<Arc<B>>,
    Path(invitation_id): Path<String>,
    authed: Authed,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    run(&*b, doc::DECLINE_INVITATION, async {
        let p = who(&*b, &authed, &headers)?;
        DECLINE.receive(&body)?;
        let (inv, _, _) = own_invitation(&*b, &p, &invitation_id).await?;
        invitation::decline(b.invitations(), b.events(), &inv).await?;
        Ok(empty(204))
    })
    .await
}
