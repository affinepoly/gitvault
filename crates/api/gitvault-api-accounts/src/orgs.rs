//! `app/api/organizations.rb`, `organization_members.rb`,
//! `organization_outside_collaborators.rb`.

use std::collections::HashMap;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, Query, RawQuery, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::Response;
use serde_json::Value;

use gitvault_api::repos::RError;
use gitvault_api::shared::request::Authed;
use gitvault_authz::AbilityStore;
use gitvault_core::auth::{account, CredentialKind, Principal};
use gitvault_orgs::{MemberRole, OrgError, OrgStore, Organization};
use gitvault_users::User;

use crate::body::{apply_repo_counts, org_hash, org_membership_hash, simple_user, OrgOpts, OrgView};
use crate::common::*;
use crate::details::AccountDetails;
use crate::json::Obj;
use crate::AccountsBackend;

/// The organization body for a caller (organizations.rb:195-201):
/// `view_org_settings` (owners) is `owner_private`, `get_org_private`
/// (members) is `private`, anyone else `full`. `get_org_plan` follows
/// membership.
fn org_body<B: AccountsBackend>(b: &B, p: &Principal, account: &User, org: &Organization, view: Option<OrgView>) -> Obj {
    let view = view.unwrap_or(if is_owner(org, org_subject(p, &account::VIEW_ORG_SETTINGS, org)) {
        OrgView::OwnerPrivate
    } else if is_member(org, org_subject(p, &account::READ_ORG_MEMBERS, org)) {
        OrgView::Private
    } else {
        OrgView::Full
    });
    let opts = OrgOpts {
        view,
        plan: is_member(org, org_subject(p, &account::GET_ORG_PLAN, org)) && view != OrgView::Simple,
        signed_in: p.actor_id().is_some(),
        base_permission: b.abilities().org_base_permission(org.id.0).ok().flatten(),
    };
    let mut h = org_hash(&b.config().urls, account, b.details().profile(account.id.0).as_ref(), &opts);
    if let Some(c) = b.repo_counts(account.id.0, true) {
        apply_repo_counts(&mut h, &c);
    }
    h
}

/// orgs/get (organizations.rb:182-211).
pub async fn get<B: AccountsBackend>(
    State(b): State<Arc<B>>,
    Path(login): Path<String>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    respond(&*b, async {
        let p = caller(&*b, &auth, &headers)?;
        let (account, org) = find_org(&*b, &login).await?;
        Ok(obj(StatusCode::OK, &org_body(&*b, &p, &account, &org, None)))
    })
    .await
}

async fn users_sorted<B: AccountsBackend>(b: &B, ids: impl Iterator<Item = u64>) -> Res<Vec<User>> {
    let mut out = Vec::new();
    for id in ids {
        if let Some(u) = user_by_id(b, id).await? {
            out.push(u);
        }
    }
    // `order("users.login")`
    out.sort_by(|a, b| a.login.cmp(&b.login));
    Ok(out)
}

/// orgs/list-members (organization_members.rb:10-51). Without private
/// access legacy lists public members, whose visibility is not modelled, so
/// the list is empty. `filter=2fa_insecure` needs two-factor method data and
/// matches nobody.
pub async fn list_members<B: AccountsBackend>(
    State(b): State<Arc<B>>,
    Path(login): Path<String>,
    Query(q): Query<HashMap<String, String>>,
    RawQuery(raw): RawQuery,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    respond(&*b, async {
        let p = caller(&*b, &auth, &headers)?;
        let (_, org) = find_org(&*b, &login).await?;
        let subject = org_subject(&p, &account::READ_ORG_MEMBERS, &org);
        let filters: Vec<&str> = q.get("filter").map(|f| f.split(',').collect()).unwrap_or_default();
        let wants_2fa = filters.iter().any(|f| *f == "2fa_disabled" || *f == "2fa_insecure");
        if wants_2fa && !is_owner(&org, subject) {
            return Err(RError::new(422, "Only owners can use this filter.")
                .with_doc("/v3/orgs/members/#audit-two-factor-auth"));
        }
        let ids: Vec<u64> = if is_member(&org, subject) {
            // `type_of_users_to_fetch` (:580-589): `role` applies to direct members.
            let role = match q.get("role").map(String::as_str) {
                Some("admin") => Some(MemberRole::Owner),
                Some("member") => Some(MemberRole::Member),
                _ => None,
            };
            org.members().filter(|(_, r)| role.is_none_or(|w| w == *r)).map(|(u, _)| u.0).collect()
        } else {
            Vec::new()
        };
        let mut users = users_sorted(&*b, ids.into_iter()).await?;
        if filters.contains(&"2fa_disabled") {
            users.retain(|u| !b.details().profile(u.id.0).is_some_and(|p| p.two_factor_authentication));
        }
        if filters.contains(&"2fa_insecure") {
            users.clear();
        }
        let cfg = &b.config().urls;
        let items: Vec<Obj> = users.iter().map(|u| simple_user(cfg, u)).collect();
        let (page, link) = paginate(&items, &q, format!("{}/organizations/{}/members", cfg.api_base, login), raw.as_deref());
        Ok(with_link(json_list(StatusCode::OK, &page), link))
    })
    .await
}

/// orgs/list-for-authenticated-user: `GET /user/orgs` (organizations.rb:11-24).
///
/// `list_current_user_accessible_orgs`: classic tokens need `read:org`,
/// `repo` or `user` (else the endpoint's 403 message); installations are
/// refused (`allow_integrations: false`). Fine-grained and user-to-server
/// tokens carry no scopes and pass, then see only the organizations whose
/// `members` permission their grant holds (`accessible_orgs`,
/// `ProgrammaticActor::OrganizationFilter`, resource `members`). Not
/// modelled: the OAuth app access policy filter.
pub async fn list_for_authenticated_user<B: AccountsBackend>(
    State(b): State<Arc<B>>,
    Query(q): Query<HashMap<String, String>>,
    RawQuery(raw): RawQuery,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    respond(&*b, async {
        let p = caller(&*b, &auth, &headers)?;
        let me = signed_in_user(&p)?;
        let classic = p
            .grant()
            .is_some_and(|g| matches!(g.kind(), CredentialKind::PersonalAccessToken | CredentialKind::OauthApp));
        if classic && !p.has_account_scope(&account::LIST_CURRENT_USER_ACCESSIBLE_ORGS, &user_facts(me)) {
            return Err(RError::new(403, "You need at least read:org scope or user scope to list your organizations."));
        }
        let ids = b.abilities().orgs_of(me).map_err(|_| RError::status(500))?;
        let cfg = &b.config().urls;
        let mut items: Vec<Obj> = Vec::new();
        for id in ids {
            let Some(account) = user_by_id(&*b, id).await? else { continue };
            if !account.account_type.is_organization() {
                continue;
            }
            let Ok(org) = b.orgs().get_org(gitvault_orgs::OrgId(id)).await else { continue };
            if !is_member(&org, Some(me)) {
                continue;
            }
            if p.grant().is_some() && !classic && !p.has_account_scope(&account::READ_ORG_MEMBERS, &org_facts(id)) {
                continue;
            }
            let opts = OrgOpts { view: OrgView::Simple, plan: false, signed_in: true, base_permission: None };
            items.push(org_hash(cfg, &account, None, &opts));
        }
        let (page, link) = paginate(&items, &q, format!("{}/user/orgs", cfg.api_base), raw.as_deref());
        Ok(with_link(json_list(StatusCode::OK, &page), link))
    })
    .await
}

const NOT_A_MEMBER: &str = "User does not exist or is not a member of the organization";

/// orgs/check-membership-for-user (organization_members.rb:71-93).
/// Callers without private visibility are redirected to the public
/// membership URL (:81).
pub async fn check_member<B: AccountsBackend>(
    State(b): State<Arc<B>>,
    Path((login, username)): Path<(String, String)>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    respond(&*b, async {
        let p = caller(&*b, &auth, &headers)?;
        let (_, org) = find_org(&*b, &login).await?;
        let user = this_user(&*b, &username).await?;
        let subject = org_subject(&p, &account::READ_ORG_MEMBERS, &org);
        // `get_member`: the user themself or an org member.
        let can_view_private = subject == Some(user.id.0) || is_member(&org, subject);
        if !can_view_private {
            let url = format!("{}/organizations/{}/public_members/{}", b.config().urls.api_base, login, username);
            let mut res = empty(StatusCode::FOUND);
            if let Ok(v) = HeaderValue::from_str(&url) {
                res.headers_mut().insert(header::LOCATION, v);
            }
            return Ok(res);
        }
        if is_member(&org, Some(user.id.0)) {
            Ok(empty(StatusCode::NO_CONTENT))
        } else {
            Err(RError::new(404, NOT_A_MEMBER))
        }
    })
    .await
}

/// `manage_org_users` (orgs_access.rb:115-122): org owners, with `admin:org`
/// or `repo` on a classic token, `members: write` on a fine-grained one. A
/// grant that can see the organization is refused with its message.
fn require_owner(p: &Principal, org: &Organization, challenge: bool, forbidden: Option<&str>) -> Res<u64> {
    if let (Some(m), Principal::Actor { .. }) = (org_credential_message(p, &account::MANAGE_ORG_USERS, org), p) {
        return Err(RError::new(403, m));
    }
    match org_subject(p, &account::MANAGE_ORG_USERS, org) {
        Some(id) if is_owner(org, Some(id)) => Ok(id),
        _ => Err(deny(p, challenge, forbidden)),
    }
}

async fn save<B: AccountsBackend>(b: &B, org: &Organization) -> Res<()> {
    b.orgs().update_org(org).await.map_err(org_err)
}

/// `attempt_remove_member_from_org` (organization_members.rb:552-569).
async fn remove_from_org<B: AccountsBackend>(b: &B, mut org: Organization, user: &User) -> Res<Response> {
    match org.remove_member(ou(user.id.0), false) {
        Ok(()) => {
            save(b, &org).await?;
            Ok(empty(StatusCode::NO_CONTENT))
        }
        Err(OrgError::LastOwner { .. }) => Err(RError::new(403, "Cannot remove the last owner")),
        Err(e) => Err(org_err(e)),
    }
}

/// orgs/remove-member (organization_members.rb:179-207).
pub async fn remove_member<B: AccountsBackend>(
    State(b): State<Arc<B>>,
    Path((login, username)): Path<(String, String)>,
    auth: Authed,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    respond(&*b, async {
        parse_body(&body)?;
        let p = caller(&*b, &auth, &headers)?;
        let (_, org) = find_org(&*b, &login).await?;
        require_owner(&p, &org, false, None)?;
        let user = this_user(&*b, &username).await?;
        if !is_member(&org, Some(user.id.0)) {
            return Err(RError::new(404, format!("Cannot find {username}")));
        }
        remove_from_org(&*b, org, &user).await
    })
    .await
}

/// The membership body: simple user, simple organization
/// (`org_membership_hash` passes no detail options).
fn membership_response<B: AccountsBackend>(b: &B, p: &Principal, account: &User, org: &Organization, user: &User) -> Response {
    let cfg = &b.config().urls;
    let org_obj = org_body(b, p, account, org, Some(OrgView::Simple));
    obj(StatusCode::OK, &org_membership_hash(cfg, org, org_obj, user, simple_user(cfg, user)))
}

/// orgs/get-membership-for-user (organization_members.rb:394-411).
/// Pending invitations are not modelled: a non-member is a 404.
pub async fn get_membership<B: AccountsBackend>(
    State(b): State<Arc<B>>,
    Path((login, username)): Path<(String, String)>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    respond(&*b, async {
        let p = caller(&*b, &auth, &headers)?;
        let (account, org) = find_org(&*b, &login).await?;
        let user = this_user(&*b, &username).await?;
        let forbidden =
            format!("You must be a member of {} to see membership information for {}.", account.login, user.login);
        let subject = org_subject(&p, &account::READ_ORG_MEMBERS, &org);
        if !(subject == Some(user.id.0) || is_member(&org, subject)) {
            let message = org_credential_message(&p, &account::READ_ORG_MEMBERS, &org).map_or(forbidden, str::to_owned);
            return Err(deny(&p, true, Some(&message)));
        }
        if !is_member(&org, Some(user.id.0)) {
            return Err(RError::not_found());
        }
        Ok(membership_response(&*b, &p, &account, &org, &user))
    })
    .await
}

/// orgs/set-membership-for-user (organization_members.rb:239-391). Seats,
/// trade controls, blocking, EMU and the legacy owners team are not
/// modelled. Adding a non-member needs `bypass_org_invites`; otherwise the
/// invitation flow would run, which is not modelled (422).
pub async fn set_membership<B: AccountsBackend>(
    State(b): State<Arc<B>>,
    Path((login, username)): Path<(String, String)>,
    auth: Authed,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    respond(&*b, async {
        let p = caller(&*b, &auth, &headers)?;
        let (account, mut org) = find_org(&*b, &login).await?;
        let user = this_user(&*b, &username).await?;
        let actor =
            require_owner(&p, &org, true, Some("You must be an admin to add or update an organization membership."))?;
        if user.account_type.is_organization() {
            return Err(RError::new(422, "Members must be users, not organizations."));
        }
        if user.account_type.is_bot() {
            return Err(RError::new(422, "Members must be users, not bots."));
        }
        let data = parse_object(&body)?;
        let requested = match data.get("role") {
            None | Some(Value::Null) => "member".to_owned(),
            Some(Value::String(s)) => s.clone(),
            Some(other) => other.to_string(),
        };
        let role = match requested.as_str() {
            "admin" => MemberRole::Owner,
            "member" => MemberRole::Member,
            _ => return Err(RError::new(422, "User must have a valid role.")),
        };
        if role == MemberRole::Member && actor == user.id.0 && is_owner(&org, Some(actor)) {
            return Err(RError::new(403, "You cannot demote yourself. Admins must be demoted by another admin."));
        }
        let uid = ou(user.id.0);
        if org.member_role(uid).is_some() {
            match org.update_member(uid, role) {
                Ok(()) => {}
                Err(OrgError::LastOwner { .. }) => {
                    return Err(RError::new(403, "You can't demote the last admin to a member."))
                }
                Err(e) => return Err(org_err(e)),
            }
        } else if b.config().bypass_org_invites {
            org.add_member(uid, role).map_err(org_err)?;
        } else {
            return Err(RError::new(422, "Organization invitations are not supported."));
        }
        save(&*b, &org).await?;
        Ok(membership_response(&*b, &p, &account, &org, &user))
    })
    .await
}

/// orgs/remove-membership-for-user (organization_members.rb:413-450).
/// Invitation cancellation is not modelled.
pub async fn remove_membership<B: AccountsBackend>(
    State(b): State<Arc<B>>,
    Path((login, username)): Path<(String, String)>,
    auth: Authed,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    respond(&*b, async {
        parse_body(&body)?;
        let p = caller(&*b, &auth, &headers)?;
        let (_, org) = find_org(&*b, &login).await?;
        let user = this_user(&*b, &username).await?;
        require_owner(&p, &org, true, Some("You must be an admin to remove an organization membership."))?;
        if !is_member(&org, Some(user.id.0)) {
            return Err(RError::new(404, format!("Cannot find {username}")));
        }
        remove_from_org(&*b, org, &user).await
    })
    .await
}

/// orgs/convert-member-to-outside-collaborator
/// (organization_outside_collaborators.rb:29-82). Enterprise-owner
/// restriction, enterprise teams and the 2FA requirement are not modelled.
pub async fn convert_outside<B: AccountsBackend>(
    State(b): State<Arc<B>>,
    Path((login, username)): Path<(String, String)>,
    auth: Authed,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    respond(&*b, async {
        let p = caller(&*b, &auth, &headers)?;
        let (account, mut org) = find_org(&*b, &login).await?;
        let user = this_user(&*b, &username).await?;
        let data = parse_object(&body)?;
        let is_async = matches!(data.get("async"), Some(Value::Bool(true)))
            || matches!(data.get("async"), Some(Value::String(s)) if s == "true");
        require_owner(&p, &org, true, None)?;
        match org.convert_to_outside_collaborator(ou(user.id.0)) {
            Ok(()) => {}
            Err(OrgError::NotAMember { .. }) => {
                return Err(RError::new(
                    404,
                    format!("{} is not a member of the {} organization.", user.login, account.login),
                ))
            }
            Err(OrgError::LastOwner { .. }) => {
                return Err(RError::new(403, "Cannot convert the last owner to an outside collaborator"))
            }
            Err(e) => return Err(org_err(e)),
        }
        save(&*b, &org).await?;
        Ok(empty(if is_async { StatusCode::ACCEPTED } else { StatusCode::NO_CONTENT }))
    })
    .await
}

/// orgs/remove-outside-collaborator (organization_outside_collaborators.rb:85-113).
pub async fn remove_outside<B: AccountsBackend>(
    State(b): State<Arc<B>>,
    Path((login, username)): Path<(String, String)>,
    auth: Authed,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    respond(&*b, async {
        parse_body(&body)?;
        let p = caller(&*b, &auth, &headers)?;
        let (_, mut org) = find_org(&*b, &login).await?;
        let user = this_user(&*b, &username).await?;
        require_owner(
            &p,
            &org,
            true,
            Some("You must be an owner of this organization to remove outside collaborators."),
        )?;
        if is_member(&org, Some(user.id.0)) {
            return Err(RError::new(
                422,
                "You cannot specify an organization member to remove as an outside collaborator.",
            ));
        }
        if org.is_outside_collaborator(ou(user.id.0)) {
            org.remove_outside_collaborator(ou(user.id.0));
            save(&*b, &org).await?;
        }
        Ok(empty(StatusCode::NO_CONTENT))
    })
    .await
}
