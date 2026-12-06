//! Handlers. Line numbers refer to `app/api/packages.rb` unless noted.
//!
//! Every route runs, in the legacy order: find the owner (`find_user!` /
//! `find_org!`, 404), `control_access :authenticated_user, challenge: true`
//! (anonymous is 401), the enterprise registry switch (404), the spammy
//! namespace guard (404 "Not Found"), parameter checks (422), then the
//! package lookup and access control. Access control denials are 403 with
//! the route's `set_forbidden_message` text, except the granular registry's
//! role check, which hides the package (404 "Package not found.").

use std::collections::HashMap;
use std::future::Future;
use std::sync::Arc;

use axum::extract::{Path, RawQuery, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode, Uri};
use axum::response::Response;

use gitvault_api::platform::pagination::{LinkCollection, Paginator};
use gitvault_api::response::ApiError;
use gitvault_api::shared::request::{allowed, principal, Authed};
use gitvault_api::shared::time::xmlschema;
use gitvault_api::Backend;
use gitvault_core::auth::{Action, Principal};
use gitvault_core::ports::RepoDirectory;
use gitvault_packages::access::{
    granular_allows, repository_allows, role_from_repository, GranularFacts, OwnerRelation, PackageOp, RepoPermission,
    RepositoryFacts,
};
use gitvault_packages::ecosystem::PackageType;
use gitvault_packages::error::{MigrationOp, PackageError};
use gitvault_packages::lifecycle::{self, Change, Ctx};
use gitvault_packages::name;
use gitvault_packages::package::{AccessModel, Package, PackageVersion};
use gitvault_packages::ports::{OwnerInfo, Owners, PackageCredentials, PackageRoles, PackageStore};
use gitvault_packages::visibility::{self, Visibility};
use gitvault_packages::{OwnerId, RepoId, UserId, VersionId};

use crate::json::{json, no_content, raw_text, url_encode, Obj};
use crate::query::{link_header, registry_links, Query};
use crate::{PackagesBackend, PackagesLookups, ME, ORG, USER};

type R<T = Response> = Result<T, ApiError>;
type Params = HashMap<String, String>;

const MSG_GET: &str = "You need at least read:packages scope to get a package.";
const MSG_LIST: &str = "You need at least read:packages scope to list packages.";
const MSG_DELETE: &str = "You need at least delete:packages and read:packages scopes to delete a package.";
const MSG_VERSIONS: &str = "You need at least read:packages scope to get a package's versions.";
const MSG_DELETED_VERSIONS: &str =
    "You need at least delete:packages and read:packages scopes to get a package's deleted versions.";
const MSG_VIEW_VERSION: &str = "You need at least read:packages scope to view a package's versions.";
const MSG_DELETE_VERSION: &str = "You need at least delete:packages and read:packages scopes to delete a package version.";
const MSG_RESTORE: &str = "You need at least write:packages and read:packages scopes to restore a package.";
const MSG_RESTORE_VERSION: &str = "You need at least write:packages and read:packages scopes to restore a package version.";

/// `MAX_ES_PACKAGES_RESULT` (7).
const MAX_REGISTRY_RESULTS: i64 = 10_000;

fn err(e: PackageError) -> ApiError {
    ApiError::new(e.status(), e.message())
}

async fn run<B: PackagesBackend>(b: &B, f: impl Future<Output = R>) -> Response {
    match f.await {
        Ok(r) => r,
        Err(e) => e.render(b.api().config()),
    }
}

// ------------------------------------------------------------------ caller

struct Caller {
    p: Principal,
    owner: OwnerInfo,
    /// The user whose abilities form the user layer; `None` for an
    /// installation, which its grant alone decides.
    user: Option<UserId>,
}

fn int_path(s: Option<&String>) -> Option<u64> {
    let s = s?;
    (!s.is_empty() && s.bytes().all(|c| c.is_ascii_digit())).then(|| s.parse().ok()).flatten()
}

/// Owner, authentication, registry switch and spammy guard.
async fn caller<B: PackagesBackend, const S: u8>(b: &B, authed: &Authed, headers: &HeaderMap, path: &Params) -> R<Caller> {
    let p = principal(authed, b.api().authn(), headers)?;
    let user = match &p {
        Principal::Actor { id, .. } => Some(UserId(*id)),
        _ => None,
    };
    let owner_id = match S {
        ME => match &p {
            Principal::Anonymous => return Err(ApiError::status(401)),
            Principal::Actor { id, .. } => OwnerId(*id),
            // `package_owner`: a bot acts for its installation's target.
            Principal::Installation { installation_id, .. } => {
                b.lookups().installation_target(*installation_id).ok_or_else(ApiError::not_found)?
            }
        },
        USER => OwnerId(int_path(path.get("user_id")).ok_or_else(ApiError::not_found)?),
        _ => OwnerId(int_path(path.get("organization_id")).ok_or_else(ApiError::not_found)?),
    };
    let owner = b.owners().owner(owner_id).await.map_err(|e| err(e.into()))?.ok_or_else(ApiError::not_found)?;
    if S == ORG && !owner.is_organization() {
        return Err(ApiError::not_found());
    }
    if matches!(p, Principal::Anonymous) {
        return Err(ApiError::status(401));
    }
    if !b.settings().registry_enabled {
        return Err(err(PackageError::RegistryDisabled));
    }
    if owner.spammy {
        let admin = match user {
            Some(u) => b.owners().relation(owner.id, u).await.map_err(|e| err(e.into()))? == OwnerRelation::Owner,
            None => false,
        };
        if !admin {
            return Err(err(PackageError::OwnerHidden));
        }
    }
    Ok(Caller { p, owner, user })
}

// ------------------------------------------------------------------ params

/// `string_param!` for `package_type` then `package` (467-468).
fn name_params(path: &Params) -> R<(String, String)> {
    let t = path.get("package_type").cloned().unwrap_or_default();
    if !name::is_present_param(&t) {
        return Err(err(PackageError::MissingParam("package_type")));
    }
    let n = path.get("package").cloned().unwrap_or_default();
    if !name::is_present_param(&n) {
        return Err(err(PackageError::MissingParam("package")));
    }
    Ok((t, n))
}

/// The type check (470, 501, 506-508).
fn package_type(t: &str) -> R<PackageType> {
    PackageType::parse(t).filter(|t| t.publicly_supported()).ok_or_else(|| err(PackageError::InvalidPackageType))
}

/// `int_id_param!(key: :version_id, halt: true)` (input_dependency.rb:364-376).
fn version_param(path: &Params) -> R<VersionId> {
    int_path(path.get("version_id"))
        .map(VersionId)
        .ok_or_else(|| ApiError::new(422, "The version_id parameter must be an integer."))
}

async fn find_package<B: PackagesBackend>(b: &B, owner: OwnerId, t: PackageType, name: &str) -> R<Package> {
    b.store().find(owner, t, name).await.map_err(|e| err(e.into()))?.ok_or_else(|| err(PackageError::PackageNotFound))
}

async fn versions_of<B: PackagesBackend>(b: &B, p: &Package) -> R<Vec<PackageVersion>> {
    b.store().versions(p.id).await.map_err(|e| err(e.into()))
}

async fn commit<B: PackagesBackend>(b: &B, change: Change) -> R<()> {
    if change.is_empty() {
        return Ok(());
    }
    b.store().commit(change).await.map_err(|e| err(e.into()))
}

// ------------------------------------------------------------------ access

fn repo_public<B: PackagesBackend>(b: &B, repo: RepoId) -> bool {
    allowed(b.api(), &Principal::Anonymous, Action::ReadRefs, repo)
}

/// The bare user's permission, through the authorization port.
fn repo_permission<B: PackagesBackend>(b: &B, user: UserId, repo: RepoId) -> RepoPermission {
    let u = Principal::actor(user.0);
    if allowed(b.api(), &u, Action::AdminRepo, repo) {
        RepoPermission::Admin
    } else if allowed(b.api(), &u, Action::WriteRef, repo) {
        RepoPermission::Write
    } else if allowed(b.api(), &u, Action::ReadRefs, repo) {
        RepoPermission::Read
    } else {
        RepoPermission::None
    }
}

fn is_public<B: PackagesBackend>(b: &B, p: &Package) -> bool {
    match p.access {
        AccessModel::Repository => p.repository.is_some_and(|r| repo_public(b, r)),
        AccessModel::Granular { visibility, .. } => visibility == Visibility::Public,
    }
}

fn visibility_of<B: PackagesBackend>(b: &B, p: &Package) -> Visibility {
    p.visibility(p.repository.is_some_and(|r| repo_public(b, r)))
}

/// The `visibility` filter. Repository-backed packages are only public or
/// private, and `private` and `internal` both select private ones (570-571).
fn matches_filter<B: PackagesBackend>(b: &B, p: &Package, want: Visibility) -> bool {
    let actual = visibility_of(b, p);
    if !p.is_granular() && want == Visibility::Internal {
        return actual == Visibility::Private;
    }
    actual == want
}

/// `control_access` for a package. `Ok(())`, or the denial: 403 with the
/// route's message for the credential and the repository model, 404 for
/// the granular role check.
async fn authorize<B: PackagesBackend>(b: &B, c: &Caller, pkg: &Package, op: PackageOp, forbidden: &'static str) -> R<()> {
    let denied = || err(PackageError::Forbidden(forbidden));
    match pkg.access {
        AccessModel::Repository => {
            let Some(repo) = pkg.repository else { return Err(denied()) };
            let facts = RepositoryFacts { public: repo_public(b, repo), user: c.user.map(|u| repo_permission(b, u, repo)) };
            let cred = b.credentials().credential(&c.p, Some(repo));
            if repository_allows(op, facts, cred) {
                Ok(())
            } else {
                Err(denied())
            }
        }
        AccessModel::Granular { visibility, .. } => {
            if !b.credentials().credential(&c.p, pkg.repository).permits(op) {
                return Err(denied());
            }
            let hidden = || err(PackageError::PackageNotFound);
            let Some(u) = c.user else {
                // An installation acts on its target's packages only.
                let target = match &c.p {
                    Principal::Installation { installation_id, .. } => b.lookups().installation_target(*installation_id),
                    _ => None,
                };
                return if target == Some(pkg.owner) { Ok(()) } else { Err(hidden()) };
            };
            let relation = b.owners().relation(pkg.owner, u).await.map_err(|e| err(e.into()))?;
            let direct_role = b.roles().role(pkg.id, u).await.map_err(|e| err(e.into()))?;
            let repository_role = match pkg.repository {
                Some(r) if pkg.inherits_repository_access() => role_from_repository(repo_permission(b, u, r)),
                _ => None,
            };
            let facts = GranularFacts { visibility, relation, direct_role, repository_role };
            if granular_allows(op, facts) {
                Ok(())
            } else {
                Err(hidden())
            }
        }
    }
}

fn ctx<B: PackagesBackend>(b: &B, c: &Caller, pkg: &Package) -> Ctx {
    Ctx { actor: c.p.actor_id().map(UserId), now: b.now(), public: is_public(b, pkg), token: b.new_token() }
}

// ------------------------------------------------------------------ JSON

struct Urls {
    /// `uri` (package API path).
    uri: String,
    /// `html_uri`.
    html: Option<String>,
}

async fn package_urls<B: PackagesBackend>(b: &B, owner: &OwnerInfo, p: &Package) -> Urls {
    let root = if owner.is_organization() { "orgs" } else { "users" };
    let uri = format!("/{root}/{}/packages/{}/{}", owner.login, p.package_type, url_encode(&p.name));
    let html = match p.access {
        // `PackageV1Adapter#html_uri` (1822-1824).
        AccessModel::Repository => match p.repository {
            Some(r) => b.api().directory().get(r).await.map(|info| format!("/{}/{}/packages/{}", info.owner_login, info.name, p.id.0)),
            None => None,
        },
        // `PackageV2Adapter#html_uri` (1578-1581).
        AccessModel::Granular { .. } => {
            Some(format!("/{root}/{}/packages/{}/package/{}", owner.login, p.package_type, url_encode(&p.name)))
        }
    };
    Urls { uri, html }
}

fn api_url<B: PackagesBackend>(b: &B, path: &str) -> String {
    format!("{}{}", b.api().config().api_base, path)
}

fn html_url<B: PackagesBackend>(b: &B, path: &str) -> String {
    format!("{}{}", b.settings().html_base, path)
}

fn repository_readable<B: PackagesBackend>(b: &B, c: &Caller, repo: RepoId) -> bool {
    match c.user {
        Some(u) => allowed(b.api(), &Principal::actor(u.0), Action::ReadRefs, repo),
        None => allowed(b.api(), &c.p, Action::ReadRefs, repo),
    }
}

/// `package_hash` (serializer/packages_dependency.rb:5-33).
async fn package_hash<B: PackagesBackend>(b: &B, c: &Caller, owner: &OwnerInfo, p: &Package, versions: &[PackageVersion]) -> Obj {
    let urls = package_urls(b, owner, p).await;
    let live = versions.iter().filter(|v| !v.is_deleted());
    let version_count = match p.access {
        // `package_versions.not_deleted.count` (1813-1815).
        AccessModel::Repository => Some(live.count() as u64),
        // `total_version_count`, nil when zero (1569-1572).
        AccessModel::Granular { .. } => Some(live.filter(|v| !v.is_base_layer(p.package_type)).count() as u64).filter(|n| *n > 0),
    };
    let repository = p.repository.filter(|r| repo_public(b, *r) || repository_readable(b, c, *r));
    Obj::new()
        .set("id", &p.id.0)
        .set("name", &p.name)
        .set("package_type", p.package_type.as_str())
        .opt_raw("owner", b.lookups().simple_user(owner.id).and_then(raw_text))
        .opt("version_count", version_count)
        .set("visibility", visibility_of(b, p).as_str())
        .set("url", &api_url(b, &urls.uri))
        .set("created_at", &xmlschema(p.created_at.0))
        .set("updated_at", &xmlschema(p.updated_at.0))
        .opt_raw("repository", repository.and_then(|r| b.lookups().simple_repository(r)).and_then(raw_text))
        .opt("html_url", urls.html.map(|h| html_url(b, &h)))
}

/// `package_version_hash` (serializer/packages_dependency.rb:35-70).
async fn version_hash<B: PackagesBackend>(b: &B, owner: &OwnerInfo, p: &Package, v: &PackageVersion) -> Obj {
    let urls = package_urls(b, owner, p).await;
    let granular = p.is_granular();
    let name = if p.package_type == PackageType::Docker && !granular {
        // `PackageVersionV1Adapter#name` (1906-1909).
        format!("sha256:{}", v.sha256.as_deref().unwrap_or(""))
    } else {
        v.display_name().to_owned()
    };
    let license = if granular {
        v.license.clone().filter(|l| !l.trim().is_empty())
    } else {
        p.repository.and_then(|r| b.lookups().repository_license(r))
    };
    let html = if v.is_deleted() {
        None
    } else if granular {
        // `PackageVersionV2Adapter#html_uri` (1871-1875).
        let root = if owner.is_organization() { "orgs" } else { "users" };
        Some(format!("/{root}/{}/packages/{}/{}/{}", owner.login, p.package_type, url_encode(&p.name), v.id.0))
    } else {
        // `PackageVersionV1Adapter#html_uri` (1919-1922).
        urls.html.as_ref().map(|h| format!("{h}?version={}", v.display_name()))
    };
    let mut metadata = Obj::new().set("package_type", p.package_type.as_str());
    match p.package_type {
        PackageType::Container => metadata = metadata.set("container", &Obj::new().set("tags", &v.tags)),
        PackageType::Docker => metadata = metadata.set("docker", &Obj::new().set("tags", &[&v.name])),
        _ => {}
    }
    Obj::new()
        .set("id", &v.id.0)
        .set("name", &name)
        .set("url", &api_url(b, &format!("{}/versions/{}", urls.uri, v.id.0)))
        .opt("package_html_url", urls.html.as_ref().map(|h| html_url(b, h)))
        .opt("license", license)
        .set("created_at", &xmlschema(v.created_at.0))
        .set("updated_at", &xmlschema(v.updated_at.0))
        .opt("description", v.summary.as_deref().filter(|s| !s.is_empty()))
        .opt("deleted_at", v.deleted_at.map(|t| xmlschema(t.0)))
        .opt("html_url", html.map(|h| html_url(b, &h)))
        .set("metadata", &metadata)
}

fn ok_list(items: Vec<Obj>, link: Option<String>) -> Response {
    let mut res = json(StatusCode::OK, &items);
    if let Some(v) = link.and_then(|l| HeaderValue::from_str(&l).ok()) {
        res.headers_mut().insert(header::LINK, v);
    }
    res
}

/// `.paginate(pagination)`: the standard page-number pager and `Link` header.
fn paginate<T>(items: Vec<T>, q: &Query, url: String, raw_query: Option<&str>) -> (Vec<T>, Option<String>) {
    let mut pager = Paginator::new(q.get("page"), q.get("per_page"));
    pager.collection_size = Some(items.len() as u64);
    let page: Vec<T> = items.into_iter().skip(pager.offset() as usize).take(pager.per_page as usize).collect();
    let mut links = LinkCollection::new(url, raw_query);
    pager.add_links(&mut links, false);
    (page, links.to_header().and_then(|h| h.to_str().ok().map(str::to_owned)))
}

/// The registry metadata paths' pager (601-605, 1081-1085).
struct RegistryPage {
    per_page: i64,
    page: i64,
    offset: i64,
    /// `will_paginate`: a nonzero `per_page` parameter.
    links: bool,
}

fn registry_page(q: &Query, links_without_param: bool) -> RegistryPage {
    let given = q.get("per_page").filter(|s| !s.trim().is_empty());
    let raw = given.map(crate::query::ruby_to_i).unwrap_or(30);
    let per_page = if raw <= 0 { 30 } else { raw.min(100) };
    let page = q.to_i("page");
    let offset = if page > 0 { (page - 1) * per_page } else { 0 };
    let links = if links_without_param { raw > 0 } else { given.is_some_and(|s| crate::query::ruby_to_i(s) != 0) };
    RegistryPage { per_page, page, offset, links }
}

// ------------------------------------------------------------------ list

pub async fn list<B: PackagesBackend, const S: u8>(
    State(b): State<Arc<B>>,
    authed: Authed,
    headers: HeaderMap,
    uri: Uri,
    Path(path): Path<Params>,
    RawQuery(raw_query): RawQuery,
) -> Response {
    run(&*b, async {
        let c = caller::<B, S>(&b, &authed, &headers, &path).await?;
        let q = Query::parse(raw_query.as_deref());
        // `string_param!(key: :package_type)` then the visibility filter (550-551).
        let t = q.get("package_type").unwrap_or("");
        if !name::is_present_param(t) {
            return Err(err(PackageError::MissingParam("package_type")));
        }
        let vis = visibility::parse_filter(q.get("visibility")).map_err(|_| err(PackageError::InvalidVisibility))?;
        let t = package_type(t)?;
        let url = api_url(&*b, uri.path());
        let granular = b.settings().granular_types.contains(&t);

        let page = registry_page(&q, false);
        if granular && page.offset + page.per_page > MAX_REGISTRY_RESULTS {
            return Err(err(PackageError::PaginationTooDeep));
        }
        // `control_access :get_package_v2` on the owner: the credential gate (557-561, 615-619).
        if !b.credentials().credential(&c.p, None).permits(PackageOp::Read) {
            return Err(err(PackageError::Forbidden(MSG_LIST)));
        }
        let all = b.store().list(c.owner.id, t).await.map_err(|e| err(e.into()))?;
        let mut visible = Vec::new();
        for p in all.into_iter().filter(|p| !p.is_deleted()) {
            if vis.is_some_and(|v| !matches_filter(&*b, &p, v)) {
                continue;
            }
            if authorize(&*b, &c, &p, PackageOp::Read, MSG_LIST).await.is_ok() {
                visible.push(p);
            }
        }

        if granular {
            let total = visible.len() as u64;
            let slice: Vec<Package> =
                visible.into_iter().skip(page.offset as usize).take(page.per_page as usize).collect();
            let mut out = Vec::new();
            for p in &slice {
                let vs = versions_of(&*b, p).await?;
                out.push(package_hash(&*b, &c, &c.owner, p, &vs).await);
            }
            let link = page
                .links
                .then(|| link_header(&registry_links(&q, &url, page.per_page as u64, page.page.max(0) as u64, total)))
                .flatten();
            return Ok(ok_list(out, link));
        }
        let (slice, link) = paginate(visible, &q, url, raw_query.as_deref());
        let mut out = Vec::new();
        for p in &slice {
            let vs = versions_of(&*b, p).await?;
            out.push(package_hash(&*b, &c, &c.owner, p, &vs).await);
        }
        Ok(ok_list(out, link))
    })
    .await
}

// ------------------------------------------------------------------ packages

pub async fn get<B: PackagesBackend, const S: u8>(
    State(b): State<Arc<B>>,
    authed: Authed,
    headers: HeaderMap,
    Path(path): Path<Params>,
) -> Response {
    run(&*b, async {
        let c = caller::<B, S>(&b, &authed, &headers, &path).await?;
        let (t, n) = name_params(&path)?;
        let p = find_package(&*b, c.owner.id, package_type(&t)?, &n).await?;
        authorize(&*b, &c, &p, PackageOp::Read, MSG_GET).await?;
        let vs = versions_of(&*b, &p).await?;
        Ok(json(StatusCode::OK, &package_hash(&*b, &c, &c.owner, &p, &vs).await))
    })
    .await
}

pub async fn delete<B: PackagesBackend, const S: u8>(
    State(b): State<Arc<B>>,
    authed: Authed,
    headers: HeaderMap,
    Path(path): Path<Params>,
) -> Response {
    run(&*b, async {
        let c = caller::<B, S>(&b, &authed, &headers, &path).await?;
        let (t, n) = name_params(&path)?;
        let p = find_package(&*b, c.owner.id, package_type(&t)?, &n).await?;
        // Deleted or migrating (765-773), before access control.
        lifecycle::check_package_deletable(&p).map_err(err)?;
        authorize(&*b, &c, &p, PackageOp::Delete, MSG_DELETE).await?;
        let vs = versions_of(&*b, &p).await?;
        let change = lifecycle::delete_package(&p, &vs, &ctx(&*b, &c, &p)).map_err(err)?;
        commit(&*b, change).await?;
        Ok(no_content())
    })
    .await
}

pub async fn restore<B: PackagesBackend, const S: u8>(
    State(b): State<Arc<B>>,
    authed: Authed,
    headers: HeaderMap,
    Path(path): Path<Params>,
    RawQuery(raw_query): RawQuery,
) -> Response {
    run(&*b, async {
        let c = caller::<B, S>(&b, &authed, &headers, &path).await?;
        let (t, n) = name_params(&path)?;
        let t = package_type(&t)?;
        let q = Query::parse(raw_query.as_deref());
        let token = q.get("token");
        let granular = b.settings().granular_types.contains(&t);
        let candidates = b.store().deleted_by_original_name(c.owner.id, t, &n).await.map_err(|e| err(e.into()))?;
        let active = b.store().find(c.owner.id, t, &n).await.map_err(|e| err(e.into()))?;
        let refs: Vec<&Package> = candidates.iter().collect();
        let target = lifecycle::select_restore_target(&refs, token, active.as_ref(), granular, b.now()).map_err(err)?;
        if target.migration_in_progress && !target.is_granular() {
            return Err(err(PackageError::MigrationInProgress(MigrationOp::RestorePackage)));
        }
        authorize(&*b, &c, target, PackageOp::Restore, MSG_RESTORE).await?;
        let vs = versions_of(&*b, target).await?;
        let taken = active.as_ref().is_some_and(|a| a.id != target.id);
        let change = lifecycle::restore_package(target, &vs, taken, &ctx(&*b, &c, target)).map_err(err)?;
        commit(&*b, change).await?;
        Ok(no_content())
    })
    .await
}

// ------------------------------------------------------------------ versions

#[derive(Clone, Copy, PartialEq, Eq)]
enum State_ {
    Active,
    Deleted,
}

/// The `state` filter (1008-1015).
fn state_param(q: &Query) -> R<State_> {
    match q.get("state") {
        None | Some("") => Ok(State_::Active),
        Some(s) if s.contains("active") => Ok(State_::Active),
        Some(s) if s.contains("deleted") => Ok(State_::Deleted),
        Some(_) => Err(err(PackageError::InvalidState)),
    }
}

pub async fn versions<B: PackagesBackend, const S: u8>(
    State(b): State<Arc<B>>,
    authed: Authed,
    headers: HeaderMap,
    uri: Uri,
    Path(path): Path<Params>,
    RawQuery(raw_query): RawQuery,
) -> Response {
    run(&*b, async {
        let c = caller::<B, S>(&b, &authed, &headers, &path).await?;
        let q = Query::parse(raw_query.as_deref());
        let state = state_param(&q)?;
        let (t, n) = name_params(&path)?;
        let p = find_package(&*b, c.owner.id, package_type(&t)?, &n).await?;
        // Viewing deleted versions requires delete access (1042-1046, 1074-1078).
        let (op, msg) = match state {
            State_::Active => (PackageOp::Read, MSG_VERSIONS),
            State_::Deleted => (PackageOp::Delete, MSG_DELETED_VERSIONS),
        };
        authorize(&*b, &c, &p, op, msg).await?;
        let mut vs: Vec<PackageVersion> = versions_of(&*b, &p)
            .await?
            .into_iter()
            .filter(|v| !v.is_base_layer(p.package_type))
            .filter(|v| v.is_deleted() == (state == State_::Deleted))
            .collect();
        vs.sort_by_key(|v| std::cmp::Reverse((v.updated_at, v.id)));
        let url = api_url(&*b, uri.path());

        let (slice, link) = if p.is_granular() {
            if state == State_::Deleted && vs.is_empty() {
                return Ok(ok_list(vec![], None));
            }
            let page = registry_page(&q, true);
            let total = vs.len() as u64;
            let slice: Vec<PackageVersion> = vs.into_iter().skip(page.offset as usize).take(page.per_page as usize).collect();
            let link = page
                .links
                .then(|| link_header(&registry_links(&q, &url, page.per_page as u64, page.page.max(0) as u64, total)))
                .flatten();
            (slice, link)
        } else {
            paginate(vs, &q, url, raw_query.as_deref())
        };
        let mut out = Vec::new();
        for v in &slice {
            out.push(version_hash(&*b, &c.owner, &p, v).await);
        }
        Ok(ok_list(out, link))
    })
    .await
}

pub async fn get_version<B: PackagesBackend, const S: u8>(
    State(b): State<Arc<B>>,
    authed: Authed,
    headers: HeaderMap,
    Path(path): Path<Params>,
) -> Response {
    run(&*b, async {
        let c = caller::<B, S>(&b, &authed, &headers, &path).await?;
        let (t, n) = name_params(&path)?;
        let id = version_param(&path)?;
        let p = find_package(&*b, c.owner.id, package_type(&t)?, &n).await?;
        let find = |vs: Vec<PackageVersion>| {
            vs.into_iter().find(|v| v.id == id && !v.is_deleted()).ok_or_else(|| err(PackageError::VersionNotFound))
        };
        let v = if p.is_granular() {
            authorize(&*b, &c, &p, PackageOp::Read, MSG_VIEW_VERSION).await?;
            find(versions_of(&*b, &p).await?)?
        } else {
            // The version lookup precedes access control (1162-1174).
            let v = find(versions_of(&*b, &p).await?)?;
            authorize(&*b, &c, &p, PackageOp::Read, MSG_VIEW_VERSION).await?;
            v
        };
        Ok(json(StatusCode::OK, &version_hash(&*b, &c.owner, &p, &v).await))
    })
    .await
}

pub async fn delete_version<B: PackagesBackend, const S: u8>(
    State(b): State<Arc<B>>,
    authed: Authed,
    headers: HeaderMap,
    Path(path): Path<Params>,
) -> Response {
    run(&*b, async {
        let c = caller::<B, S>(&b, &authed, &headers, &path).await?;
        let (t, n) = name_params(&path)?;
        let id = version_param(&path)?;
        let p = find_package(&*b, c.owner.id, package_type(&t)?, &n).await?;
        let vs = versions_of(&*b, &p).await?;
        // The last-version rule precedes access control (1258-1268).
        lifecycle::check_not_last_version(&p, &vs).map_err(err)?;
        authorize(&*b, &c, &p, PackageOp::Delete, MSG_DELETE_VERSION).await?;
        let done = lifecycle::delete_version(&p, &vs, id, &ctx(&*b, &c, &p)).map_err(err)?;
        let change = match done {
            lifecycle::VersionDeletion::Version(c) | lifecycle::VersionDeletion::Package(c) => c,
        };
        commit(&*b, change).await?;
        Ok(no_content())
    })
    .await
}

pub async fn restore_version<B: PackagesBackend, const S: u8>(
    State(b): State<Arc<B>>,
    authed: Authed,
    headers: HeaderMap,
    Path(path): Path<Params>,
) -> Response {
    run(&*b, async {
        let c = caller::<B, S>(&b, &authed, &headers, &path).await?;
        let (t, n) = name_params(&path)?;
        let id = version_param(&path)?;
        let p = find_package(&*b, c.owner.id, package_type(&t)?, &n).await?;
        authorize(&*b, &c, &p, PackageOp::Restore, MSG_RESTORE_VERSION).await?;
        let vs = versions_of(&*b, &p).await?;
        let change = lifecycle::restore_version(&p, &vs, id, &ctx(&*b, &c, &p)).map_err(err)?;
        commit(&*b, change).await?;
        Ok(no_content())
    })
    .await
}
