//! Handlers. Citations: `app/api/audit_log/organization.rb` (O),
//! `enterprise.rb` (E), `helpers.rb` (H).

use std::sync::Arc;

use axum::extract::{Path, RawQuery, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::Response;
use serde::ser::{Serialize, SerializeMap, Serializer};
use serde_json::Value;

use gitvault_api::platform::pagination::{cgi_escape, Paginator};
use gitvault_api::response::{json_response, ApiError};
use gitvault_api::shared::request::{principal, Authed};
use gitvault_api::Backend;
use gitvault_audit::catalog::{self, LogKind};
use gitvault_audit::phrase::{compile, QueryOptions};
use gitvault_audit::redact::{api_document, ViewPolicy};
use gitvault_audit::search::{AuditSearch, Include, Order, SearchError, SearchRequest, Target};
use gitvault_core::auth::{Credential, Principal};
use gitvault_orgs::{BusinessId, BusinessRole, MemberRole, OrgError, OrgId, OrgStore, UserId};

use crate::AuditBackend;

/// `deliver_error!(400, message: "The supplied query is invalid")` (O:30-31, E:28-29).
const INVALID_QUERY: &str = "The supplied query is invalid";
/// `deliver_error!(429, ...)` (O:32-33, E:30-31).
const RATE_LIMITED: &str = "You can't perform that action at this time. Please try again later.";
/// `forbid: true` default message (`app/platform/authorization.rb:1897`).
const FORBID_MESSAGE: &str = "Must have admin rights to Repository.";

type R<T = Response> = Result<T, ApiError>;

/// Decoded query parameters; a repeated key keeps its last value (Rack).
struct Params(Vec<(String, String)>);

impl Params {
    fn parse(raw: Option<&str>) -> Self {
        let mut out: Vec<(String, String)> = Vec::new();
        for pair in raw.unwrap_or("").split('&').filter(|s| !s.is_empty()) {
            let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
            let (k, v) = (form_decode(k), form_decode(v));
            match out.iter_mut().find(|(ek, _)| *ek == k) {
                Some(e) => e.1 = v,
                None => out.push((k, v)),
            }
        }
        Params(out)
    }

    fn get(&self, k: &str) -> Option<&str> {
        self.0.iter().find(|(ek, _)| ek == k).map(|(_, v)| v.as_str())
    }

    /// Rails `present?`: blank strings are absent.
    fn present(&self, k: &str) -> Option<&str> {
        self.get(k).filter(|v| !v.trim().is_empty())
    }
}

fn form_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < b.len() => match ((b[i + 1] as char).to_digit(16), (b[i + 2] as char).to_digit(16)) {
                (Some(h), Some(l)) => {
                    out.push((h * 16 + l) as u8);
                    i += 2;
                }
                _ => out.push(b'%'),
            },
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// A JSON object in a fixed key order.
struct Ordered(Vec<(String, Value)>);

impl Serialize for Ordered {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut m = s.serialize_map(Some(self.0.len()))?;
        for (k, v) in &self.0 {
            m.serialize_entry(k, v)?;
        }
        m.end()
    }
}

/// The `forbid: true` denial: a narrowing credential whose user would be
/// allowed gets the credential's message, everyone else the default forbid
/// message (`deliver_authorization_error!`, authorization.rb:423-433).
fn denied(p: &Principal, user_allowed: impl Fn(u64) -> bool) -> ApiError {
    match p {
        Principal::Actor { id, credential: Credential::Grant(g) } if user_allowed(*id) => {
            ApiError::new(403, g.0.kind().forbidden_message())
        }
        Principal::Installation { grant, .. } => ApiError::new(403, grant.0.kind().forbidden_message()),
        _ => ApiError::new(403, FORBID_MESSAGE),
    }
}

/// Owner-only access with credential narrowing.
fn authorize<B: AuditBackend>(b: &B, p: &Principal, target: Target, owner: impl Fn(u64) -> bool) -> R<()> {
    let ok = match p {
        Principal::Actor { id, credential: Credential::Full } => owner(*id),
        Principal::Actor { id, credential: Credential::Grant(_) } => owner(*id) && b.credential_reads_audit_log(p, target),
        Principal::Installation { .. } => b.credential_reads_audit_log(p, target),
        Principal::Anonymous => false,
    };
    if ok {
        Ok(())
    } else {
        Err(denied(p, owner))
    }
}

fn int_id(s: &str) -> Option<u64> {
    s.parse::<u64>().ok().filter(|n| *n > 0)
}

/// GET /organizations/{id}/audit-log (O:8-35).
pub async fn org_audit_log<B: AuditBackend>(
    State(b): State<Arc<B>>,
    authed: Authed,
    headers: HeaderMap,
    Path(id): Path<String>,
    RawQuery(raw): RawQuery,
) -> Response {
    let res = async {
        let p = principal(&authed, b.api().authn(), &headers)?;
        // find_org! (O:10).
        let org_id = int_id(&id).ok_or_else(ApiError::not_found)?;
        let org = match b.orgs().get_org(OrgId(org_id)).await {
            Ok(o) => o,
            Err(OrgError::OrgNotFound(_)) => return Err(ApiError::not_found()),
            Err(_) => return Err(ApiError::status(500)),
        };
        // `deliver_error! 404 unless org_api_enabled?` (O:12, :62-64).
        if !b.settings().server() && !b.org_audit_api_enabled(&org) {
            return Err(ApiError::not_found());
        }
        let target = Target::Organization(org.id.0);
        // control_access :read_org_audit_log_via_api, forbid: true (O:16-21):
        // organization owners (`org_admin`, `org_audit_log_reader`).
        authorize(&*b, &p, target, |uid| org.member_role(UserId(uid)) == Some(MemberRole::Owner))?;
        let path = format!("/organizations/{}/audit-log", org.id.0);
        run_query(&*b, target, LogKind::Organization, &path, raw.as_deref()).await
    }
    .await;
    res.unwrap_or_else(|e| e.render(b.api().config()))
}

/// GET /enterprises/{id}/audit-log (E:8-33).
pub async fn enterprise_audit_log<B: AuditBackend>(
    State(b): State<Arc<B>>,
    authed: Authed,
    headers: HeaderMap,
    Path(id): Path<String>,
    RawQuery(raw): RawQuery,
) -> Response {
    let res = async {
        let p = principal(&authed, b.api().authn(), &headers)?;
        // find_enterprise! (E:10).
        let business_id = int_id(&id).ok_or_else(ApiError::not_found)?;
        let business = match b.orgs().get_business(BusinessId(business_id)).await {
            Ok(x) => x,
            Err(OrgError::BusinessNotFound(_)) => return Err(ApiError::not_found()),
            Err(_) => return Err(ApiError::status(500)),
        };
        let target = Target::Business(business.id.0);
        // control_access :standard_authorization, permission:
        // :read_enterprise_audit_logs, forbid: true (E:12-18): enterprise owners.
        authorize(&*b, &p, target, |uid| business.role_of(UserId(uid)) == BusinessRole::Owner)?;
        let log = if b.settings().server() { LogKind::BusinessServer } else { LogKind::BusinessCloud };
        let path = format!("/enterprises/{}/audit-log", business.id.0);
        run_query(&*b, target, log, &path, raw.as_deref()).await
    }
    .await;
    res.unwrap_or_else(|e| e.render(b.api().config()))
}

/// `build_and_execute_query` / `_git_query` / `_all_query` (H:10-56) and
/// `deliver_query_results` (H:74-83).
async fn run_query<B: AuditBackend>(b: &B, target: Target, log: LogKind, path: &str, raw: Option<&str>) -> R {
    let params = Params::parse(raw);
    let include = Include::parse(params.get("include"));
    let settings = b.settings();
    let enabled = match include {
        Include::Web => settings.audit_api_enabled(),
        Include::Git | Include::All => settings.audit_rest_api_enabled(),
    };
    if !enabled {
        return Err(ApiError::not_found());
    }
    let now = b.now();
    let disclosure = b.ip_disclosure_enabled(target);
    let allowlist = catalog::allowlist(log);
    let query = compile(
        params.present("phrase"),
        &QueryOptions {
            now,
            allowlist: &allowlist,
            denylist: &[],
            // `can_query_by_ip?` (audit_log_query.rb:229-231, 258-263): an
            // enterprise with IP disclosure; never an organization.
            can_query_by_ip: matches!(target, Target::Business(_)) && disclosure,
        },
    )
    .map_err(|_| ApiError::new(400, INVALID_QUERY))?;
    let per_page = Paginator::new(params.get("page"), params.get("per_page")).per_page as usize;
    let req = SearchRequest {
        target,
        log,
        include,
        query,
        after: params.get("after").map(str::to_owned),
        before: params.get("before").map(str::to_owned),
        order: Order::parse(params.get("order"), params.get("sort"), params.get("sort_dir")),
        per_page,
        // `limit_history: !single_business_environment?` is passed only by
        // the organization web query (H:120; git_query_params has none).
        limit_history: matches!(target, Target::Organization(_)) && include == Include::Web && !settings.server(),
        now,
    };
    let page = b.log().search(&req).await.map_err(|e| match e {
        SearchError::InvalidQuery => ApiError::new(400, INVALID_QUERY),
        SearchError::RateLimited => ApiError::new(429, RATE_LIMITED),
        SearchError::Unavailable => ApiError::status(500),
    })?;
    let body: Vec<Ordered> = page
        .entries
        .iter()
        .filter_map(|e| {
            let policy = ViewPolicy {
                deployment: settings.deployment,
                can_show_ip: settings.server() || disclosure,
                emu: e.business.as_ref().is_some_and(|x| b.emu_business(BusinessId(x.id))),
            };
            api_document(e, &policy).map(Ordered)
        })
        .collect();
    let mut res = json_response(StatusCode::OK, &body);
    // setup_paging (H:182-191).
    let url = format!("{}{}", b.api().config().api_base, path);
    let mut links: Vec<String> = Vec::new();
    if let Some(c) = &page.after_cursor {
        links.push(link(&url, &params, &[("after", c), ("before", "")], "next"));
    }
    if let Some(c) = &page.before_cursor {
        links.push(link(&url, &params, &[("before", ""), ("after", "")], "first"));
        links.push(link(&url, &params, &[("after", ""), ("before", c)], "prev"));
    }
    if !links.is_empty() {
        if let Ok(v) = HeaderValue::from_str(&links.join(", ")) {
            res.headers_mut().insert(header::LINK, v);
        }
    }
    // `@meta["x-auditlog-query-cost"]` (delivery_dependency.rb:134-136).
    if let Some(cost) = page.cost {
        res.headers_mut().insert("x-auditlog-query-cost", HeaderValue::from(cost));
    }
    Ok(res)
}

/// `@links.add_current(hash, rel:)` (`PiLinkCollection`): the request's
/// parameters in order, with `hash` merged in (new keys appended).
fn link(url: &str, params: &Params, set: &[(&str, &str)], rel: &str) -> String {
    let mut ps: Vec<(String, String)> = params.0.clone();
    for (k, v) in set {
        match ps.iter_mut().find(|(ek, _)| ek == k) {
            Some(e) => e.1 = (*v).to_owned(),
            None => ps.push(((*k).to_owned(), (*v).to_owned())),
        }
    }
    let q: Vec<String> = ps.iter().map(|(k, v)| format!("{}={}", cgi_escape(k), cgi_escape(v))).collect();
    format!("<{url}?{}>; rel=\"{rel}\"", q.join("&"))
}
