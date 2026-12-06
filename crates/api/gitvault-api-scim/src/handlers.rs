//! Handlers. Citations: `organizations_scim.rb` (O),
//! `enterprise_users_scim.rb` (EU), `scim/group_scim.rb` (G),
//! `scim/scim_audit_dependency.rb` (A), `app/scim_helpers.rb` (H).

use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, RawQuery, State};
use axum::http::{HeaderMap, Method};
use axum::response::Response;

use gitvault_api::shared::request::{principal, Authed};
use gitvault_api::Backend;
use gitvault_audit::{prepare, AuditEvent, AuditRecorder, Named, NoGeo, RequestContext};
use gitvault_core::auth::Principal;
use gitvault_orgs::{Business, BusinessId, BusinessRole, MemberRole, OrgError, OrgId, OrgStore, Organization, UserId};
use gitvault_sso::access::{decide, Access, Account, AccountPermission};
use gitvault_sso::enforcement::{org_saml_enabled, sso_enabled_on_business};
use gitvault_sso::group::ExternalGroup;
use gitvault_sso::identity::ExternalIdentity;
use gitvault_sso::provisioning::{Env, Failure, Provisioned, Reason};
use gitvault_sso::scim::{
    self, list_json, paginate, parse_eq_filter, GroupFilter, IdentityFilter, ScimType, INVALID_MULTI_VALUE_DETAIL,
    MISSING_EMAIL_DETAIL,
};
use gitvault_sso::store::{AccountFacts, Directory, IdentityQuery, SsoStore};
use gitvault_sso::{Json, ProviderTarget, UserData};

use crate::serial::{self, Fail, Member, Out};
use crate::ScimBackend;

type R<T = Out> = Result<T, Fail>;
type St<B> = State<Arc<B>>;

fn storage<E>(_: E) -> Fail {
    Fail::api(500, "Server Error")
}

/// The request facts every handler passes along.
struct Req {
    authed: Authed,
    headers: HeaderMap,
    method: Method,
    path: String,
    query: Option<String>,
    body: Bytes,
}

impl Req {
    fn param(&self, name: &str) -> Option<String> {
        let q = self.query.as_deref()?;
        url::form_urlencoded::parse(q.as_bytes()).find(|(k, _)| k == name).map(|(_, v)| v.into_owned())
    }

    /// `receive`: the JSON body. Unparsable JSON is the usual REST 400.
    fn json(&self) -> R<Json> {
        let text = std::str::from_utf8(&self.body).map_err(|_| Fail::api(400, "Problems parsing JSON"))?;
        let j = Json::parse(text).map_err(|_| Fail::api(400, "Problems parsing JSON"))?;
        if !j.is_object() {
            return Err(schema_error("Request body must be a JSON object"));
        }
        Ok(j)
    }
}

/// `deliver_schema_validation_error!` (H:33-37). The request schemas are
/// not ported; only the shape checks the handlers rely on produce this.
fn schema_error(message: &str) -> Fail {
    Fail::scim(400, Some(ScimType::InvalidSyntax), Some(scim::schema_error_detail(&[message.to_owned()])))
}

type BackendEnv<'a, B> = Env<
    'a,
    <B as ScimBackend>::Sso,
    <B as ScimBackend>::Orgs,
    <B as ScimBackend>::Facts,
    <B as ScimBackend>::Directory,
    <B as ScimBackend>::Invitations,
>;

fn env<B: ScimBackend>(b: &B) -> BackendEnv<'_, B> {
    Env {
        store: b.sso(),
        orgs: b.orgs(),
        facts: b.facts(),
        directory: b.directory(),
        invitations: b.invitations(),
        now: b.now(),
    }
}

fn int_id(s: &str) -> Option<u64> {
    if s.is_empty() || !s.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

fn access_fail(a: Access) -> R<UserId> {
    match a {
        Access::Allowed { actor } => Ok(actor),
        Access::Forbidden(m) => Err(Fail::api(403, m)),
        Access::NotFound => Err(Fail::not_found()),
    }
}

fn filter_param(req: &Req) -> R<Option<scim::EqFilter>> {
    match req.param("filter") {
        None => Ok(None),
        Some(f) => parse_eq_filter(&f)
            .map(Some)
            .map_err(|m| Fail::scim(400, Some(ScimType::InvalidFilter), Some(m.to_owned()))),
    }
}

/// `JSON false` exactly (`json["active"] == false`).
fn is_false(v: Option<&Json>) -> bool {
    matches!(v, Some(Json::Bool(false)))
}

fn blank(v: Option<&Json>) -> bool {
    match v {
        None | Some(Json::Null) | Some(Json::Bool(false)) => true,
        Some(Json::String(s)) => s.trim().is_empty(),
        Some(Json::Array(a)) => a.is_empty(),
        Some(Json::Object(o)) => o.is_empty(),
        _ => false,
    }
}

fn operations(json: &Json) -> R<Vec<Json>> {
    match json.get("Operations") {
        Some(Json::Array(ops)) => Ok(ops.clone()),
        _ => Err(schema_error("Operations is required and must be an array")),
    }
}

fn result_error(f: &Failure, joiner: &str) -> Fail {
    Fail::scim(f.status(), None, Some(f.messages().join(joiner)))
}

// --------------------------------------------------------------- audit

/// The acting user for audit entries.
async fn actor_named<B: ScimBackend>(b: &B, actor: UserId) -> Named {
    let login = b.directory().login(actor).await.ok().flatten().unwrap_or_default();
    Named::new(login, actor.0)
}

fn context(req: &Req, actor: Option<Named>) -> RequestContext {
    let h = |name: &str| req.headers.get(name).and_then(|v| v.to_str().ok()).map(str::to_owned);
    RequestContext {
        actor,
        user_agent: h("user-agent"),
        request_id: h("x-gitvault-request-id"),
        request_method: Some(req.method.as_str().to_lowercase()),
        query_string: req.query.clone(),
        ..Default::default()
    }
}

async fn record<B: ScimBackend>(b: &B, req: &Req, actor: Option<Named>, event: AuditEvent) {
    let entry = prepare(event, &context(req, actor), b.now() * 1000, &NoGeo);
    // A logging failure never fails the request (audit service.rb:232-252).
    let _ = b.audit().record(entry).await;
}

/// The attributes `sanitize_sensitive_fields` keeps (A:15).
const DEFAULT_SCIM_ATTRIBUTES: [&str; 9] =
    ["schemas", "username", "name", "emails", "displayname", "externalid", "active", "roles", "groups"];

/// `sanitize_api_request_body` (A:75-110): Users bodies keep only the
/// default attributes; Groups bodies are kept whole.
fn sanitized_body(req: &Req, groups: bool) -> Option<String> {
    let text = std::str::from_utf8(&req.body).ok()?;
    if text.is_empty() {
        return None;
    }
    if groups {
        return Some(text.to_owned());
    }
    let Ok(mut j) = Json::parse(text) else { return Some(text.to_owned()) };
    let keep = |k: &str| DEFAULT_SCIM_ATTRIBUTES.contains(&k.to_lowercase().as_str());
    match req.method.as_str() {
        "POST" | "PUT" => {
            if let Json::Object(pairs) = &mut j {
                pairs.retain(|(k, _)| keep(k));
            }
        }
        "PATCH" => {
            if let Json::Object(pairs) = &mut j {
                for (k, v) in pairs.iter_mut() {
                    if k != "Operations" {
                        continue;
                    }
                    if let Json::Array(ops) = v {
                        ops.retain_mut(|op| match op.get("path").and_then(Json::as_str) {
                            Some(p) => keep(p),
                            None => {
                                if let Some(Json::Object(val)) = op.get("value").cloned().as_mut() {
                                    val.retain(|(k, _)| keep(k));
                                    op.set("value", Json::Object(val.clone()));
                                }
                                true
                            }
                        });
                    }
                }
            }
        }
        _ => {}
    }
    Some(serde_json::to_string(&j).expect("json"))
}

/// `instrument_scim_api_request` (A:19-44).
#[allow(clippy::too_many_arguments)]
async fn scim_api_audit<B: ScimBackend>(
    b: &B,
    req: &Req,
    route: &str,
    guid: Option<&str>,
    groups: bool,
    business: Option<&Business>,
    actor: Option<UserId>,
    out: &Out,
) {
    if req.method == Method::GET && (200..400).contains(&out.status) {
        return;
    }
    let prefix = if groups { "external_group" } else { "external_identity" };
    let suffix = if out.status >= 400 { "scim_api_failure" } else { "scim_api_success" };
    let mut event = AuditEvent::new(format!("{prefix}.{suffix}"))
        .with("query_string", req.query.clone().unwrap_or_default())
        .with_opt("api_request_body", sanitized_body(req, groups))
        .with("request_method", req.method.as_str())
        .with("route", route)
        .with("status_code", u64::from(out.status))
        .with("url_path", req.path.as_str());
    if let Some(g) = guid {
        event = event.with(if groups { "scim_group_id" } else { "scim_user_id" }, g);
    }
    if out.status >= 400 {
        event = event.with_opt("message", out.body.clone().filter(|b| !b.trim().is_empty()));
    }
    if let Some(biz) = business {
        event = event.business(Some(Named::new(biz.slug.clone(), biz.id.0)));
    }
    let actor = match actor {
        Some(a) => Some(actor_named(b, a).await),
        None => None,
    };
    record(b, req, actor, event).await;
}

// -------------------------------------------------------- organizations

struct OrgCtx {
    org: Organization,
    actor: UserId,
}

/// `find_org!`, `scim_processing_error_code?` (H:18-27), then
/// `control_access :org_scim_reader` / `:manage_org_users`.
async fn org_ctx<B: ScimBackend>(b: &B, req: &Req, id: &str, write: bool) -> R<OrgCtx> {
    let p = principal(&req.authed, b.api().authn(), &req.headers)?;
    let org_id = int_id(id).ok_or_else(Fail::not_found)?;
    let org = match b.orgs().get_org(OrgId(org_id)).await {
        Ok(o) => o,
        Err(OrgError::OrgNotFound(_)) => return Err(Fail::not_found()),
        Err(e) => return Err(storage(e)),
    };
    if sso_enabled_on_business(b.sso(), b.facts(), &org).await.map_err(storage)? {
        return Err(Fail::api(
            403,
            "SCIM is not enabled for this organization: SAML SSO is configured on the enterprise account.",
        ));
    }
    if !org_saml_enabled(b.sso(), b.facts(), org.id).await.map_err(storage)? {
        return Err(Fail::not_found());
    }
    let perm = if write { AccountPermission::OrgScimWrite } else { AccountPermission::OrgScimRead };
    let owner = |u: UserId| org.member_role(u) == Some(MemberRole::Owner);
    let actor = access_fail(decide(&p, owner, b.policy(), perm, Account::Org(org.id)))?;
    Ok(OrgCtx { org, actor })
}

async fn org_identity<B: ScimBackend>(b: &B, org: &Organization, guid: &str) -> R<ExternalIdentity> {
    b.sso()
        .identity_by_guid(ProviderTarget::Org(org.id), guid)
        .await
        .map_err(storage)?
        .ok_or_else(|| Fail::resource_not_found(guid))
}

fn org_hash<B: ScimBackend>(b: &B, org: &Organization, p: &Provisioned) -> Json {
    serial::org_identity(b.api().config(), &org.login, &p.identity, p.destroyed)
}

/// O:18-48.
async fn org_list_impl<B: ScimBackend>(b: &B, req: &Req, id: &str) -> R {
    let c = org_ctx(b, req, id, false).await?;
    let query = match filter_param(req)? {
        Some(f) => IdentityQuery::Filter(IdentityFilter::from_eq(f)),
        None => IdentityQuery::All,
    };
    let all: Vec<ExternalIdentity> = b
        .sso()
        .identities(ProviderTarget::Org(c.org.id), query)
        .await
        .map_err(storage)?
        .into_iter()
        .filter(ExternalIdentity::is_scim_provisioned)
        .collect();
    let start = scim::start_index(req.param("startIndex").as_deref());
    let count = scim::count(req.param("count").as_deref());
    let page = paginate(&all, start, count);
    let cfg = b.api().config();
    let resources = page.iter().map(|i| serial::org_identity(cfg, &c.org.login, i, false)).collect();
    Ok(Out::scim(200, &list_json(all.len(), start, resources)))
}

/// O:51-64.
async fn org_get_impl<B: ScimBackend>(b: &B, req: &Req, id: &str, guid: &str) -> R {
    let c = org_ctx(b, req, id, false).await?;
    let i = org_identity(b, &c.org, guid).await?;
    Ok(Out::scim(200, &serial::org_identity(b.api().config(), &c.org.login, &i, false)))
}

/// O:67-120.
async fn org_create_impl<B: ScimBackend>(b: &B, req: &Req, id: &str) -> R {
    let c = org_ctx(b, req, id, true).await?;
    let json = req.json()?;
    let data = UserData::load_scim_user(&json)
        .ok_or_else(|| Fail::scim(400, Some(ScimType::InvalidSyntax), Some(INVALID_MULTI_VALUE_DETAIL.into())))?;
    match env(b).org_provision_and_invite(c.org.id, data, c.actor).await {
        Ok(p) => Ok(Out::scim(201, &org_hash(b, &c.org, &p))),
        Err(f) if f.has(Reason::InvalidIdentity) => Err(Fail::scim(f.status(), Some(ScimType::Uniqueness), None)),
        Err(f) => Err(result_error(&f, " ")),
    }
}

/// O:122-166.
async fn org_replace_impl<B: ScimBackend>(b: &B, req: &Req, id: &str, guid: &str) -> R {
    let c = org_ctx(b, req, id, true).await?;
    org_identity(b, &c.org, guid).await?;
    let json = req.json()?;
    let data = UserData::load_scim_user(&json)
        .ok_or_else(|| Fail::scim(400, Some(ScimType::InvalidSyntax), Some(INVALID_MULTI_VALUE_DETAIL.into())))?;
    let result = if is_false(json.get("active")) {
        env(b).org_deprovision(c.org.id, guid, c.actor).await
    } else {
        env(b).org_provision(c.org.id, guid, data, Some(c.actor)).await
    };
    match result {
        Ok(p) => Ok(Out::scim(200, &org_hash(b, &c.org, &p))),
        Err(f) if f.has(Reason::IdentityNotFound) => Err(Fail::resource_not_found(guid)),
        Err(f) => Err(result_error(&f, "\n")),
    }
}

/// O:169-233. Legacy answers a pathless `remove` and an unappliable
/// operation with a 500 (a wrong keyword argument and an unrescued
/// `OperationError`); here they are the 400s the code intends.
async fn org_patch_impl<B: ScimBackend>(b: &B, req: &Req, id: &str, guid: &str) -> R {
    let c = org_ctx(b, req, id, true).await?;
    let identity = org_identity(b, &c.org, guid).await?;
    let json = req.json()?;
    let mut data = identity.scim.clone();
    for op in operations(&json)? {
        let name = op.get("op").and_then(Json::as_str);
        if name == Some("remove") && blank(op.get("path")) {
            return Err(Fail::scim(400, Some(ScimType::NoTarget), None));
        }
        let value = op.get("value");
        if name == Some("replace") && value.is_some_and(Json::is_object) && is_false(value.and_then(|v| v.get("active"))) {
            return match env(b).org_deprovision(c.org.id, guid, c.actor).await {
                Ok(p) => Ok(Out::scim(200, &org_hash(b, &c.org, &p))),
                Err(f) => Err(result_error(&f, "\n")),
            };
        }
        data = scim::apply(&data, &op).map_err(|e| Fail::Scim(e.to_scim()))?;
    }
    match env(b).org_provision(c.org.id, guid, data, Some(c.actor)).await {
        Ok(p) => Ok(Out::scim(200, &org_hash(b, &c.org, &p))),
        Err(f) => Err(result_error(&f, "\n")),
    }
}

/// O:236-269.
async fn org_delete_impl<B: ScimBackend>(b: &B, req: &Req, id: &str, guid: &str) -> R {
    let c = org_ctx(b, req, id, true).await?;
    org_identity(b, &c.org, guid).await?;
    match env(b).org_deprovision(c.org.id, guid, c.actor).await {
        Ok(_) => Ok(Out::empty(204)),
        Err(f) => Err(result_error(&f, "\n")),
    }
}

// ----------------------------------------------------------- enterprises

const MEMBERSHIP_UNSUPPORTED: &str = "This Enterprise account does not support membership provisioning.";
const GROUPS_UNSUPPORTED: &str = "This Enterprise account does not support group provisioning.";

struct EntCtx {
    business: Business,
    actor: UserId,
}

async fn find_business<B: ScimBackend>(b: &B, id: &str) -> R<Business> {
    let bid = int_id(id).ok_or_else(Fail::not_found)?;
    match b.orgs().get_business(BusinessId(bid)).await {
        Ok(biz) => Ok(biz),
        Err(OrgError::BusinessNotFound(_)) => Err(Fail::not_found()),
        Err(e) => Err(storage(e)),
    }
}

/// `external_provider_enabled?`: SAML or OIDC on the enterprise.
async fn provider_enabled<B: ScimBackend>(b: &B, biz: &Business) -> R<bool> {
    let saml = b.sso().provider(ProviderTarget::Business(biz.id)).await.map_err(storage)?.is_some();
    Ok(saml || b.facts().business(biz.id).await.map_err(storage)?.oidc)
}

fn enterprise_access<B: ScimBackend>(b: &B, p: &Principal, biz: &Business, write: bool) -> R<UserId> {
    let perm = if write { AccountPermission::EnterpriseScimWrite } else { AccountPermission::EnterpriseScimRead };
    let owner = |u: UserId| biz.role_of(u) == BusinessRole::Owner;
    access_fail(decide(p, owner, b.policy(), perm, Account::Business(biz.id)))
}

/// `find_enterprise!`, `enterprise_scim_enabled` (user_scim.rb:112-121,
/// base_scim.rb:59-66), `control_access :standard_authorization`.
/// Only the IdP-provisioning (non managed-user) provisioner is ported: a
/// managed-user enterprise is answered as not supporting provisioning.
async fn users_ctx<B: ScimBackend>(b: &B, req: &Req, id: &str, write: bool, message: Option<&str>) -> R<EntCtx> {
    let p = principal(&req.authed, b.api().authn(), &req.headers)?;
    let business = find_business(b, id).await?;
    let facts = b.facts().business(business.id).await.map_err(storage)?;
    let enabled = provider_enabled(b, &business).await? && facts.idp_provisioning && !facts.emu;
    if !enabled {
        let msg = if facts.emu { Some(MEMBERSHIP_UNSUPPORTED) } else { message };
        return Err(Fail::api(404, msg.unwrap_or("Not Found")));
    }
    let actor = enterprise_access(b, &p, &business, write)?;
    Ok(EntCtx { business, actor })
}

fn ent_hash<B: ScimBackend>(b: &B, biz: &Business, p: &Provisioned) -> Json {
    serial::enterprise_identity(b.api().config(), &biz.slug, &p.identity, p.destroyed)
}

async fn ent_identity<B: ScimBackend>(b: &B, biz: &Business, guid: &str, live_only: bool) -> R<ExternalIdentity> {
    b.sso()
        .identity_by_guid(ProviderTarget::Business(biz.id), guid)
        .await
        .map_err(storage)?
        .filter(|i| !live_only || i.deleted_at.is_none())
        .ok_or_else(|| Fail::resource_not_found(guid))
}

/// EU:18-61.
async fn ent_list_impl<B: ScimBackend>(b: &B, req: &Req, id: &str, ctx: &mut Option<EntCtx>) -> R {
    let c = ctx.insert(users_ctx(b, req, id, false, None).await?);
    let query = match filter_param(req)? {
        Some(f) => IdentityQuery::Filter(IdentityFilter::from_eq(f)),
        None => IdentityQuery::All,
    };
    let all: Vec<ExternalIdentity> = b
        .sso()
        .identities(ProviderTarget::Business(c.business.id), query)
        .await
        .map_err(storage)?
        .into_iter()
        .filter(|i| i.deleted_at.is_none() && i.is_scim_provisioned())
        .collect();
    let start = scim::start_index(req.param("startIndex").as_deref());
    let count = scim::count(req.param("count").as_deref());
    let cfg = b.api().config();
    let resources =
        paginate(&all, start, count).iter().map(|i| serial::enterprise_identity(cfg, &c.business.slug, i, false)).collect();
    Ok(Out::scim(200, &list_json(all.len(), start, resources)))
}

/// EU:64-93.
async fn ent_get_impl<B: ScimBackend>(b: &B, req: &Req, id: &str, guid: &str, ctx: &mut Option<EntCtx>) -> R {
    let c = ctx.insert(users_ctx(b, req, id, false, None).await?);
    let i = ent_identity(b, &c.business, guid, true).await?;
    Ok(Out::scim(200, &serial::enterprise_identity(b.api().config(), &c.business.slug, &i, false)))
}

fn load_user(json: &Json) -> R<UserData> {
    UserData::load_scim_user(json)
        .ok_or_else(|| Fail::scim(400, Some(ScimType::InvalidSyntax), Some(INVALID_MULTI_VALUE_DETAIL.into())))
}

fn require_email(data: &UserData) -> R<()> {
    if data.email().is_none() {
        return Err(Fail::scim(400, Some(ScimType::InvalidSyntax), Some(MISSING_EMAIL_DETAIL.into())));
    }
    Ok(())
}

/// EU:96-183. A `groups` attribute would also sync organization
/// memberships (`provision_and_invite`); that is not ported.
async fn ent_create_impl<B: ScimBackend>(b: &B, req: &Req, id: &str, ctx: &mut Option<EntCtx>) -> R {
    let c = ctx.insert(users_ctx(b, req, id, true, Some(MEMBERSHIP_UNSUPPORTED)).await?);
    let json = req.json()?;
    let data = load_user(&json)?;
    require_email(&data)?;
    match env(b).business_provision(c.business.id, None, data).await {
        Ok(p) => Ok(Out::scim(201, &ent_hash(b, &c.business, &p))),
        Err(f) if f.has(Reason::InvalidIdentity) => Err(Fail::scim(f.status(), Some(ScimType::Uniqueness), None)),
        Err(f) => Err(result_error(&f, " ")),
    }
}

/// EU:186-266.
async fn ent_replace_impl<B: ScimBackend>(b: &B, req: &Req, id: &str, guid: &str, ctx: &mut Option<EntCtx>) -> R {
    let c = ctx.insert(users_ctx(b, req, id, true, None).await?);
    let identity = ent_identity(b, &c.business, guid, false).await?;
    let json = req.json()?;
    let data = load_user(&json)?;
    let result = if identity.scim.active() && is_false(json.get("active")) {
        env(b).business_deprovision(c.business.id, guid, c.actor).await
    } else {
        require_email(&data)?;
        env(b).business_provision(c.business.id, Some(identity), data).await
    };
    match result {
        Ok(p) => Ok(Out::scim(200, &ent_hash(b, &c.business, &p))),
        Err(f) => Err(result_error(&f, "\n")),
    }
}

/// EU:269-341.
async fn ent_patch_impl<B: ScimBackend>(b: &B, req: &Req, id: &str, guid: &str, ctx: &mut Option<EntCtx>) -> R {
    let c = ctx.insert(users_ctx(b, req, id, true, None).await?);
    let identity = ent_identity(b, &c.business, guid, false).await?;
    let json = req.json()?;
    let patched = scim::process_operations(&identity.scim, &operations(&json)?).map_err(|e| {
        // Legacy passes no detail here (EU:300-302).
        let s = e.to_scim();
        Fail::scim(s.status, s.scim_type, None)
    })?;
    let result = if identity.scim.active() && !patched.active() {
        env(b).business_deprovision(c.business.id, guid, c.actor).await
    } else {
        env(b).business_provision(c.business.id, Some(identity), patched).await
    };
    match result {
        Ok(p) => Ok(Out::scim(200, &ent_hash(b, &c.business, &p))),
        Err(f) => Err(result_error(&f, "\n")),
    }
}

/// EU:344-389.
async fn ent_delete_impl<B: ScimBackend>(b: &B, req: &Req, id: &str, guid: &str, ctx: &mut Option<EntCtx>) -> R {
    let c = ctx.insert(users_ctx(b, req, id, true, None).await?);
    ent_identity(b, &c.business, guid, false).await?;
    match env(b).business_deprovision(c.business.id, guid, c.actor).await {
        Ok(_) => Ok(Out::empty(204)),
        Err(f) => Err(result_error(&f, "\n")),
    }
}

// ---------------------------------------------------------------- groups

/// `enterprise_scim_enabled` for groups (G:144-155). Groups are the
/// `ExternalGroup` provisioner of managed-user enterprises; the
/// organization-syncing group identities of IdP-provisioning enterprises
/// (enterprise_groups_scim.rb) are not ported and answer as disabled.
async fn groups_ctx<B: ScimBackend>(b: &B, req: &Req, id: &str, write: bool, status: u16) -> R<EntCtx> {
    let p = principal(&req.authed, b.api().authn(), &req.headers)?;
    let business = find_business(b, id).await?;
    let facts = b.facts().business(business.id).await.map_err(storage)?;
    let enabled = facts.emu && facts.scim_groups && provider_enabled(b, &business).await?;
    if !enabled {
        return Err(if facts.emu {
            Fail::api(status, GROUPS_UNSUPPORTED)
        } else if status == 400 {
            Fail::api(400, MEMBERSHIP_UNSUPPORTED)
        } else {
            Fail::not_found()
        });
    }
    let actor = enterprise_access(b, &p, &business, write)?;
    Ok(EntCtx { business, actor })
}

async fn find_group<B: ScimBackend>(b: &B, biz: &Business, guid: &str) -> R<ExternalGroup> {
    b.sso()
        .group_by_guid(ProviderTarget::Business(biz.id), guid)
        .await
        .map_err(storage)?
        .filter(|g| g.deleted_at.is_none())
        .ok_or_else(|| Fail::resource_not_found(guid))
}

/// `enterprise_group_member_array`: active member identities, shown with
/// the linked user's display name.
async fn members<B: ScimBackend>(b: &B, g: &ExternalGroup) -> R<Vec<Member>> {
    let mut out = Vec::new();
    for i in b.sso().identities_by_ids(&g.members).await.map_err(storage)? {
        if !i.is_active() {
            continue;
        }
        let display = match i.user {
            Some(u) => b.directory().display_name(u).await.map_err(storage)?.map(Json::from),
            None => i.scim.display_name().map(Json::from),
        };
        out.push(Member { guid: i.guid.0.clone(), display: display.unwrap_or(Json::Null) });
    }
    Ok(out)
}

async fn group_json<B: ScimBackend>(b: &B, biz: &Business, g: &ExternalGroup, excluded: &[String]) -> R<Json> {
    let m = if excluded.iter().any(|e| e == "members") { Vec::new() } else { members(b, g).await? };
    Ok(serial::group(b.api().config(), &biz.slug, g, &m, excluded))
}

/// `deliver_result_error` (G:445-475).
fn group_error(f: &Failure) -> Fail {
    if f.has(Reason::InvalidIdentity) || f.has(Reason::DuplicateGroupFound) {
        Fail::scim(409, Some(ScimType::Uniqueness), None)
    } else if f.has(Reason::Forbidden) {
        Fail::scim(403, None, Some(f.messages().join("\n")))
    } else {
        result_error(f, "\n")
    }
}

/// `ExternalGroup#instrument_event` (external_group.rb:204-237).
async fn group_audit<B: ScimBackend>(b: &B, req: &Req, c: &EntCtx, g: &ExternalGroup, operation: &str) {
    let event = AuditEvent::new(format!("external_group.{operation}"))
        .with("operation", operation)
        .with("external_group_id", g.id.0)
        .with("external_group", g.display_name.as_str())
        .with("external_group_external_id", g.external_id.as_str())
        .with("provider_type", ProviderTarget::Business(c.business.id).provider_type())
        .with("scim_group_id", g.guid.as_str())
        .business(Some(Named::new(c.business.slug.clone(), c.business.id.0)));
    let actor = actor_named(b, c.actor).await;
    record(b, req, Some(actor), event).await;
}

/// G:162-198.
async fn group_list_impl<B: ScimBackend>(b: &B, req: &Req, id: &str, ctx: &mut Option<EntCtx>) -> R {
    let c = ctx.insert(groups_ctx(b, req, id, false, 404).await?);
    let filter = filter_param(req)?.map(GroupFilter::from_eq);
    let all: Vec<ExternalGroup> = b
        .sso()
        .groups(ProviderTarget::Business(c.business.id), filter)
        .await
        .map_err(storage)?
        .into_iter()
        .filter(|g| g.deleted_at.is_none())
        .collect();
    let excluded = serial::excluded(req.param("excludedAttributes").as_deref());
    let start = scim::start_index(req.param("startIndex").as_deref());
    let count = scim::count(req.param("count").as_deref());
    let mut resources = Vec::new();
    for g in paginate(&all, start, count) {
        resources.push(group_json(b, &c.business, &g, &excluded).await?);
    }
    Ok(Out::scim(200, &list_json(all.len(), start, resources)))
}

/// G:201-221.
async fn group_get_impl<B: ScimBackend>(b: &B, req: &Req, id: &str, guid: &str, ctx: &mut Option<EntCtx>) -> R {
    let c = ctx.insert(groups_ctx(b, req, id, false, 404).await?);
    let g = find_group(b, &c.business, guid).await?;
    let excluded = serial::excluded(req.param("excludedAttributes").as_deref());
    Ok(Out::scim(200, &group_json(b, &c.business, &g, &excluded).await?))
}

/// G:226-249.
async fn group_create_impl<B: ScimBackend>(b: &B, req: &Req, id: &str, ctx: &mut Option<EntCtx>) -> R {
    let c = ctx.insert(groups_ctx(b, req, id, true, 400).await?);
    let json = req.json()?;
    let data = UserData::load_scim_group(&json);
    let g = env(b).group_provision(c.business.id, data).await.map_err(|f| group_error(&f))?;
    group_audit(b, req, c, &g, "provision").await;
    Ok(Out::scim(201, &group_json(b, &c.business, &g, &[]).await?))
}

async fn group_update<B: ScimBackend>(b: &B, req: &Req, c: &EntCtx, g: ExternalGroup, data: UserData) -> R<ExternalGroup> {
    let old_name = g.display_name.clone();
    let renamed = data.fetch("displayName").map(|a| a.value.to_ruby_s()).is_some_and(|n| n != old_name);
    let g = env(b).group_update(c.business.id, g, data).await.map_err(|f| group_error(&f))?;
    group_audit(b, req, c, &g, "update").await;
    if renamed {
        group_audit(b, req, c, &g, "update_display_name").await;
    }
    Ok(g)
}

/// G:254-308. Members are replaced when the body has a `members` array
/// (an empty one too, except for OIDC enterprises: `process_empty_members`).
async fn group_replace_impl<B: ScimBackend>(b: &B, req: &Req, id: &str, guid: &str, ctx: &mut Option<EntCtx>) -> R {
    let c = ctx.insert(groups_ctx(b, req, id, true, 404).await?);
    let g = find_group(b, &c.business, guid).await?;
    let json = req.json()?;
    let mut data = UserData::load_scim_group(&json);
    if let Some(m) = json.get("members").filter(|m| !m.is_null()) {
        let oidc = b.facts().business(c.business.id).await.map_err(storage)?.oidc;
        let any = m.as_array().is_some_and(|a| !a.is_empty());
        if !oidc || any {
            data.replace_all_members = true;
        }
    }
    let g = group_update(b, req, c, g, data).await?;
    Ok(Out::scim(200, &group_json(b, &c.business, &g, &[]).await?))
}

/// G:313-367. Answers 200 without `members` (the Azure 204 is not ported).
async fn group_patch_impl<B: ScimBackend>(b: &B, req: &Req, id: &str, guid: &str, ctx: &mut Option<EntCtx>) -> R {
    let c = ctx.insert(groups_ctx(b, req, id, true, 404).await?);
    let g = find_group(b, &c.business, guid).await?;
    let json = req.json()?;
    // `scim_group_data(include_members: false)`.
    let mut base = UserData::default();
    base.append("userName", Json::str(g.display_name.as_str()), Vec::new());
    base.append("displayName", Json::str(g.display_name.as_str()), Vec::new());
    base.append("externalId", Json::str(g.external_id.as_str()), Vec::new());
    let data = scim::process_operations(&base, &operations(&json)?).map_err(|e| Fail::Scim(e.to_scim()))?;
    let g = group_update(b, req, c, g, data).await?;
    Ok(Out::scim(200, &group_json(b, &c.business, &g, &["members".to_owned()]).await?))
}

/// G:372-408: soft delete.
async fn group_delete_impl<B: ScimBackend>(b: &B, req: &Req, id: &str, guid: &str, ctx: &mut Option<EntCtx>) -> R {
    let c = ctx.insert(groups_ctx(b, req, id, true, 404).await?);
    let g = find_group(b, &c.business, guid).await?;
    let g = env(b).group_deprovision(g).await.map_err(|f| group_error(&f))?;
    group_audit(b, req, c, &g, "delete").await;
    Ok(Out::empty(204))
}

// ------------------------------------------------------------- plumbing

fn finish<B: ScimBackend>(b: &B, r: R) -> Out {
    match r {
        Ok(o) => o,
        Err(f) => f.render(b.api().config()),
    }
}

macro_rules! req {
    ($a:ident, $h:ident, $m:ident, $uri:ident, $q:ident, $body:expr) => {
        Req { authed: $a, headers: $h, method: $m, path: $uri.path().to_owned(), query: $q, body: $body }
    };
}

type Uri = axum::http::Uri;
type P1 = Path<String>;
type P2 = Path<(String, String)>;

#[allow(clippy::too_many_arguments)]
pub async fn org_list<B: ScimBackend>(State(b): St<B>, a: Authed, h: HeaderMap, m: Method, u: Uri, Path(id): P1, RawQuery(q): RawQuery) -> Response {
    let req = req!(a, h, m, u, q, Bytes::new());
    finish(&*b, org_list_impl(&*b, &req, &id).await).into_response()
}

#[allow(clippy::too_many_arguments)]
pub async fn org_get<B: ScimBackend>(State(b): St<B>, a: Authed, h: HeaderMap, m: Method, u: Uri, Path((id, g)): P2, RawQuery(q): RawQuery) -> Response {
    let req = req!(a, h, m, u, q, Bytes::new());
    finish(&*b, org_get_impl(&*b, &req, &id, &g).await).into_response()
}

#[allow(clippy::too_many_arguments)]
pub async fn org_create<B: ScimBackend>(State(b): St<B>, a: Authed, h: HeaderMap, m: Method, u: Uri, Path(id): P1, RawQuery(q): RawQuery, body: Bytes) -> Response {
    let req = req!(a, h, m, u, q, body);
    finish(&*b, org_create_impl(&*b, &req, &id).await).into_response()
}

#[allow(clippy::too_many_arguments)]
pub async fn org_replace<B: ScimBackend>(State(b): St<B>, a: Authed, h: HeaderMap, m: Method, u: Uri, Path((id, g)): P2, RawQuery(q): RawQuery, body: Bytes) -> Response {
    let req = req!(a, h, m, u, q, body);
    finish(&*b, org_replace_impl(&*b, &req, &id, &g).await).into_response()
}

#[allow(clippy::too_many_arguments)]
pub async fn org_patch<B: ScimBackend>(State(b): St<B>, a: Authed, h: HeaderMap, m: Method, u: Uri, Path((id, g)): P2, RawQuery(q): RawQuery, body: Bytes) -> Response {
    let req = req!(a, h, m, u, q, body);
    finish(&*b, org_patch_impl(&*b, &req, &id, &g).await).into_response()
}

#[allow(clippy::too_many_arguments)]
pub async fn org_delete<B: ScimBackend>(State(b): St<B>, a: Authed, h: HeaderMap, m: Method, u: Uri, Path((id, g)): P2, RawQuery(q): RawQuery, body: Bytes) -> Response {
    let req = req!(a, h, m, u, q, body);
    finish(&*b, org_delete_impl(&*b, &req, &id, &g).await).into_response()
}

/// Runs an enterprise handler and records the `scim_api_*` entry.
async fn audited<B: ScimBackend>(
    b: &B,
    req: &Req,
    route: &str,
    guid: Option<&str>,
    groups: bool,
    ctx: Option<EntCtx>,
    r: R,
) -> Response {
    let out = finish(b, r);
    scim_api_audit(b, req, route, guid, groups, ctx.as_ref().map(|c| &c.business), ctx.as_ref().map(|c| c.actor), &out)
        .await;
    out.into_response()
}

const USERS_ROUTE: &str = "/scim/v2/enterprises/:enterprise_id/Users";
const USER_ROUTE: &str = "/scim/v2/enterprises/:enterprise_id/Users/:external_identity_guid";
const GROUPS_ROUTE: &str = "/scim/v2/enterprises/:enterprise_id/Groups";
const GROUP_ROUTE: &str = "/scim/v2/enterprises/:enterprise_id/Groups/:external_identity_guid";

#[allow(clippy::too_many_arguments)]
pub async fn ent_list<B: ScimBackend>(State(b): St<B>, a: Authed, h: HeaderMap, m: Method, u: Uri, Path(id): P1, RawQuery(q): RawQuery) -> Response {
    let req = req!(a, h, m, u, q, Bytes::new());
    let mut ctx = None;
    let r = ent_list_impl(&*b, &req, &id, &mut ctx).await;
    audited(&*b, &req, USERS_ROUTE, None, false, ctx, r).await
}

#[allow(clippy::too_many_arguments)]
pub async fn ent_get<B: ScimBackend>(State(b): St<B>, a: Authed, h: HeaderMap, m: Method, u: Uri, Path((id, g)): P2, RawQuery(q): RawQuery) -> Response {
    let req = req!(a, h, m, u, q, Bytes::new());
    let mut ctx = None;
    let r = ent_get_impl(&*b, &req, &id, &g, &mut ctx).await;
    audited(&*b, &req, USER_ROUTE, Some(&g), false, ctx, r).await
}

#[allow(clippy::too_many_arguments)]
pub async fn ent_create<B: ScimBackend>(State(b): St<B>, a: Authed, h: HeaderMap, m: Method, u: Uri, Path(id): P1, RawQuery(q): RawQuery, body: Bytes) -> Response {
    let req = req!(a, h, m, u, q, body);
    let mut ctx = None;
    let r = ent_create_impl(&*b, &req, &id, &mut ctx).await;
    audited(&*b, &req, USERS_ROUTE, None, false, ctx, r).await
}

#[allow(clippy::too_many_arguments)]
pub async fn ent_replace<B: ScimBackend>(State(b): St<B>, a: Authed, h: HeaderMap, m: Method, u: Uri, Path((id, g)): P2, RawQuery(q): RawQuery, body: Bytes) -> Response {
    let req = req!(a, h, m, u, q, body);
    let mut ctx = None;
    let r = ent_replace_impl(&*b, &req, &id, &g, &mut ctx).await;
    audited(&*b, &req, USER_ROUTE, Some(&g), false, ctx, r).await
}

#[allow(clippy::too_many_arguments)]
pub async fn ent_patch<B: ScimBackend>(State(b): St<B>, a: Authed, h: HeaderMap, m: Method, u: Uri, Path((id, g)): P2, RawQuery(q): RawQuery, body: Bytes) -> Response {
    let req = req!(a, h, m, u, q, body);
    let mut ctx = None;
    let r = ent_patch_impl(&*b, &req, &id, &g, &mut ctx).await;
    audited(&*b, &req, USER_ROUTE, Some(&g), false, ctx, r).await
}

#[allow(clippy::too_many_arguments)]
pub async fn ent_delete<B: ScimBackend>(State(b): St<B>, a: Authed, h: HeaderMap, m: Method, u: Uri, Path((id, g)): P2, RawQuery(q): RawQuery, body: Bytes) -> Response {
    let req = req!(a, h, m, u, q, body);
    let mut ctx = None;
    let r = ent_delete_impl(&*b, &req, &id, &g, &mut ctx).await;
    audited(&*b, &req, USER_ROUTE, Some(&g), false, ctx, r).await
}

#[allow(clippy::too_many_arguments)]
pub async fn group_list<B: ScimBackend>(State(b): St<B>, a: Authed, h: HeaderMap, m: Method, u: Uri, Path(id): P1, RawQuery(q): RawQuery) -> Response {
    let req = req!(a, h, m, u, q, Bytes::new());
    let mut ctx = None;
    let r = group_list_impl(&*b, &req, &id, &mut ctx).await;
    audited(&*b, &req, GROUPS_ROUTE, None, true, ctx, r).await
}

#[allow(clippy::too_many_arguments)]
pub async fn group_get<B: ScimBackend>(State(b): St<B>, a: Authed, h: HeaderMap, m: Method, u: Uri, Path((id, g)): P2, RawQuery(q): RawQuery) -> Response {
    let req = req!(a, h, m, u, q, Bytes::new());
    let mut ctx = None;
    let r = group_get_impl(&*b, &req, &id, &g, &mut ctx).await;
    audited(&*b, &req, GROUP_ROUTE, Some(&g), true, ctx, r).await
}

#[allow(clippy::too_many_arguments)]
pub async fn group_create<B: ScimBackend>(State(b): St<B>, a: Authed, h: HeaderMap, m: Method, u: Uri, Path(id): P1, RawQuery(q): RawQuery, body: Bytes) -> Response {
    let req = req!(a, h, m, u, q, body);
    let mut ctx = None;
    let r = group_create_impl(&*b, &req, &id, &mut ctx).await;
    audited(&*b, &req, GROUPS_ROUTE, None, true, ctx, r).await
}

#[allow(clippy::too_many_arguments)]
pub async fn group_replace<B: ScimBackend>(State(b): St<B>, a: Authed, h: HeaderMap, m: Method, u: Uri, Path((id, g)): P2, RawQuery(q): RawQuery, body: Bytes) -> Response {
    let req = req!(a, h, m, u, q, body);
    let mut ctx = None;
    let r = group_replace_impl(&*b, &req, &id, &g, &mut ctx).await;
    audited(&*b, &req, GROUP_ROUTE, Some(&g), true, ctx, r).await
}

#[allow(clippy::too_many_arguments)]
pub async fn group_patch<B: ScimBackend>(State(b): St<B>, a: Authed, h: HeaderMap, m: Method, u: Uri, Path((id, g)): P2, RawQuery(q): RawQuery, body: Bytes) -> Response {
    let req = req!(a, h, m, u, q, body);
    let mut ctx = None;
    let r = group_patch_impl(&*b, &req, &id, &g, &mut ctx).await;
    audited(&*b, &req, GROUP_ROUTE, Some(&g), true, ctx, r).await
}

#[allow(clippy::too_many_arguments)]
pub async fn group_delete<B: ScimBackend>(State(b): St<B>, a: Authed, h: HeaderMap, m: Method, u: Uri, Path((id, g)): P2, RawQuery(q): RawQuery, body: Bytes) -> Response {
    let req = req!(a, h, m, u, q, body);
    let mut ctx = None;
    let r = group_delete_impl(&*b, &req, &id, &g, &mut ctx).await;
    audited(&*b, &req, GROUP_ROUTE, Some(&g), true, ctx, r).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizes_user_bodies() {
        let req = Req {
            authed: Authed::default(),
            headers: HeaderMap::new(),
            method: Method::POST,
            path: String::new(),
            query: None,
            body: Bytes::from_static(br#"{"userName":"a","password":"x","emails":[]}"#),
        };
        assert_eq!(sanitized_body(&req, false).unwrap(), r#"{"userName":"a","emails":[]}"#);
        assert_eq!(sanitized_body(&req, true).unwrap(), r#"{"userName":"a","password":"x","emails":[]}"#);
    }
}
