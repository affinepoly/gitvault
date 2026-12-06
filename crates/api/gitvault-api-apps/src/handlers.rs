//! Request handlers. Each cites its legacy route.

use std::collections::HashMap;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, RawQuery, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde_json::Value;

use gitvault_api::auth::AcceptedScopes;
use gitvault_api::platform::pagination::{LinkCollection, Paginator};
use gitvault_api::response::ApiError;
use gitvault_api::shared::request::Authed;
use gitvault_apps::installation::Suspender;
use gitvault_apps::ports::AppStore;
use gitvault_apps::service::TokenRequestBody;
use gitvault_apps::ports::RepositoryDirectory;
use gitvault_apps::{AccountKind, Installation, InstallationId, Integration, IntegrationId, RepositorySelection, Visibility};
use gitvault_core::RepoId;

use crate::body::{installation_hash, integration_hash, permissions_json, store_err};
use crate::caller::{caller, Caller, UserAuth};
use crate::json::{Obj, J};
use crate::jwt_auth::{jwt_error, AppJwt};
use crate::{AppsBackend, AppsDirectory};

type R = Result<Response, ApiError>;

fn finish<B: AppsBackend>(b: &B, r: R) -> Response {
    r.unwrap_or_else(|e| e.render(&b.config().api))
}

fn ok(j: J) -> R {
    Ok(j.into_response(StatusCode::OK))
}

fn no_content() -> R {
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// Rack query parameters, last value wins.
fn query(raw: &Option<String>) -> HashMap<String, String> {
    let mut m = HashMap::new();
    for pair in raw.as_deref().unwrap_or("").split('&').filter(|s| !s.is_empty()) {
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        m.insert(k.to_owned(), v.replace('+', " "));
    }
    m
}

/// `paginate_rel` over a loaded list and `set_pagination_headers`
/// (app/api/app.rb:1186-1213, pagination_dependency.rb).
fn paginate<B: AppsBackend, T>(b: &B, path: &str, raw_q: &Option<String>, items: Vec<T>) -> (Vec<T>, Option<axum::http::HeaderValue>) {
    let q = query(raw_q);
    let mut p = Paginator::new(q.get("page").map(String::as_str), q.get("per_page").map(String::as_str));
    p.collection_size = Some(items.len() as u64);
    let page: Vec<T> = items.into_iter().skip(p.offset() as usize).take(p.per_page as usize).collect();
    let mut links = LinkCollection::new(format!("{}{}", b.config().api.api_base, path), raw_q.as_deref());
    p.add_links(&mut links, false);
    (page, links.to_header())
}

fn with_link(mut res: Response, link: Option<axum::http::HeaderValue>) -> Response {
    if let Some(l) = link {
        res.headers_mut().insert(header::LINK, l);
    }
    res
}

/// `current_integration.installations.find_by_id(params[:installation_id])`
/// then `record_or_404` (integrations.rb:695-701).
async fn find_installation<B: AppsBackend>(b: &B, app: &Integration, id: &str) -> Result<Installation, ApiError> {
    let Ok(id) = id.parse::<u64>() else { return Err(ApiError::not_found()) };
    b.service()
        .apps
        .get_installation(InstallationId(id))
        .await
        .map_err(store_err)?
        .filter(|i| i.integration_id == app.id)
        .ok_or_else(ApiError::not_found)
}

// ------------------------------------------------------------- JWT routes

/// `GET /app` (integrations.rb:59-65): the app itself, with
/// `installations_count`.
pub async fn get_app<B: AppsBackend>(State(b): State<Arc<B>>, AppJwt(app): AppJwt) -> Response {
    let r = async { ok(integration_hash(&*b, &app, true).await?) }.await;
    finish(&*b, r)
}

/// `GET /app/installations` (integrations.rb:67-82): `outdated` and
/// `since` filters (`filter`, :687-693), newest first (`most_recent`,
/// integration_installation.rb:114), paginated.
pub async fn list_installations<B: AppsBackend>(
    State(b): State<Arc<B>>,
    AppJwt(app): AppJwt,
    RawQuery(raw_q): RawQuery,
) -> Response {
    let r = async {
        let q = query(&raw_q);
        let since = match q.get("since").filter(|s| !s.trim().is_empty()) {
            None => None,
            Some(s) => Some(parse_time(s).ok_or_else(|| {
                let mut e = ApiError::validation("The since parameter needs to be in ISO 8601 format: YYYY-MM-DDTHH:MM:SSZ");
                e.documentation_path = Some("/v3/#schema");
                e
            })?),
        };
        let outdated = q.get("outdated").is_some_and(|s| !s.trim().is_empty());
        let dir = b.directory();
        let mut all = Vec::new();
        for i in dir.installations_of(app.id).map_err(store_err)? {
            if outdated && !i.outdated(app.latest_version) {
                continue;
            }
            if let Some(t) = since {
                // `since`: created_at >= time (integration_installation.rb:116).
                if dir.installation_times(i.id).map_err(store_err)?.0 < t {
                    continue;
                }
            }
            all.push(i);
        }
        all.sort_by_key(|i| std::cmp::Reverse(i.id));
        let (page, link) = paginate(&*b, "/app/installations", &raw_q, all);
        let items = page.iter().map(|i| installation_hash(&*b, &app, i)).collect::<Result<Vec<_>, _>>()?;
        Ok(with_link(J::A(items).into_response(StatusCode::OK), link))
    }
    .await;
    finish(&*b, r)
}

/// `Time.parse` for the ISO 8601 forms the docs name: `YYYY-MM-DD`,
/// `YYYY-MM-DDTHH:MM:SS` with `Z` or no zone (UTC), or `+HH:MM`.
pub fn parse_time(s: &str) -> Option<i64> {
    let s = s.trim();
    let num = |a: &str| a.parse::<i64>().ok();
    let (date, rest) = s.split_at(s.len().min(10));
    let d: Vec<&str> = date.split('-').collect();
    if d.len() != 3 || d[0].len() != 4 {
        return None;
    }
    let (y, m, dd) = (num(d[0])?, num(d[1])?, num(d[2])?);
    if !(1..=12).contains(&m) || !(1..=31).contains(&dd) {
        return None;
    }
    let mut secs = days_from_civil(y, m, dd) * 86_400;
    if rest.is_empty() {
        return Some(secs);
    }
    let rest = rest.strip_prefix(['T', ' '])?;
    if rest.len() < 8 {
        return None;
    }
    let (time, zone) = rest.split_at(8);
    let t: Vec<&str> = time.split(':').collect();
    if t.len() != 3 {
        return None;
    }
    let (h, mi, se) = (num(t[0])?, num(t[1])?, num(t[2])?);
    if h > 23 || mi > 59 || se > 60 {
        return None;
    }
    secs += h * 3600 + mi * 60 + se;
    match zone {
        "" | "Z" => Some(secs),
        z if z.len() == 6 && (z.starts_with('+') || z.starts_with('-')) && &z[3..4] == ":" => {
            let off = num(&z[1..3])? * 3600 + num(&z[4..6])? * 60;
            Some(if z.starts_with('+') { secs - off } else { secs + off })
        }
        _ => None,
    }
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// `GET /app/installations/:installation_id` (integrations.rb:109-116).
pub async fn get_installation<B: AppsBackend>(
    State(b): State<Arc<B>>,
    AppJwt(app): AppJwt,
    Path(id): Path<String>,
) -> Response {
    let r = async {
        let i = find_installation(&*b, &app, &id).await?;
        ok(installation_hash(&*b, &app, &i)?)
    }
    .await;
    finish(&*b, r)
}

/// `DELETE /app/installations/:installation_id` (integrations.rb:118-130):
/// 204 (the 202 changeset is not active).
pub async fn delete_installation<B: AppsBackend>(
    State(b): State<Arc<B>>,
    AppJwt(app): AppJwt,
    Path(id): Path<String>,
) -> Response {
    let r = async {
        let i = find_installation(&*b, &app, &id).await?;
        b.directory().delete_installation(i.id).map_err(store_err)?;
        no_content()
    }
    .await;
    finish(&*b, r)
}

/// `PUT /app/installations/:installation_id/suspended`
/// (integrations.rb:132-141): `suspend!` without a user is the integrator
/// suspension (integration_installation.rb:852-877).
pub async fn suspend<B: AppsBackend>(State(b): State<Arc<B>>, AppJwt(app): AppJwt, Path(id): Path<String>) -> Response {
    let r = async {
        let mut i = find_installation(&*b, &app, &id).await?;
        i.suspend(Suspender::Integrator, b.now());
        b.service().apps.save_installation(&i).await.map_err(store_err)?;
        no_content()
    }
    .await;
    finish(&*b, r)
}

/// `DELETE /app/installations/:installation_id/suspended`
/// (integrations.rb:143-152): clears only the integrator suspension
/// (integration_installation.rb:880-892).
pub async fn unsuspend<B: AppsBackend>(State(b): State<Arc<B>>, AppJwt(app): AppJwt, Path(id): Path<String>) -> Response {
    let r = async {
        let mut i = find_installation(&*b, &app, &id).await?;
        i.unsuspend(Suspender::Integrator);
        b.service().apps.save_installation(&i).await.map_err(store_err)?;
        no_content()
    }
    .await;
    finish(&*b, r)
}

const INVALID_PERMISSIONS_FORMAT_MSG: &str = "Invalid permissions format";
const INVALID_PERMISSIONS_ACTIONS_MSG: &str =
    "There is at least one permission action that is not supported. It should be one of: \"read\", \"write\" or \"admin\".";
const TOKEN_DOC: &str = "/rest/reference/apps#create-an-installation-access-token-for-an-app";

/// ActiveSupport `present?`.
fn present(v: &Value) -> bool {
    match v {
        Value::Null | Value::Bool(false) => false,
        Value::String(s) => !s.trim().is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
        _ => true,
    }
}

/// Ruby `to_s` of a JSON value, for `action.to_s`.
fn ruby_to_s(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// Ruby `to_i` of a JSON value (`repository_ids.flatten.map(&:to_i)`).
fn ruby_to_i(v: &Value) -> u64 {
    match v {
        Value::Number(n) => n.as_u64().or_else(|| n.as_f64().filter(|f| *f >= 0.0).map(|f| f as u64)).unwrap_or(0),
        Value::String(s) => {
            let s = s.trim_start();
            let digits: String = s.chars().take_while(char::is_ascii_digit).collect();
            digits.parse().unwrap_or(0)
        }
        _ => 0,
    }
}

fn flatten_ids(v: &Value, out: &mut Vec<u64>) {
    match v {
        Value::Array(a) => a.iter().for_each(|x| flatten_ids(x, out)),
        other => out.push(ruby_to_i(other)),
    }
}

/// The request body of the token endpoint, with
/// `validate_access_token_request_payload!` (integrations.rb:976-988) and
/// the loose `fetch_repository_ids` reading (:134-164). The second value
/// is `scoped_token_repository_param?` (:189-191).
fn token_request(body: &Bytes) -> Result<(TokenRequestBody, bool), ApiError> {
    let data: Value = if body.iter().all(u8::is_ascii_whitespace) {
        Value::Object(Default::default())
    } else {
        serde_json::from_slice(body).map_err(|_| ApiError::new(400, "Problems parsing JSON"))?
    };
    let empty = serde_json::Map::new();
    let data = data.as_object().unwrap_or(&empty);
    let mut req = TokenRequestBody::default();
    match data.get("permissions") {
        Some(p) if present(p) => {
            let Value::Object(m) = p else { return Err(ApiError::validation(INVALID_PERMISSIONS_FORMAT_MSG)) };
            let mut pairs = Vec::new();
            for (k, v) in m {
                let action = ruby_to_s(v);
                if !matches!(action.as_str(), "read" | "write" | "admin") {
                    return Err(ApiError::validation(INVALID_PERMISSIONS_ACTIONS_MSG));
                }
                pairs.push((k.clone(), action));
            }
            req.permissions = Some(pairs);
        }
        Some(Value::Object(_)) => req.permissions = Some(Vec::new()),
        _ => {}
    }
    if let Some(ids @ Value::Array(_)) = data.get("repository_ids") {
        flatten_ids(ids, &mut req.repository_ids);
    }
    if let Some(Value::Array(names)) = data.get("repositories") {
        // A non-string name is never found (`name.is_a?(String) && ...`).
        req.repositories = names.iter().map(|n| n.as_str().unwrap_or("\0").to_owned()).collect();
    }
    let repo_param = data.get("repositories").is_some_and(|v| !v.is_null() && v != &Value::Bool(false))
        || data.get("repository_ids").is_some_and(|v| !v.is_null() && v != &Value::Bool(false));
    Ok((req, repo_param))
}

/// `POST /app/installations/:installation_id/access_tokens`
/// (integrations.rb:161-275). Body: `authentication_token_hash`
/// (integrations_dependency.rb:12-44). The token appears only here.
pub async fn create_token<B: AppsBackend>(
    State(b): State<Arc<B>>,
    AppJwt(app): AppJwt,
    Path(id): Path<String>,
    body: Bytes,
) -> Response {
    let r = async {
        let (req, repo_param) = token_request(&body)?;
        let Ok(id) = id.parse::<u64>() else { return Err(ApiError::not_found()) };
        let (plain, record) = b
            .service()
            .create_installation_token(&app, InstallationId(id), &req, b.now())
            .await
            .map_err(|e| match e {
                gitvault_apps::TokenError::Storage(_) | gitvault_apps::TokenError::Unauthenticated(_) => jwt_error(&e),
                other => ApiError::new(other.status(), other.message()),
            })?;
        let grant = &record.grant;
        let mut h = Obj::new();
        h.set("token", plain)
            .set("expires_at", gitvault_api::shared::time::xmlschema(record.expires_at))
            .set("permissions", permissions_json(&grant.permissions))
            .set("repository_selection", match grant.repositories {
                RepositorySelection::All => "all",
                RepositorySelection::Selected(_) => "selected",
            });
        if grant.scoped && repo_param {
            let ids: Vec<RepoId> = match &grant.repositories {
                RepositorySelection::Selected(ids) => ids.iter().copied().collect(),
                RepositorySelection::All => b.directory().target_repository_ids(grant.target).map_err(store_err)?,
            };
            let mut repos = Vec::new();
            for rid in ids {
                if let Some(j) = b.directory().repository_json(rid, None, false).map_err(store_err)? {
                    repos.push(J::Raw(j));
                }
            }
            if !repos.is_empty() {
                h.set("repositories", J::A(repos));
            }
        }
        Ok(J::O(h).into_response(StatusCode::CREATED))
    }
    .await;
    finish(
        &*b,
        r.map_err(|mut e| {
            e.documentation_path.get_or_insert(TOKEN_DOC);
            e
        }),
    )
}

async fn installation_on<B: AppsBackend>(
    b: &B,
    app: &Integration,
    pred: impl Fn(&Installation) -> bool,
) -> R {
    let i = b
        .directory()
        .installations_of(app.id)
        .map_err(store_err)?
        .into_iter()
        .find(|i| pred(i))
        .ok_or_else(ApiError::not_found)?;
    ok(installation_hash(b, app, &i)?)
}

/// `GET /repositories/:repository_id/installation` (public
/// `/repos/:owner/:repo/installation`, integrations.rb:402-416):
/// `IntegrationInstallations::Public.on_repository`.
pub async fn repo_installation<B: AppsBackend>(
    State(b): State<Arc<B>>,
    AppJwt(app): AppJwt,
    Path(repo): Path<String>,
) -> Response {
    let r = async {
        let id = repo.parse::<u64>().ok().and_then(RepoId::new).ok_or_else(ApiError::not_found)?;
        let repo = b.service().repos.get_repo(id).await.map_err(store_err)?.ok_or_else(ApiError::not_found)?;
        installation_on(&*b, &app, |i| i.covers_repository(repo.id, repo.owner)).await
    }
    .await;
    finish(&*b, r)
}

/// `GET /organizations/:organization_id/installation` (public
/// `/orgs/:org/installation`, integrations.rb:379-400).
pub async fn org_installation<B: AppsBackend>(
    State(b): State<Arc<B>>,
    AppJwt(app): AppJwt,
    Path(org): Path<String>,
) -> Response {
    let r = async {
        let org = b
            .directory()
            .account_by_id(path_id(&org)?)
            .map_err(store_err)?
            .filter(|a| a.kind == AccountKind::Organization)
            .ok_or_else(ApiError::not_found)?;
        installation_on(&*b, &app, |i| i.target == org).await
    }
    .await;
    finish(&*b, r)
}

/// `GET /user/:user_id/installation` (public `/users/:user/installation`,
/// integrations.rb:418-429). `find_user!` also finds organizations.
pub async fn user_installation<B: AppsBackend>(
    State(b): State<Arc<B>>,
    AppJwt(app): AppJwt,
    Path(user): Path<String>,
) -> Response {
    let r = async {
        let user = b
            .directory()
            .account_by_id(path_id(&user)?)
            .map_err(store_err)?
            .filter(|a| a.kind != AccountKind::Business)
            .ok_or_else(ApiError::not_found)?;
        installation_on(&*b, &app, |i| i.target == user).await
    }
    .await;
    finish(&*b, r)
}

// ----------------------------------------------------------- token routes

/// A numeric path id; `0` (an unknown natural key) and non-numbers are 404.
fn path_id(s: &str) -> Result<u64, ApiError> {
    s.parse::<u64>().ok().filter(|&i| i != 0).ok_or_else(ApiError::not_found)
}

/// `GET /app/:app_id` (public `/apps/:app_slug`, github_apps.rb:4-29).
/// `gitvault_app_reader` (config/access_control/roles.rb:4576-4606); a
/// denied read is a 404.
pub async fn get_app_by_id<B: AppsBackend>(
    State(b): State<Arc<B>>,
    Path(app_id): Path<String>,
    authed: Authed,
    headers: HeaderMap,
) -> Response {
    let r = async {
        let who = caller(&*b, &authed, &headers)?;
        let app = b
            .service()
            .apps
            .get_integration(IntegrationId(path_id(&app_id)?))
            .await
            .map_err(store_err)?
            .ok_or_else(ApiError::not_found)?;
        if !app_reader(&*b, &who, &app).await? {
            return Err(ApiError::not_found());
        }
        ok(integration_hash(&*b, &app, false).await?)
    }
    .await;
    finish(&*b, r)
}

async fn app_reader<B: AppsBackend>(b: &B, who: &Caller, app: &Integration) -> Result<bool, ApiError> {
    if app.visibility == Visibility::Public {
        return Ok(true);
    }
    Ok(match who {
        Caller::Anonymous => false,
        // "Installations are allowed to read themselves". The same-owner
        // branch is feature-flagged off by default and not ported.
        Caller::Installation { grant, .. } => b
            .service()
            .apps
            .get_installation(grant.installation_id)
            .await
            .map_err(store_err)?
            .is_some_and(|i| i.integration_id == app.id),
        Caller::User { id, .. } => match app.owner.kind {
            AccountKind::User if app.owner.id == *id => who.scope("read:user"),
            AccountKind::Organization if b.directory().is_org_member(*id, app.owner.id).map_err(store_err)? => {
                who.scope("read:org")
            }
            AccountKind::Business => who.scope("read:enterprise"),
            _ => false,
        },
    })
}

/// `check_authorization` with `challenge: true` and a forbidden message:
/// anonymous is 401, anyone else 403.
fn denied(who: &Caller, message: String) -> ApiError {
    match who {
        Caller::Anonymous => ApiError::status(401),
        _ => ApiError::new(403, message),
    }
}

/// `GET /installation/repositories` (integration_installations.rb:12-44):
/// only an installation token (`integration_installation_self`).
pub async fn installation_repositories<B: AppsBackend>(
    State(b): State<Arc<B>>,
    authed: Authed,
    headers: HeaderMap,
    RawQuery(raw_q): RawQuery,
) -> Response {
    let r = async {
        let who = caller(&*b, &authed, &headers)?;
        let Caller::Installation { grant, .. } = &who else {
            return Err(denied(
                &who,
                "You must authenticate with an installation access token in order to list repositories for an installation.".into(),
            ));
        };
        let ids = match &grant.repositories {
            RepositorySelection::All => b.directory().target_repository_ids(grant.target).map_err(store_err)?,
            RepositorySelection::Selected(ids) => ids.iter().copied().collect(),
        };
        let total = ids.len();
        let (page, link) = paginate(&*b, "/installation/repositories", &raw_q, ids);
        let repos = repo_bodies(&*b, &page, None)?;
        let mut h = Obj::new();
        h.set("total_count", total).set("repository_selection", grant.repository_selection()).set("repositories", repos);
        Ok(with_link(J::O(h).into_response(StatusCode::OK), link))
    }
    .await;
    finish(&*b, r)
}

fn repo_bodies<B: AppsBackend>(b: &B, ids: &[RepoId], viewer: Option<u64>) -> Result<J, ApiError> {
    let mut out = Vec::new();
    for id in ids {
        if let Some(j) = b.directory().repository_json(*id, viewer, true).map_err(store_err)? {
            out.push(J::Raw(j));
        }
    }
    Ok(J::A(out))
}

const USER_VIA_APP_ONLY: &str = "You must authenticate with an access token authorized to a GitVault App in order to ";
const USER_OR_USER_VIA_APP_ONLY: &str = "You must authenticate with an access token authorized to a GitVault App, a personal access token, or basic auth in order to ";

/// `GET /user/installations` (users.rb:151-182): user-to-server tokens
/// only (`user_installations_reader`, roles.rb:4525-4531); the
/// installations of the token's app that the user can access.
pub async fn user_installations<B: AppsBackend>(
    State(b): State<Arc<B>>,
    authed: Authed,
    headers: HeaderMap,
    RawQuery(raw_q): RawQuery,
) -> Response {
    let r = async {
        let who = caller(&*b, &authed, &headers)?;
        let (user, app_id) = match &who {
            Caller::User { id, auth: UserAuth::App(app) } => (*id, *app),
            _ => return Err(denied(&who, format!("{USER_VIA_APP_ONLY}list installations"))),
        };
        let app = b.service().apps.get_integration(app_id).await.map_err(store_err)?.ok_or_else(ApiError::not_found)?;
        let mut all = b.directory().user_installations(user, app.id).map_err(store_err)?;
        all.sort_by_key(|i| i.id);
        // will_paginate's `count` drops limit and offset: the full count.
        let total = all.len();
        let (page, link) = paginate(&*b, "/user/installations", &raw_q, all);
        let items = page.iter().map(|i| installation_hash(&*b, &app, i)).collect::<Result<Vec<_>, _>>()?;
        let mut h = Obj::new();
        h.set("total_count", total).set("installations", J::A(items));
        Ok(with_link(J::O(h).into_response(StatusCode::OK), link))
    }
    .await;
    finish(&*b, r)
}

/// `GET /user/installations/:installation_id/repositories`
/// (integration_installations.rb:86-133). `find_installation!` (:266-277)
/// hides unknown, enterprise and inaccessible installations (404) before
/// `user_installation_repos_lister` (roles.rb:4534-4546) decides (403).
pub async fn user_installation_repositories<B: AppsBackend>(
    State(b): State<Arc<B>>,
    authed: Authed,
    headers: HeaderMap,
    Path(id): Path<String>,
    RawQuery(raw_q): RawQuery,
) -> Response {
    let r = async {
        let who = caller(&*b, &authed, &headers)?;
        let Caller::User { id: user, auth } = &who else { return Err(ApiError::not_found()) };
        let id = id.parse::<u64>().map_err(|_| ApiError::not_found())?;
        let inst = b
            .service()
            .apps
            .get_installation(InstallationId(id))
            .await
            .map_err(store_err)?
            .filter(|i| i.target.kind != AccountKind::Business)
            .ok_or_else(ApiError::not_found)?;
        if !b.directory().can_access_installation(*user, &inst).map_err(store_err)? {
            return Err(ApiError::not_found());
        }
        let allowed = match auth {
            UserAuth::Basic | UserAuth::App(_) => true,
            UserAuth::Scoped(_) => match inst.target.kind {
                AccountKind::Organization => who.scope("read:org"),
                _ => who.scope("read:user"),
            },
            // `using_personal_access_token?` is false for fine-grained
            // tokens; the granular-actor path is not ported.
            UserAuth::FineGrained => false,
        };
        if !allowed {
            return Err(denied(&who, format!("{USER_OR_USER_VIA_APP_ONLY}list repositories for an installation.")));
        }
        let ids = b.directory().user_installation_repository_ids(*user, &inst).map_err(store_err)?;
        let total = ids.len();
        let (page, link) = paginate(&*b, &format!("/user/installations/{}/repositories", inst.id.0), &raw_q, ids);
        let mut h = Obj::new();
        h.set("total_count", total).set("repositories", repo_bodies(&*b, &page, Some(*user))?);
        Ok(with_link(J::O(h).into_response(StatusCode::OK), link))
    }
    .await;
    let mut res = finish(&*b, r);
    // `@accepted_scopes = %w(user read:user)` (:89).
    res.extensions_mut().insert(AcceptedScopes(vec!["user", "read:user"]));
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times() {
        assert_eq!(parse_time("1970-01-02"), Some(86_400));
        assert_eq!(parse_time("2023-11-14T22:13:20Z"), Some(1_700_000_000));
        assert_eq!(parse_time("2023-11-14T23:13:20+01:00"), Some(1_700_000_000));
        assert_eq!(parse_time("yesterday"), None);
    }

    #[test]
    fn to_i() {
        assert_eq!(ruby_to_i(&Value::from("12abc")), 12);
        assert_eq!(ruby_to_i(&Value::from("abc")), 0);
        assert_eq!(ruby_to_i(&Value::from(3.7)), 3);
    }
}
