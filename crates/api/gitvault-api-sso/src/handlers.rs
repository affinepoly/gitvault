//! Handlers. Citations: `organizations_credential_authorizations.rb` (C),
//! `serializer/credential_authorizations_dependency.rb` (S),
//! `enterprise_self_removal.rb` (E), `credential_authorization.rb` (M).

use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, RawQuery, State};
use axum::http::header::{CONTENT_TYPE, LINK};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};

use gitvault_api::platform::pagination::{LinkCollection, Paginator};
use gitvault_api::response::ApiError;
use gitvault_api::shared::request::{principal, Authed};
use gitvault_api::shared::time::xmlschema;
use gitvault_api::Backend;
use gitvault_audit::{prepare, AuditEvent, AuditRecorder, Named, NoGeo, RequestContext};
use gitvault_core::auth::{Credential, Principal};
use gitvault_orgs::{BusinessId, MemberRole, OrgError, OrgId, OrgStore, Organization, UserId};
use gitvault_sso::access::{decide, Access, Account, AccountPermission};
use gitvault_sso::credential::{human_credential_type, ssh_fingerprint, CredentialAuthorization, CredentialRef};
use gitvault_sso::store::{CredentialDirectory, Directory, SsoStore};
use gitvault_sso::{CredentialAuthorizationId, Json};

use crate::{EnterpriseMembers, RemovalError, SsoBackend};

type R<T = Response> = Result<T, ApiError>;
type St<B> = State<Arc<B>>;

fn storage<E>(_: E) -> ApiError {
    ApiError::status(500)
}

fn int_id(s: &str) -> Option<u64> {
    if s.is_empty() || !s.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

fn query_pairs(raw: Option<&str>) -> Vec<(String, String)> {
    raw.map(|q| url::form_urlencoded::parse(q.as_bytes()).into_owned().collect()).unwrap_or_default()
}

fn ordered(status: StatusCode, body: &Json) -> Response {
    let mut res = (status, serde_json::to_string(body).expect("json")).into_response();
    res.headers_mut().insert(CONTENT_TYPE, HeaderValue::from_static("application/json; charset=utf-8"));
    res
}

/// `time(t)`: `t.utc.iso8601`, or null.
fn time(t: Option<i64>) -> Json {
    t.map_or(Json::Null, |s| Json::str(xmlschema(s)))
}

// ------------------------------------------------- credential authorizations

/// `find_org!` then `control_access :authorized_org_credentials_reader`
/// / `_writer` (organization owners; `read:org` / `admin:org`; apps with
/// organization administration).
async fn org_access<B: SsoBackend>(b: &B, p: &Principal, org_id: &str, write: bool) -> R<(Organization, UserId)> {
    let org = find_org(b, org_id).await?;
    let perm = if write { AccountPermission::OrgAdministrationWrite } else { AccountPermission::OrgAdministrationRead };
    let owner = |u: UserId| org.member_role(u) == Some(MemberRole::Owner);
    match decide(p, owner, b.policy(), perm, Account::Org(org.id)) {
        Access::Allowed { actor } => Ok((org, actor)),
        Access::Forbidden(m) => Err(ApiError::new(403, m)),
        Access::NotFound => Err(ApiError::not_found()),
    }
}

async fn find_org<B: SsoBackend>(b: &B, id: &str) -> R<Organization> {
    let id = int_id(id).ok_or_else(ApiError::not_found)?;
    match b.orgs().get_org(OrgId(id)).await {
        Ok(o) => Ok(o),
        Err(OrgError::OrgNotFound(_)) => Err(ApiError::not_found()),
        Err(e) => Err(storage(e)),
    }
}

/// S:5-33.
async fn authorization_hash<B: SsoBackend>(b: &B, a: &CredentialAuthorization) -> R<Json> {
    let facts = b.credentials().facts(&a.credential).await.map_err(storage)?;
    let settings = b.settings();
    let login = b.directory().login(a.actor).await.map_err(storage)?;
    let mut j = Json::object();
    j.set("login", login.into());
    j.set("credential_id", Json::from(a.id.0));
    j.set("credential_type", Json::str(human_credential_type(a, &facts, settings.all_oauth_tokens)));
    j.set("credential_authorized_at", time(Some(a.created_at)));
    j.set("credential_accessed_at", time(facts.accessed_at));
    j.set("authorized_credential_id", a.credential.credential_id().map_or(Json::Null, Json::from));
    match &a.credential {
        CredentialRef::OauthAccess(_) | CredentialRef::Jti(_) => {
            let last_eight = if a.using_jti() { a.token_last_eight.clone() } else { facts.token_last_eight.clone() };
            j.set("token_last_eight", last_eight.into());
            j.set(
                "scopes",
                facts.scopes.clone().map_or(Json::Null, |s| Json::Array(s.into_iter().map(Json::from).collect())),
            );
            j.set("authorized_credential_note", facts.note.clone().into());
            let expires = if a.using_jti() { a.expires_at } else { facts.expires_at };
            j.set("authorized_credential_expires_at", time(expires));
            if settings.all_oauth_tokens {
                j.set("application_name", facts.application_name.clone().into());
                j.set("application_client_id", facts.application_client_id.clone().into());
            }
        }
        CredentialRef::PublicKey(_) => {
            let fp = a.fingerprint_sha256.as_deref().map(|f| ssh_fingerprint(f, settings.multi_tenant));
            j.set("fingerprint", fp.into());
            j.set("authorized_credential_title", facts.key_title.clone().into());
        }
    }
    Ok(j)
}

/// C:9-70.
async fn list_impl<B: SsoBackend>(b: &B, authed: &Authed, headers: &HeaderMap, org_id: &str, raw: Option<String>) -> R {
    let p = principal(authed, b.api().authn(), headers)?;
    let (org, _) = org_access(b, &p, org_id, false).await?;
    let q = query_pairs(raw.as_deref());
    let get = |k: &str| q.iter().find(|(qk, _)| qk == k).map(|(_, v)| v.as_str());
    let settings = b.settings();
    let mut auths: Vec<CredentialAuthorization> =
        b.sso().credential_authorizations(org.id).await.map_err(storage)?.into_iter().filter(|a| a.is_active()).collect();
    match get("login").filter(|l| !l.trim().is_empty()) {
        Some(login) => match b.directory().user_by_login(login).await.map_err(storage)? {
            Some(actor) => {
                auths.retain(|a| a.actor == actor);
                if !settings.all_oauth_tokens {
                    // Personal tokens of the user, or anything not a stored token.
                    let mut keep = Vec::new();
                    for a in auths {
                        let pat = match a.credential {
                            CredentialRef::OauthAccess(_) => {
                                b.credentials().facts(&a.credential).await.map_err(storage)?.personal_access_token
                            }
                            _ => true,
                        };
                        if pat {
                            keep.push(a);
                        }
                    }
                    auths = keep;
                }
            }
            None => auths.clear(),
        },
        None => {
            if !settings.all_oauth_tokens {
                auths.retain(|a| !a.is_application);
            }
        }
    }
    if !settings.stateless_tokens {
        auths.retain(|a| !a.using_jti());
    }
    let mut pager = Paginator::new(get("page"), get("per_page"));
    pager.collection_size = Some(auths.len() as u64);
    let mut page = Vec::new();
    for a in auths.iter().skip(pager.offset() as usize).take(pager.per_page as usize) {
        page.push(authorization_hash(b, a).await?);
    }
    let mut res = ordered(StatusCode::OK, &Json::Array(page));
    let path = format!("{}/organizations/{}/credential-authorizations", b.api().config().api_base, org.id.0);
    let mut links = LinkCollection::new(path, raw.as_deref());
    // `paginate_rel_fast_page` gives no last page.
    pager.add_links(&mut links, true);
    if let Some(v) = links.to_header() {
        res.headers_mut().insert(LINK, v);
    }
    Ok(res)
}

/// `event_payload` (M:25-75) with `actor` and `owner`.
async fn revoke_event<B: SsoBackend>(b: &B, p: &Principal, org: &Organization, a: &CredentialAuthorization) -> R<AuditEvent> {
    let facts = b.credentials().facts(&a.credential).await.map_err(storage)?;
    let credential_type = if a.using_jti() { "OauthAccess" } else { a.credential.credential_type().as_str() };
    let owner = b.directory().login(a.actor).await.map_err(storage)?.unwrap_or_default();
    let mut e = AuditEvent::new("org_credential_authorization.revoke")
        .org(Some(Named::new(org.login.clone(), org.id.0)))
        .with_opt("credential_id", a.credential.credential_id())
        .with("credential_type", credential_type)
        .with("actor_type", "User")
        .with("credential_authorization_id", a.id.0)
        .with("owner", owner)
        .with("owner_id", a.actor.0);
    match &a.credential {
        CredentialRef::PublicKey(_) => {
            let fp = a.fingerprint_sha256.as_deref().map(|f| ssh_fingerprint(f, b.settings().multi_tenant));
            e = e.with_opt("fingerprint", fp);
        }
        _ => {
            if a.is_application {
                e = e.with("oauth_credential_type", "OauthAccess");
                e = e.with_opt("application_name", facts.application_name.clone());
                e = e.with_opt("application_type", facts.application_type.clone());
            } else if facts.personal_access_token {
                e = e.with("oauth_credential_type", "Personal Access Token");
            }
            let scopes = facts.scopes.as_ref().map(|s| s.join(", "));
            // A token-authenticated request keeps its own token fields;
            // the revoked one is recorded as `managed_*` (M:60-73).
            let managed = !matches!(p, Principal::Actor { credential: Credential::Full, .. });
            let pre = if managed { "managed_" } else { "" };
            e = e
                .with_opt(&format!("{pre}oauth_access_id"), a.credential.credential_id())
                .with_opt(&format!("{pre}token_id"), a.credential.credential_id())
                .with_opt(&format!("{pre}oauth_scopes"), scopes.clone())
                .with_opt(&format!("{pre}token_scopes"), scopes);
        }
    }
    Ok(e)
}

async fn record<B: SsoBackend>(b: &B, headers: &HeaderMap, actor: UserId, event: AuditEvent) {
    let login = b.directory().login(actor).await.ok().flatten().unwrap_or_default();
    let h = |name: &str| headers.get(name).and_then(|v| v.to_str().ok()).map(str::to_owned);
    let ctx = RequestContext {
        actor: Some(Named::new(login, actor.0)),
        user_agent: h("user-agent"),
        request_id: h("x-gitvault-request-id"),
        ..Default::default()
    };
    let _ = b.audit().record(prepare(event, &ctx, b.now() * 1000, &NoGeo)).await;
}

/// C:73-97 with `CredentialAuthorization.revoke` (M:450-478). An id of
/// another organization finds no active authorization here and is a no-op
/// 204, as in legacy.
async fn revoke_impl<B: SsoBackend>(b: &B, authed: &Authed, headers: &HeaderMap, org_id: &str, id: &str) -> R {
    let p = principal(authed, b.api().authn(), headers)?;
    let org = find_org(b, org_id).await?;
    let id = int_id(id).ok_or_else(ApiError::not_found)?;
    let auth = b
        .sso()
        .credential_authorization(CredentialAuthorizationId(id))
        .await
        .map_err(storage)?
        .ok_or_else(ApiError::not_found)?;
    if auth.using_jti() && !b.settings().stateless_tokens {
        return Err(ApiError::not_found());
    }
    let (org, actor) = org_access(b, &p, &org.id.0.to_string(), true).await?;
    let current = b
        .sso()
        .authorizations_for_credential(&auth.credential)
        .await
        .map_err(storage)?
        .into_iter()
        .find(|a| a.org == org.id && a.is_active());
    if let Some(mut a) = current {
        a.revoked_by = Some(actor);
        a.revoked_at = Some(b.now());
        a.updated_at = b.now();
        b.sso().update_credential_authorization(a.clone()).await.map_err(storage)?;
        let event = revoke_event(b, &p, &org, &a).await?;
        record(b, headers, actor, event).await;
    }
    Ok(StatusCode::NO_CONTENT.into_response())
}

// ------------------------------------------------------- self removal

/// E:35-63.
async fn remove_self_impl<B: SsoBackend>(b: &B, authed: &Authed, headers: &HeaderMap, id: &str, username: &str) -> R {
    let p = principal(authed, b.api().authn(), headers)?;
    let bid = int_id(id).ok_or_else(ApiError::not_found)?;
    let business = match b.orgs().get_business(BusinessId(bid)).await {
        Ok(biz) => biz,
        Err(OrgError::BusinessNotFound(_)) => return Err(ApiError::not_found()),
        Err(e) => return Err(storage(e)),
    };
    // `control_access :authenticated_user, allow_integrations: false`.
    let user = match &p {
        Principal::Anonymous => return Err(ApiError::new(401, "Requires authentication")),
        Principal::Installation { grant, .. } => return Err(ApiError::new(403, grant.0.kind().forbidden_message())),
        Principal::Actor { id, .. } => UserId(*id),
    };
    let login = b.directory().login(user).await.map_err(storage)?.unwrap_or_default();
    if username != login {
        return Err(ApiError::new(403, "You can only remove yourself from an enterprise."));
    }
    let members = b.members();
    if !members.exclusive_unaffiliated_member(business.id, user).await.map_err(storage)? {
        return Err(ApiError::new(403, "Only unaffiliated users can remove themselves from the enterprise."));
    }
    match members.remove_self(business.id, user).await {
        Ok(()) => Ok(StatusCode::NO_CONTENT.into_response()),
        Err(RemovalError::Invalid(m)) => Err(ApiError::new(422, m)),
        Err(RemovalError::Storage(e)) => Err(storage(e)),
    }
}

// ----------------------------------------------------------- routes

fn finish<B: SsoBackend>(b: &B, r: R) -> Response {
    r.unwrap_or_else(|e| e.render(b.api().config()))
}

pub async fn list_authorizations<B: SsoBackend>(
    State(b): St<B>,
    a: Authed,
    h: HeaderMap,
    Path(org_id): Path<String>,
    RawQuery(q): RawQuery,
) -> Response {
    finish(&*b, list_impl(&*b, &a, &h, &org_id, q).await)
}

pub async fn revoke_authorization<B: SsoBackend>(
    State(b): St<B>,
    a: Authed,
    h: HeaderMap,
    Path((org_id, id)): Path<(String, String)>,
    _body: Bytes,
) -> Response {
    finish(&*b, revoke_impl(&*b, &a, &h, &org_id, &id).await)
}

pub async fn remove_self<B: SsoBackend>(
    State(b): St<B>,
    a: Authed,
    h: HeaderMap,
    Path((id, username)): Path<(String, String)>,
) -> Response {
    finish(&*b, remove_self_impl(&*b, &a, &h, &id, &username).await)
}
