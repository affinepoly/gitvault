//! Request steps shared by the account endpoints.

use std::collections::HashMap;
use std::future::Future;

use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use serde_json::Value;

use gitvault_api::platform::{LinkCollection, Paginator};
use gitvault_api::repos::RError;
use gitvault_api::shared::request::{principal, Authed};
use gitvault_core::auth::{AccountFacts, AccountScope, Principal};
use gitvault_core::StorageError;
use gitvault_orgs::{OrgError, OrgId, OrgStore, Organization};
use gitvault_users::{User, UserId, UserStore};

use crate::json::{array_json, Obj};
use crate::AccountsBackend;

pub type Res<T> = Result<T, RError>;

pub async fn respond<B: AccountsBackend>(b: &B, work: impl Future<Output = Res<Response>>) -> Response {
    match work.await {
        Ok(r) => r,
        Err(e) => e.render(&b.config().urls),
    }
}

fn json_bytes(status: StatusCode, body: String) -> Response {
    let mut res = (status, body).into_response();
    res.headers_mut()
        .insert(header::CONTENT_TYPE, HeaderValue::from_static("application/json; charset=utf-8"));
    res
}

pub fn obj(status: StatusCode, o: &Obj) -> Response {
    json_bytes(status, o.to_json())
}

pub fn json_list(status: StatusCode, items: &[Obj]) -> Response {
    json_bytes(status, array_json(items.iter().map(Obj::to_json)))
}

pub fn empty(status: StatusCode) -> Response {
    status.into_response()
}

pub fn caller<B: AccountsBackend>(b: &B, auth: &Authed, headers: &HeaderMap) -> Res<Principal> {
    Ok(principal(auth, b.authn(), headers)?)
}

/// `deliver_authorization_error!` (app/platform/authorization.rb:422-432):
/// 401 for an anonymous caller when the check challenges, 403 when a
/// forbidden message is set, 404 otherwise.
pub fn deny(p: &Principal, challenge: bool, forbidden: Option<&str>) -> RError {
    if challenge && matches!(p, Principal::Anonymous) {
        RError::status(401)
    } else if let Some(m) = forbidden {
        RError::new(403, m)
    } else {
        RError::not_found()
    }
}

/// The message legacy sets when the credential, not the user, lacks access.
pub fn credential_message(p: &Principal) -> Option<&'static str> {
    p.grant().map(|g| g.kind().forbidden_message())
}

/// A signed-in person (`allow_integrations: false` endpoints): anonymous is
/// 401 (`challenge: true`), an installation is 403.
pub fn signed_in_user(p: &Principal) -> Res<u64> {
    match p {
        Principal::Anonymous => Err(RError::status(401)),
        Principal::Installation { .. } => Err(RError::new(403, "Resource not accessible by integration")),
        Principal::Actor { id, .. } => Ok(*id),
    }
}

/// Like [`signed_in_user`], and the credential must carry `scope` on the
/// user's own account: a classic token without it is a 404, a grant that
/// can see the account a 403 with its message.
pub fn scoped_user(p: &Principal, scope: &AccountScope) -> Res<u64> {
    let id = signed_in_user(p)?;
    p.account_credential(scope, &user_facts(id)).map_err(|m| deny(p, false, m))?;
    Ok(id)
}

pub fn user_facts(id: u64) -> AccountFacts {
    AccountFacts { id, is_org: false }
}

pub fn org_facts(id: u64) -> AccountFacts {
    AccountFacts { id, is_org: true }
}

pub fn storage(e: &StorageError) -> RError {
    match e {
        StorageError::Deadlock | StorageError::Unavailable => RError::status(503),
        _ => RError::status(500),
    }
}

pub fn org_err(e: OrgError) -> RError {
    match e {
        OrgError::Storage(s) => storage(&s),
        OrgError::OrgNotFound(_) | OrgError::TeamNotFound(_) => RError::not_found(),
        _ => RError::status(422),
    }
}

pub async fn user_by_id<B: AccountsBackend>(b: &B, id: u64) -> Res<Option<User>> {
    b.users().store.get(UserId(id)).await.map_err(|e| storage(&e))
}

pub async fn user_by_login<B: AccountsBackend>(b: &B, login: &str) -> Res<Option<User>> {
    b.users().store.find_by_login(login).await.map_err(|e| storage(&e))
}

/// `this_user`: an unknown login is a 404.
pub async fn this_user<B: AccountsBackend>(b: &B, login: &str) -> Res<User> {
    user_by_login(b, login).await?.ok_or_else(RError::not_found)
}

/// A numeric path id; `0` (an unknown natural key) and non-numbers are 404.
pub fn path_id(s: &str) -> Res<u64> {
    s.parse::<u64>().ok().filter(|&i| i != 0).ok_or_else(RError::not_found)
}

/// `find_user!` on `:user_id` (the router rewrote `/users/:username`).
pub async fn find_user<B: AccountsBackend>(b: &B, id: &str) -> Res<User> {
    user_by_id(b, path_id(id)?).await?.ok_or_else(RError::not_found)
}

/// `find_org!` on `:organization_id` (the router rewrote `/orgs/:org`): the
/// account row with type `Organization`, then its aggregate.
pub async fn find_org<B: AccountsBackend>(b: &B, id: &str) -> Res<(User, Organization)> {
    let account = user_by_id(b, path_id(id)?).await?.ok_or_else(RError::not_found)?;
    if !account.account_type.is_organization() {
        return Err(RError::not_found());
    }
    let org = b.orgs().get_org(OrgId(account.id.0)).await.map_err(org_err)?;
    Ok((account, org))
}

pub fn ou(id: u64) -> gitvault_orgs::UserId {
    gitvault_orgs::UserId(id)
}

pub fn is_owner(org: &Organization, user: Option<u64>) -> bool {
    user.is_some_and(|u| org.member_role(ou(u)) == Some(gitvault_orgs::MemberRole::Owner))
}

pub fn is_member(org: &Organization, user: Option<u64>) -> bool {
    user.is_some_and(|u| org.member_role(ou(u)).is_some())
}

/// The caller's id as an org-role subject for an access check: the signed-in
/// person whose credential carries `scope` on the organization. Anyone else
/// (anonymous callers, installations, tokens without the scope) acts as a
/// non-member.
pub fn org_subject(p: &Principal, scope: &AccountScope, org: &Organization) -> Option<u64> {
    let id = p.person_id()?;
    p.has_account_scope(scope, &org_facts(org.id.0)).then_some(id)
}

/// The credential's 403 message for `scope` on the organization, when the
/// credential is what is missing and it may say so.
pub fn org_credential_message(p: &Principal, scope: &AccountScope, org: &Organization) -> Option<&'static str> {
    p.account_credential(scope, &org_facts(org.id.0)).err().flatten()
}

/// Page-number pagination over an in-memory list, with the `Link` header.
pub fn paginate<T: Clone>(
    items: &[T],
    q: &HashMap<String, String>,
    url: String,
    raw_query: Option<&str>,
) -> (Vec<T>, Option<HeaderValue>) {
    let mut pager = Paginator::new(q.get("page").map(String::as_str), q.get("per_page").map(String::as_str));
    pager.collection_size = Some(items.len() as u64);
    let page: Vec<T> =
        items.iter().skip(pager.offset() as usize).take(pager.per_page as usize).cloned().collect();
    let mut links = LinkCollection::new(url, raw_query);
    pager.add_links(&mut links, false);
    (page, links.to_header())
}

pub fn with_link(mut res: Response, link: Option<HeaderValue>) -> Response {
    if let Some(v) = link {
        res.headers_mut().insert(header::LINK, v);
    }
    res
}

/// `receive`: a blank body is nil; malformed JSON is 400.
pub fn parse_body(body: &[u8]) -> Res<Option<Value>> {
    if body.iter().all(u8::is_ascii_whitespace) {
        return Ok(None);
    }
    serde_json::from_slice(body).map(Some).map_err(|_| RError::new(400, "Problems parsing JSON"))
}

/// A JSON object body, or 400 (`receive` with an expected `Hash`).
pub fn parse_object(body: &[u8]) -> Res<serde_json::Map<String, Value>> {
    match parse_body(body)? {
        None => Ok(Default::default()),
        Some(Value::Object(m)) => Ok(m),
        Some(_) => Err(RError::new(400, "Body should be a JSON object")),
    }
}

/// `Invalid request.\n\n<detail>` (input_dependency.rb:289).
pub fn invalid(detail: &str) -> RError {
    RError::new(422, format!("Invalid request.\n\n{detail}"))
}
