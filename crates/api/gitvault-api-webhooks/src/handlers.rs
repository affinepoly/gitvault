//! Handlers. Each route handler resolves the scope (repository or
//! organization, with access control), then runs the shared step.
//! Legacy citations are `repository_hooks.rb` (R) and `organization_hooks.rb` (O).

use std::collections::BTreeMap;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, RawQuery, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use serde_json::Value;

use gitvault_api::platform::pagination::{LinkCollection, Paginator, DEFAULT_PER_PAGE, MAX_PER_PAGE};
use gitvault_api::response::json_response;
use gitvault_api::shared::request::{allowed, find_repo, principal, Authed};
use gitvault_api::Backend;
use gitvault_core::auth::{account, AccountFacts, Action, Credential, Principal};
use gitvault_core::error::StorageError;
use gitvault_core::ports::RepoInfo;
use gitvault_orgs::{MemberRole, OrgError, OrgId, OrgStore, Organization, UserId};
use gitvault_webhooks::events::TargetKind;
use gitvault_webhooks::hook::{check_event_names, validate, Changes, Hook, HookName, HookTarget, ValidationContext};

use crate::body::{self, Body};
use crate::serial::{self, Fail, Json, Obj};
use crate::{DeliveryError, DeliveryQuery, DeliveryStore, HookDispatcher, HookStore, StoredHook, WebhooksBackend};

type R<T = Response> = Result<T, Fail>;

async fn run<B: WebhooksBackend>(b: &B, f: impl std::future::Future<Output = R>) -> Response {
    match f.await {
        Ok(r) => r,
        Err(e) => e.render(b.api().config()),
    }
}

fn storage(_: StorageError) -> Fail {
    Fail::status(500)
}

fn empty(status: StatusCode) -> Response {
    status.into_response()
}

fn ok(body: &impl serde::Serialize) -> Response {
    json_response(StatusCode::OK, body)
}

// ------------------------------------------------------------------- scope

enum Scope {
    Repo(RepoInfo),
    /// `editable`: `hooks.editable_by(current_user)` (O:296) keeps the hooks;
    /// otherwise the scope shows none.
    Org { org: Organization, editable: bool },
}

impl Scope {
    fn target(&self) -> HookTarget {
        match self {
            Scope::Repo(r) => HookTarget { kind: TargetKind::Repository, id: r.id.get() },
            Scope::Org { org: o, .. } => HookTarget { kind: TargetKind::Organization, id: o.id.0 },
        }
    }

    /// The internal path of the collection, for `Link` headers.
    fn path(&self) -> String {
        match self {
            Scope::Repo(r) => format!("/repositories/{}/hooks", r.id.get()),
            Scope::Org { org: o, .. } => format!("/organizations/{}/hooks", o.id.0),
        }
    }

    fn hash<B: WebhooksBackend>(&self, b: &B, h: &StoredHook) -> Obj {
        let fwd = &b.settings().webhook_forwarder_url;
        match self {
            Scope::Repo(r) => serial::repo_hook_hash(b.api().config(), fwd, r, h),
            Scope::Org { org: o, .. } => serial::org_hook_hash(b.api().config(), fwd, &o.login, h),
        }
    }

    fn is_repo(&self) -> bool {
        matches!(self, Scope::Repo(_))
    }

    /// Whether the scope shows its hooks at all (see [`Scope::Org`]).
    fn shows_hooks(&self) -> bool {
        !matches!(self, Scope::Org { editable: false, .. })
    }
}

/// A narrowing credential whose user would be allowed: 403 with the
/// credential's message; otherwise the 404 that hides the resource.
fn credential_denied(p: &Principal, user_allowed: impl Fn(u64) -> bool) -> Fail {
    match p {
        Principal::Actor { id, credential: Credential::Grant(g) } if user_allowed(*id) => {
            Fail::new(403, g.0.kind().forbidden_message())
        }
        Principal::Installation { grant, .. } => Fail::new(403, grant.0.kind().forbidden_message()),
        _ => Fail::not_found(),
    }
}

/// The repository hook abilities (`hooks_access.rb`). Each allows
/// `repo_admin` (`roles.rb:833`: `oauth_allows_access?`, so a classic `repo`
/// token, or `public_repo` on a public repository, and admin on the
/// repository) or the ability's hook role: `repo_hook_reader`
/// (`read:repo_hook`), `repo_hook_writer` (`write:repo_hook`) or
/// `repo_hook_admin` (`admin:repo_hook`), `roles.rb:1028-1052`, which are
/// `Action::ReadRepoHooks` / `WriteRepoHooks` / `AdminRepoHooks`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RepoAbility {
    /// `list_repo_hooks`, `read_repo_hook`, `test_repo_hook`.
    Read,
    /// `create_repo_hook`, `update_repo_hook`.
    Write,
    /// `delete_repo_hook`.
    Delete,
}

impl RepoAbility {
    fn hook_action(self) -> Action {
        match self {
            RepoAbility::Read => Action::ReadRepoHooks,
            RepoAbility::Write => Action::WriteRepoHooks,
            RepoAbility::Delete => Action::AdminRepoHooks,
        }
    }
}

/// `find_repo!` then `control_access :*_repo_hook` (R:10,25,...): the
/// `repo_admin` role or the ability's hook role. Anything less is a 404, or
/// a 403 with the credential's message when only the credential is short.
/// `integrations: false` is the deprecated test route (R:55).
async fn repo_scope<B: WebhooksBackend>(
    b: &B,
    authed: &Authed,
    headers: &HeaderMap,
    id: &str,
    ability: RepoAbility,
    integrations: bool,
) -> R<Scope> {
    let api = b.api();
    let p = principal(authed, api.authn(), headers)?;
    let repo = find_repo(api, id).await?;
    if !integrations {
        if let Principal::Installation { grant, .. } = &p {
            return Err(Fail::new(403, grant.0.kind().forbidden_message()));
        }
    }
    let passes = |who: &Principal| {
        let repo_admin = allowed(api, who, Action::ReadRefs, repo.id) && allowed(api, who, Action::AdminRepo, repo.id);
        repo_admin || allowed(api, who, ability.hook_action(), repo.id)
    };
    if passes(&p) {
        return Ok(Scope::Repo(repo));
    }
    Err(credential_denied(&p, |uid| passes(&Principal::actor(uid))))
}

/// `find_org!` then `control_access :*_org_hook` (O:10,...):
/// `org_hook_reader` for the reads (`list_org_hooks`, `read_org_hook`),
/// `org_hook_writer` for the rest (`roles.rb:1054-1068`, scope
/// `admin:org_hook`; `organization_hooks: read` / `write` for fine-grained
/// tokens and installations). People need to own the organization
/// (`can_read/write_org_webhooks?`; custom organization roles are not
/// modelled). Then `hooks.editable_by(current_user)` (O:296): an owner's
/// hooks are editable; an installation's only with `organization_hooks:
/// write`, so a read-only installation sees none.
async fn org_scope<B: WebhooksBackend>(b: &B, authed: &Authed, headers: &HeaderMap, id: &str, write: bool) -> R<Scope> {
    let p = principal(authed, b.api().authn(), headers)?;
    let org_id = body::int_id(id).ok_or_else(Fail::not_found)?;
    let org = match b.orgs().get_org(OrgId(org_id)).await {
        Ok(o) => o,
        Err(OrgError::OrgNotFound(_)) => return Err(Fail::not_found()),
        Err(_) => return Err(Fail::status(500)),
    };
    let facts = AccountFacts { id: org.id.0, is_org: true };
    let scope = if write { &account::WRITE_ORG_HOOKS } else { &account::READ_ORG_HOOKS };
    let editable = match &p {
        Principal::Actor { id, .. } if org.member_role(UserId(*id)) == Some(MemberRole::Owner) => true,
        Principal::Installation { .. } => p.has_account_scope(&account::WRITE_ORG_HOOKS, &facts),
        _ => return Err(Fail::not_found()),
    };
    match p.account_credential(scope, &facts) {
        Ok(()) => Ok(Scope::Org { org, editable }),
        Err(Some(message)) => Err(Fail::new(403, message)),
        Err(None) => Err(Fail::not_found()),
    }
}

/// `find_hook` (R:394, `Hook.hooks_for_target`: only `web` and `cli` hooks
/// on a repository) and `find_hook!` (O:276). A missing hook is a 404.
async fn find_hook<B: WebhooksBackend>(b: &B, scope: &Scope, hook_id: &str) -> R<StoredHook> {
    let id = body::int_id(hook_id).ok_or_else(Fail::not_found)?;
    if !scope.shows_hooks() {
        return Err(Fail::not_found());
    }
    let h = b.hooks().get(scope.target(), id).await.map_err(storage)?.ok_or_else(Fail::not_found)?;
    if scope.is_repo() && !is_repo_listed(&h.hook) {
        return Err(Fail::not_found());
    }
    Ok(h)
}

fn is_repo_listed(h: &Hook) -> bool {
    matches!(h.kind(), Some(HookName::Web | HookName::Cli))
}

// ------------------------------------------------------------- persistence

/// `Hook#config=` (`hook.rb:257`): replaces the config; `insecure_ssl`
/// defaults to `"0"`; blank values are dropped (`hook_config_attribute.rb:77`).
fn assign_config(config: Option<&Value>) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let Some(Value::Object(m)) = config else { return out };
    for (k, v) in m {
        let v = body::config_value(v);
        if !v.trim().is_empty() {
            out.insert(k.clone(), v);
        }
    }
    if !m.contains_key("insecure_ssl") {
        out.insert("insecure_ssl".into(), "0".into());
    }
    out
}

/// What changed between `before` and `after`, as ActiveModel dirty tracking
/// tells legacy validations (`hook.rb:514,787`).
fn changes(before: &Hook, after: &Hook) -> Changes {
    let active_changed = before.active != after.active;
    let events_changed = before.events != after.events;
    let config_changed = before.config != after.config;
    let count = [active_changed, events_changed, config_changed].iter().filter(|c| **c).count();
    Changes {
        is_new: false,
        active_changed,
        events_changed,
        only_disabling: active_changed && before.active && !after.active && count == 1,
        changed_attribute_count: count,
        previous_config_keys: &[],
    }
}

/// Validates (`hook.rb:84-96`, `valid_event_names` at :168) and stores.
/// `before` is the stored hook for an update; unknown config keys it already
/// had are stripped silently (`strip_invalid_existing_config_attributes`,
/// `hook.rb:943`).
async fn save<B: WebhooksBackend>(b: &B, scope: &Scope, mut h: StoredHook, before: Option<&Hook>) -> R<StoredHook> {
    let ch = match before {
        Some(old) => {
            if h.hook.is_webhook() {
                h.hook.config.retain(|k, _| {
                    gitvault_webhooks::hook::VALID_CONFIG_ATTRIBUTE_NAMES.contains(&k.as_str())
                        || !old.config.contains_key(k)
                });
            }
            changes(old, &h.hook)
        }
        None => Changes { is_new: true, ..Changes::default() },
    };
    let siblings: Vec<Hook> = b.hooks().list(scope.target()).await.map_err(storage)?.into_iter().map(|s| s.hook).collect();
    let s = b.settings();
    let ctx = ValidationContext { siblings: &siblings, hook_limit: s.hook_limit, url_policy: s.url_policy, changes: ch };
    let mut errs = validate(&mut h.hook, &ctx);
    if errs.is_empty() {
        if let Err(e) = check_event_names(&h.hook) {
            errs.push(e);
        }
    }
    if !errs.is_empty() {
        return Err(Fail::validation(serial::validation_errors(&errs)));
    }
    let now = b.now();
    h.updated_at = now;
    if before.is_none() {
        h.created_at = now;
        b.hooks().insert(h).await.map_err(storage)
    } else {
        b.hooks().update(h.clone()).await.map_err(storage)?;
        Ok(h)
    }
}

// ------------------------------------------------------------------ steps

/// R:9-21, O:8-16.
async fn list<B: WebhooksBackend>(b: &B, scope: Scope, raw: Option<String>) -> R {
    let mut hooks = b.hooks().list(scope.target()).await.map_err(storage)?;
    if !scope.shows_hooks() {
        hooks.clear();
    }
    if scope.is_repo() {
        hooks.retain(|h| is_repo_listed(&h.hook));
    }
    let q = body::query_pairs(raw.as_deref());
    let get = |k: &str| q.iter().find(|(qk, _)| qk == k).map(|(_, v)| v.as_str());
    let mut pager = Paginator::new(get("page"), get("per_page"));
    pager.collection_size = Some(hooks.len() as u64);
    let page: Vec<Json> = hooks
        .iter()
        .skip(pager.offset() as usize)
        .take(pager.per_page as usize)
        .map(|h| Json::O(scope.hash(b, h)))
        .collect();
    let mut res = ok(&page);
    let mut links = LinkCollection::new(format!("{}{}", b.api().config().api_base, scope.path()), raw.as_deref());
    pager.add_links(&mut links, false);
    if let Some(v) = links.to_header() {
        res.headers_mut().insert(header::LINK, v);
    }
    Ok(res)
}

/// R:24-32, O:18-27.
async fn show<B: WebhooksBackend>(b: &B, scope: Scope, hook_id: &str) -> R {
    let h = find_hook(b, &scope, hook_id).await?;
    Ok(ok(&scope.hash(b, &h)))
}

/// R:35-46, O:155-165.
async fn config_show<B: WebhooksBackend>(b: &B, scope: Scope, hook_id: &str) -> R {
    let h = find_hook(b, &scope, hook_id).await?;
    Ok(ok(&serial::masked_config(&h.hook)))
}

/// R:102-145 (`name` defaults to `web`, only `web` and `cli` accepted) and
/// O:44-85 (`name` taken as given, no schema check).
async fn create<B: WebhooksBackend>(b: &B, scope: Scope, raw: &[u8]) -> R {
    let data = body::parse_object(raw, scope.is_repo())?;
    if scope.is_repo() {
        body::check(&data, body::CREATE, false)?;
    }
    let name = match data.get("name") {
        Some(v) if !v.is_null() => body::value_to_s(v),
        _ if scope.is_repo() => "web".to_owned(),
        _ => String::new(),
    };
    if scope.is_repo() && name != "web" && name != "cli" {
        let err = Obj::default()
            .put("value", name.as_str())
            .put("resource", "Hook")
            .put("field", "name")
            .put("code", "invalid");
        return Err(Fail::validation(vec![err]));
    }
    let mut config = assign_config(data.get("config"));
    if name == "cli" {
        let url = b.settings().webhook_forwarder_url.replace("wss://", "https://").replace("ws://", "http://");
        config.insert("url".into(), format!("{url}/hook"));
    }
    let mut events = body::ruby_array(data.get("events"));
    body::disallow_package_v2(&events)?;
    if events.is_empty() {
        events.push("push".into());
    }
    let hook = Hook {
        id: None,
        target: scope.target(),
        name: name.chars().filter(|c| !c.is_whitespace() && *c != '-').collect::<String>().to_lowercase(),
        active: data.get("active") != Some(&Value::Bool(false)),
        events,
        config,
    };
    let stored = StoredHook { hook, created_at: 0, updated_at: 0, last_status: None, last_status_message: None };
    let saved = save(b, &scope, stored, None).await?;
    // `Hook#instrument_create` pings the new hook (`hook/instrumented.rb:41`).
    b.dispatcher().ping(&saved, ping_payload(b, &scope, &saved)).await;
    Ok(json_response(StatusCode::CREATED, &scope.hash(b, &saved)))
}

/// R:147-187 (`events`, else `add_events`, else `remove_events`) and
/// O:87-117 (`active`, `config`, `events`; no schema check).
async fn update<B: WebhooksBackend>(b: &B, scope: Scope, hook_id: &str, raw: &[u8]) -> R {
    let mut h = find_hook(b, &scope, hook_id).await?;
    let data = body::parse_object(raw, scope.is_repo())?;
    if scope.is_repo() {
        body::check(&data, body::UPDATE, false)?;
    }
    let before = h.hook.clone();
    if let Some(Value::Bool(a)) = data.get("active") {
        h.hook.active = *a;
    }
    match data.get("config") {
        // `attributes["config"].present?` (R:163); the org update assigns any config given.
        Some(Value::Object(m)) if !m.is_empty() || !scope.is_repo() => h.hook.config = assign_config(data.get("config")),
        _ => {}
    }
    let events = body::ruby_array(data.get("events"));
    if !events.is_empty() {
        body::disallow_package_v2(&events)?;
        h.hook.events = events;
    } else if scope.is_repo() {
        let add = body::ruby_array(data.get("add_events"));
        let remove = body::ruby_array(data.get("remove_events"));
        if !add.is_empty() {
            body::disallow_package_v2(&add)?;
            // `add_events`: `self.events |= names` (`hook.rb:196`).
            for e in add {
                if !h.hook.events.contains(&e) {
                    h.hook.events.push(e);
                }
            }
        } else if !remove.is_empty() {
            h.hook.events.retain(|e| !remove.contains(e));
        }
    }
    let saved = save(b, &scope, h, Some(&before)).await?;
    Ok(ok(&scope.hash(b, &saved)))
}

/// `partial_config=` (`hook.rb:282`), R:212-232 and O:119-138: merges the
/// given keys; blank values leave a key as it was.
async fn config_update<B: WebhooksBackend>(b: &B, scope: Scope, hook_id: &str, raw: &[u8]) -> R {
    let mut h = find_hook(b, &scope, hook_id).await?;
    let data = body::parse_object(raw, true)?;
    body::check_config(&data)?;
    let before = h.hook.clone();
    for (k, v) in &data {
        let v = body::config_value(v);
        if !v.trim().is_empty() {
            h.hook.config.insert(k.clone(), v);
        }
    }
    let saved = save(b, &scope, h, Some(&before)).await?;
    Ok(ok(&serial::masked_config(&saved.hook)))
}

/// R:189-210, deprecated PUT: replaces the whole config. Legacy answers with
/// the raw config, secret included; this answers with the masked config.
async fn config_replace<B: WebhooksBackend>(b: &B, scope: Scope, hook_id: &str, raw: &[u8]) -> R {
    let mut h = find_hook(b, &scope, hook_id).await?;
    let data: Body = body::parse_hash(raw)?;
    let before = h.hook.clone();
    h.hook.config = assign_config(Some(&Value::Object(data)));
    let saved = save(b, &scope, h, Some(&before)).await?;
    Ok(ok(&serial::masked_config(&saved.hook)))
}

/// R:235-258, O:140-153 (the delete schema is not enforced; JSON must parse).
async fn delete<B: WebhooksBackend>(b: &B, scope: Scope, hook_id: &str, raw: &[u8]) -> R {
    body::parse(raw)?;
    let h = find_hook(b, &scope, hook_id).await?;
    if b.hooks().delete(scope.target(), h.id()).await.map_err(storage)? {
        Ok(empty(StatusCode::NO_CONTENT))
    } else {
        Err(Fail::not_found())
    }
}

/// `Hook::Payload::PingPayload#to_payload_hash` (`ping_payload.rb`): a zen
/// line, the hook id and the hook as the API shows it, with the
/// repository or organization the event concerns.
fn ping_payload<B: WebhooksBackend>(b: &B, scope: &Scope, h: &StoredHook) -> Value {
    let phrases = gitvault_api_meta::catalog::ZEN_PHRASES;
    let zen = phrases[(b.now().unsigned_abs() as usize + h.id() as usize) % phrases.len()];
    let hook = serde_json::to_value(scope.hash(b, h)).unwrap_or(Value::Null);
    let mut p = serde_json::json!({ "zen": zen, "hook_id": h.id(), "hook": hook });
    match scope {
        Scope::Repo(r) => {
            p["repository"] = serde_json::json!({
                "id": r.id.get(),
                "name": r.name,
                "full_name": format!("{}/{}", r.owner_login, r.name),
                "owner": { "login": r.owner_login },
            });
        }
        Scope::Org { org, .. } => {
            p["organization"] = serde_json::json!({ "login": org.login, "id": org.id.0 });
        }
    }
    p
}

/// `ping` / `test` schemas: `null` or an object with no keys.
fn empty_schema(raw: &[u8]) -> R<()> {
    let data = body::parse_object(raw, true)?;
    body::check(&data, &[], true)
}

/// R:81-99, O:29-42.
async fn ping<B: WebhooksBackend>(b: &B, scope: Scope, hook_id: &str) -> R {
    let h = find_hook(b, &scope, hook_id).await?;
    b.dispatcher().ping(&h, ping_payload(b, &scope, &h)).await;
    Ok(empty(StatusCode::NO_CONTENT))
}

/// R:49-79.
async fn test<B: WebhooksBackend>(b: &B, scope: Scope, hook_id: &str) -> R {
    let h = find_hook(b, &scope, hook_id).await?;
    b.dispatcher().test_push(&h).await;
    Ok(empty(StatusCode::NO_CONTENT))
}

/// Keys of the deliveries query in `params.slice` order (R:276).
const SAFE_PARAMS: [&str; 10] =
    ["cursor", "per_page", "since", "until", "status", "status_code", "events", "is_redelivery", "guid", "repo_id"];

/// `per_page` (R:383): default 30, capped at 100.
fn per_page(v: Option<&str>) -> u64 {
    match v {
        None => DEFAULT_PER_PAGE,
        Some(s) => s.parse::<u64>().unwrap_or(0).min(MAX_PER_PAGE),
    }
}

/// R:261-309, O:167-212.
async fn deliveries<B: WebhooksBackend>(b: &B, scope: Scope, hook_id: &str, raw: Option<String>) -> R {
    let h = find_hook(b, &scope, hook_id).await?;
    let q = body::query_pairs(raw.as_deref());
    body::check_deliveries_query(&q)?;
    let safe: Vec<(&str, &str)> = SAFE_PARAMS
        .iter()
        .filter_map(|k| q.iter().find(|(qk, _)| qk == k).map(|(_, v)| (*k, v.as_str())))
        .collect();
    if !b.settings().deliveries_filtering {
        let bad: Vec<String> = safe
            .iter()
            .filter(|(k, _)| !matches!(*k, "cursor" | "per_page" | "status"))
            .map(|(k, _)| format!("\"{k}\" is not a permitted key."))
            .collect();
        if !bad.is_empty() {
            return Err(Fail::invalid(&[bad.join("\n")]));
        }
    }
    let find = |k: &str| safe.iter().find(|(sk, _)| *sk == k).map(|(_, v)| *v);
    let pp = per_page(find("per_page"));
    let query = DeliveryQuery {
        cursor: find("cursor").map(str::to_owned),
        limit: pp,
        status: find("status").map(str::to_owned),
        filters: safe
            .iter()
            .filter(|(k, _)| !matches!(*k, "cursor" | "per_page" | "status"))
            .map(|(k, v)| (if *k == "is_redelivery" { "redelivery" } else { *k }.to_owned(), (*v).to_owned()))
            .collect(),
    };
    let page = match b.deliveries().list(h.id(), &query).await {
        Ok(p) => p,
        Err(DeliveryError::Rejected { status, message }) if status == 400 || status == 422 => {
            return Err(Fail::new(status, message))
        }
        Err(_) => return Err(Fail::server()),
    };
    let items: Vec<Json> = page.deliveries.iter().map(|d| Json::O(serial::delivery_item(d))).collect();
    let mut res = ok(&items);
    let url = format!("{}{}/{}/deliveries", b.api().config().api_base, scope.path(), h.id());
    if let Some(v) = cursor_links(&url, &q, pp, page.next_cursor.as_deref(), page.prev_cursor.as_deref()) {
        res.headers_mut().insert(header::LINK, v);
    }
    Ok(res)
}

/// `build_cursor_based_links` (`app/api/app/cursor_pagination_dependency.rb:16`):
/// `add_current({cursor:, per_page:})` for next, then prev.
fn cursor_links(url: &str, q: &[(String, String)], pp: u64, next: Option<&str>, prev: Option<&str>) -> Option<HeaderValue> {
    let mut links = Vec::new();
    for (cursor, rel) in [(next, "next"), (prev, "prev")] {
        let Some(c) = cursor else { continue };
        let mut params: Vec<(String, String)> = q.to_vec();
        for (k, v) in [("cursor", c.to_owned()), ("per_page", pp.to_string())] {
            match params.iter_mut().find(|(pk, _)| pk == k) {
                Some(e) => e.1 = v,
                None => params.push((k.to_owned(), v)),
            }
        }
        // Reuse the platform's escaping: one collection per link.
        let qs: Vec<String> = params.iter().map(|(k, v)| format!("{}={}", esc(k), esc(v))).collect();
        let mut lc = LinkCollection::new(url, Some(&qs.join("&")));
        lc.add_current("cursor", c, rel);
        if let Some(h) = lc.to_header() {
            links.push(h.to_str().unwrap_or_default().to_owned());
        }
    }
    if links.is_empty() {
        None
    } else {
        HeaderValue::from_str(&links.join(", ")).ok()
    }
}

fn esc(s: &str) -> String {
    gitvault_api::platform::pagination::cgi_escape(s)
}

/// R:312-338, O:215-241.
async fn delivery<B: WebhooksBackend>(b: &B, scope: Scope, hook_id: &str, delivery_id: &str) -> R {
    let h = find_hook(b, &scope, hook_id).await?;
    let id = body::int_id(delivery_id).ok_or_else(Fail::not_found)?;
    match b.deliveries().get(h.id(), id).await {
        Ok(Some(d)) => Ok(ok(&serial::delivery_full(&d))),
        Ok(None) => Err(Fail::not_found()),
        Err(DeliveryError::Rejected { status, message }) if status == 400 || status == 422 => {
            Err(Fail::new(status, message))
        }
        Err(_) => Err(Fail::server()),
    }
}

/// R:341-371, O:244-270: 202 once the redelivery is queued.
async fn redeliver<B: WebhooksBackend>(b: &B, scope: Scope, hook_id: &str, delivery_id: &str, raw: &[u8]) -> R {
    empty_schema(raw)?;
    let h = find_hook(b, &scope, hook_id).await?;
    let id = body::int_id(delivery_id).ok_or_else(Fail::not_found)?;
    match b.deliveries().get(h.id(), id).await {
        Ok(Some(d)) => {
            b.dispatcher().redeliver(&h, &d).await;
            Ok(empty(StatusCode::ACCEPTED))
        }
        Ok(None) => Err(Fail::not_found()),
        Err(DeliveryError::Rejected { status, message }) if status == 400 || status == 422 => {
            Err(Fail::new(status, message))
        }
        Err(_) => Err(Fail::server()),
    }
}

// ----------------------------------------------------------------- routes

type St<B> = State<Arc<B>>;
type P1 = Path<String>;
type P2 = Path<(String, String)>;
type P3 = Path<(String, String, String)>;

pub async fn repo_list<B: WebhooksBackend>(State(b): St<B>, a: Authed, h: HeaderMap, Path(id): P1, RawQuery(q): RawQuery) -> Response {
    run(&*b, async { list(&*b, repo_scope(&*b, &a, &h, &id, RepoAbility::Read, true).await?, q).await }).await
}
pub async fn repo_create<B: WebhooksBackend>(State(b): St<B>, a: Authed, h: HeaderMap, Path(id): P1, raw: Bytes) -> Response {
    run(&*b, async { create(&*b, repo_scope(&*b, &a, &h, &id, RepoAbility::Write, true).await?, &raw).await }).await
}
pub async fn repo_get<B: WebhooksBackend>(State(b): St<B>, a: Authed, h: HeaderMap, Path((id, hid)): P2) -> Response {
    run(&*b, async { show(&*b, repo_scope(&*b, &a, &h, &id, RepoAbility::Read, true).await?, &hid).await }).await
}
pub async fn repo_update<B: WebhooksBackend>(State(b): St<B>, a: Authed, h: HeaderMap, Path((id, hid)): P2, raw: Bytes) -> Response {
    run(&*b, async { update(&*b, repo_scope(&*b, &a, &h, &id, RepoAbility::Write, true).await?, &hid, &raw).await }).await
}
pub async fn repo_delete<B: WebhooksBackend>(State(b): St<B>, a: Authed, h: HeaderMap, Path((id, hid)): P2, raw: Bytes) -> Response {
    run(&*b, async { delete(&*b, repo_scope(&*b, &a, &h, &id, RepoAbility::Delete, true).await?, &hid, &raw).await }).await
}
pub async fn repo_config_get<B: WebhooksBackend>(State(b): St<B>, a: Authed, h: HeaderMap, Path((id, hid)): P2) -> Response {
    run(&*b, async { config_show(&*b, repo_scope(&*b, &a, &h, &id, RepoAbility::Read, true).await?, &hid).await }).await
}
pub async fn repo_config_update<B: WebhooksBackend>(State(b): St<B>, a: Authed, h: HeaderMap, Path((id, hid)): P2, raw: Bytes) -> Response {
    run(&*b, async { config_update(&*b, repo_scope(&*b, &a, &h, &id, RepoAbility::Write, true).await?, &hid, &raw).await }).await
}
pub async fn repo_config_replace<B: WebhooksBackend>(State(b): St<B>, a: Authed, h: HeaderMap, Path((id, hid)): P2, raw: Bytes) -> Response {
    run(&*b, async { config_replace(&*b, repo_scope(&*b, &a, &h, &id, RepoAbility::Write, true).await?, &hid, &raw).await }).await
}
pub async fn repo_test_deprecated<B: WebhooksBackend>(State(b): St<B>, a: Authed, h: HeaderMap, Path((id, hid)): P2) -> Response {
    run(&*b, async { test(&*b, repo_scope(&*b, &a, &h, &id, RepoAbility::Read, false).await?, &hid).await }).await
}
/// R:66 validates the body before access control.
pub async fn repo_test<B: WebhooksBackend>(State(b): St<B>, a: Authed, h: HeaderMap, Path((id, hid)): P2, raw: Bytes) -> Response {
    run(&*b, async {
        empty_schema(&raw)?;
        test(&*b, repo_scope(&*b, &a, &h, &id, RepoAbility::Read, true).await?, &hid).await
    })
    .await
}
/// R:83 validates the body before access control.
pub async fn repo_ping<B: WebhooksBackend>(State(b): St<B>, a: Authed, h: HeaderMap, Path((id, hid)): P2, raw: Bytes) -> Response {
    run(&*b, async {
        empty_schema(&raw)?;
        ping(&*b, repo_scope(&*b, &a, &h, &id, RepoAbility::Read, true).await?, &hid).await
    })
    .await
}
pub async fn repo_deliveries<B: WebhooksBackend>(State(b): St<B>, a: Authed, h: HeaderMap, Path((id, hid)): P2, RawQuery(q): RawQuery) -> Response {
    run(&*b, async { deliveries(&*b, repo_scope(&*b, &a, &h, &id, RepoAbility::Read, true).await?, &hid, q).await }).await
}
/// R:318 checks the query after access control and before the hook lookup.
pub async fn repo_delivery<B: WebhooksBackend>(State(b): St<B>, a: Authed, h: HeaderMap, Path((id, hid, did)): P3, RawQuery(q): RawQuery) -> Response {
    run(&*b, async {
        let scope = repo_scope(&*b, &a, &h, &id, RepoAbility::Read, true).await?;
        body::check_delivery_query(&body::query_pairs(q.as_deref()))?;
        delivery(&*b, scope, &hid, &did).await
    })
    .await
}
pub async fn repo_redeliver<B: WebhooksBackend>(State(b): St<B>, a: Authed, h: HeaderMap, Path((id, hid, did)): P3, raw: Bytes) -> Response {
    run(&*b, async { redeliver(&*b, repo_scope(&*b, &a, &h, &id, RepoAbility::Write, true).await?, &hid, &did, &raw).await }).await
}

pub async fn org_list<B: WebhooksBackend>(State(b): St<B>, a: Authed, h: HeaderMap, Path(id): P1, RawQuery(q): RawQuery) -> Response {
    run(&*b, async { list(&*b, org_scope(&*b, &a, &h, &id, false).await?, q).await }).await
}
pub async fn org_create<B: WebhooksBackend>(State(b): St<B>, a: Authed, h: HeaderMap, Path(id): P1, raw: Bytes) -> Response {
    run(&*b, async { create(&*b, org_scope(&*b, &a, &h, &id, true).await?, &raw).await }).await
}
pub async fn org_get<B: WebhooksBackend>(State(b): St<B>, a: Authed, h: HeaderMap, Path((id, hid)): P2) -> Response {
    run(&*b, async { show(&*b, org_scope(&*b, &a, &h, &id, false).await?, &hid).await }).await
}
pub async fn org_update<B: WebhooksBackend>(State(b): St<B>, a: Authed, h: HeaderMap, Path((id, hid)): P2, raw: Bytes) -> Response {
    run(&*b, async { update(&*b, org_scope(&*b, &a, &h, &id, true).await?, &hid, &raw).await }).await
}
pub async fn org_delete<B: WebhooksBackend>(State(b): St<B>, a: Authed, h: HeaderMap, Path((id, hid)): P2, raw: Bytes) -> Response {
    run(&*b, async { delete(&*b, org_scope(&*b, &a, &h, &id, true).await?, &hid, &raw).await }).await
}
pub async fn org_config_get<B: WebhooksBackend>(State(b): St<B>, a: Authed, h: HeaderMap, Path((id, hid)): P2) -> Response {
    run(&*b, async { config_show(&*b, org_scope(&*b, &a, &h, &id, false).await?, &hid).await }).await
}
pub async fn org_config_update<B: WebhooksBackend>(State(b): St<B>, a: Authed, h: HeaderMap, Path((id, hid)): P2, raw: Bytes) -> Response {
    run(&*b, async { config_update(&*b, org_scope(&*b, &a, &h, &id, true).await?, &hid, &raw).await }).await
}
/// O:30 validates the body before access control.
pub async fn org_ping<B: WebhooksBackend>(State(b): St<B>, a: Authed, h: HeaderMap, Path((id, hid)): P2, raw: Bytes) -> Response {
    run(&*b, async {
        empty_schema(&raw)?;
        ping(&*b, org_scope(&*b, &a, &h, &id, true).await?, &hid).await
    })
    .await
}
pub async fn org_deliveries<B: WebhooksBackend>(State(b): St<B>, a: Authed, h: HeaderMap, Path((id, hid)): P2, RawQuery(q): RawQuery) -> Response {
    run(&*b, async { deliveries(&*b, org_scope(&*b, &a, &h, &id, false).await?, &hid, q).await }).await
}
/// O:216 checks the query before anything else.
pub async fn org_delivery<B: WebhooksBackend>(State(b): St<B>, a: Authed, h: HeaderMap, Path((id, hid, did)): P3, RawQuery(q): RawQuery) -> Response {
    run(&*b, async {
        body::check_delivery_query(&body::query_pairs(q.as_deref()))?;
        delivery(&*b, org_scope(&*b, &a, &h, &id, false).await?, &hid, &did).await
    })
    .await
}
pub async fn org_redeliver<B: WebhooksBackend>(State(b): St<B>, a: Authed, h: HeaderMap, Path((id, hid, did)): P3, raw: Bytes) -> Response {
    run(&*b, async { redeliver(&*b, org_scope(&*b, &a, &h, &id, true).await?, &hid, &did, &raw).await }).await
}
