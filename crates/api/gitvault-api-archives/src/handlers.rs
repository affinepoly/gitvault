//! Handlers. Citations are `app/api/repository_contents.rb` unless named.

use std::collections::HashMap;
use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap, HeaderName, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Serialize;

use gitvault_api::git_objects::serial::{ContentBody, ContentCtx, Urls};
use gitvault_api::git_objects::ObjectsBackend;
use gitvault_api::platform::conditional::etag_for;
use gitvault_api::response::{json_response, ApiError};
use gitvault_api::shared::request::{allowed, principal, repo_for, Authed};
use gitvault_api::shared::time::civil_from_days;
use gitvault_api::Backend;
use gitvault_core::auth::{Action, Principal};
use gitvault_core::error::{GitError, ServiceError, StorageError};
use gitvault_core::ids::RepoId;
use gitvault_core::ports::{RefEntry, RefReader, RepoInfo};
use gitvault_core::refs::{ObjectType, Oid};
use gitvault_git::objects::{normalize_path, Commit, Lookup, ObjectReader, TreeEntry};

use crate::archive::{self, ArchiveFormat, SingleRef};
use crate::preferred::{self, Candidate, Kind};
use crate::{
    ArchiveGenerator, ArchiveTokens, ArchivesBackend, License, LicenseStore, MarkupRenderer, RepoCatalog, TokenGrant,
};

/// An error response, with the `Link` header of the 300 answer.
struct Fail {
    err: ApiError,
    link: Option<String>,
}

impl From<ApiError> for Fail {
    fn from(err: ApiError) -> Self {
        Self { err, link: None }
    }
}

impl From<GitError> for Fail {
    fn from(e: GitError) -> Self {
        ApiError::from_service(&ServiceError::Git(e)).into()
    }
}

impl From<StorageError> for Fail {
    fn from(e: StorageError) -> Self {
        ApiError::from_service(&ServiceError::Storage(e)).into()
    }
}

fn not_found() -> Fail {
    ApiError::not_found().into()
}

type R<T = Response> = Result<T, Fail>;

async fn run<B: ArchivesBackend>(b: &B, f: impl std::future::Future<Output = R>) -> Response {
    match f.await {
        Ok(r) => r,
        Err(Fail { err, link }) => {
            let mut res = err.render(b.api().config());
            if let Some(v) = link.and_then(|l| HeaderValue::from_str(&l).ok()) {
                res.headers_mut().insert(header::LINK, v);
            }
            res
        }
    }
}

fn set(res: &mut Response, name: HeaderName, value: &str) {
    if let Ok(v) = HeaderValue::from_str(value) {
        res.headers_mut().insert(name, v);
    }
}

/// `Time#httpdate`: `Tue, 14 Nov 2023 22:13:20 GMT`.
pub(crate) fn httpdate(secs: i64) -> String {
    const DAYS: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    format!(
        "{}, {d:02} {} {y:04} {:02}:{:02}:{:02} GMT",
        DAYS[days.rem_euclid(7) as usize],
        MONTHS[(m - 1) as usize],
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

/// The `api_params` of the `Accept` header (`medias.api_param?`), such as
/// `raw` for `application/vnd.gitvault.raw`.
fn media_params(headers: &HeaderMap) -> Vec<String> {
    let accept = headers.get(header::ACCEPT).and_then(|v| v.to_str().ok()).unwrap_or("");
    let mut out = Vec::new();
    for m in accept.split(',') {
        let m = m.split(';').next().unwrap_or("").trim();
        let Some(rest) = m.strip_prefix("application/vnd.gitvault") else { continue };
        let rest = rest.split('+').next().unwrap_or("");
        for p in rest.split('.').filter(|p| !p.is_empty()) {
            if matches!(p, "v3" | "v4" | "beta") || p.ends_with("-preview") {
                continue;
            }
            out.push(p.to_owned());
        }
    }
    out
}

fn has(params: &[String], p: &str) -> bool {
    params.iter().any(|x| x == p)
}

/// `"#{medias}; charset=utf-8"`.
fn raw_type(headers: &HeaderMap) -> String {
    let accept = headers.get(header::ACCEPT).and_then(|v| v.to_str().ok()).unwrap_or("");
    format!("{accept}; charset=utf-8")
}

fn raw_response(content_type: &str, body: Vec<u8>) -> Response {
    let mut res = (StatusCode::OK, body).into_response();
    set(&mut res, header::CONTENT_TYPE, content_type);
    res
}

// ------------------------------------------------------------- archives

pub async fn tarball_default<B: ArchivesBackend>(
    State(b): State<Arc<B>>,
    Path(id): Path<String>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    run(&*b, archive_link(&*b, &auth, &headers, &id, String::new(), ArchiveFormat::TarGz)).await
}

pub async fn tarball<B: ArchivesBackend>(
    State(b): State<Arc<B>>,
    Path((id, rev)): Path<(String, String)>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    run(&*b, archive_link(&*b, &auth, &headers, &id, rev, ArchiveFormat::TarGz)).await
}

pub async fn zipball_default<B: ArchivesBackend>(
    State(b): State<Arc<B>>,
    Path(id): Path<String>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    run(&*b, archive_link(&*b, &auth, &headers, &id, String::new(), ArchiveFormat::Zip)).await
}

pub async fn zipball<B: ArchivesBackend>(
    State(b): State<Arc<B>>,
    Path((id, rev)): Path<(String, String)>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    run(&*b, archive_link(&*b, &auth, &headers, &id, rev, ArchiveFormat::Zip)).await
}

/// `branch_to_archive` (:441-456) with `qualified_name_from_revision`
/// (`archive_command.rb:39`). `Err` carries the ambiguous variants.
async fn branch_to_archive<B: ArchivesBackend>(
    b: &B,
    repo: &RepoInfo,
    refs: &[RefEntry],
    revision: &str,
) -> R<Result<String, Vec<String>>> {
    let qualified = if revision.is_empty() {
        // `repo.default_branch_ref&.qualified_name`.
        let name = format!("refs/heads/{}", repo.default_branch);
        refs.iter().any(|r| r.name.as_str() == name).then_some(name)
    } else {
        match archive::find_a_single_ref(refs, revision) {
            SingleRef::Found(n) => Some(n),
            SingleRef::NotFound => None,
            SingleRef::Ambiguous(v) => return Ok(Err(v)),
        }
    };
    let rev = qualified.unwrap_or_else(|| revision.to_owned());
    if archive::ref_exists(refs, &rev) {
        return Ok(Ok(rev));
    }
    Ok(Ok(b.repos().branch_rename(repo.id, &rev).await?.unwrap_or(rev)))
}

/// repos/download-tarball-archive (:342-351), repos/download-zipball-archive
/// (:353-363), `codeload` (:419-439).
async fn archive_link<B: ArchivesBackend>(
    b: &B,
    auth: &Authed,
    headers: &HeaderMap,
    id: &str,
    revision: String,
    format: ArchiveFormat,
) -> R {
    let api = b.api();
    let p = principal(auth, api.authn(), headers)?;
    // control_access :get_archive_link (`config/access_control/repos_access.rb:55`:
    // everyone on public repositories, else `repo_contents_reader`).
    let repo = repo_for(api, &p, id, Action::ReadRefs).await?;
    let refs = api.refs().list_refs(repo.id, "").await?;
    let commitish = match branch_to_archive(b, &repo, &refs, &revision).await? {
        Ok(c) => c,
        Err(variants) => {
            // `RefnameConflictError` (:432-438).
            let alt_prefix = format!("{}/{}/{}/{}", api.web_base(), repo.owner_login, repo.name, format.api_name());
            let urls: Vec<String> = variants.iter().map(|v| format!("{alt_prefix}/{v}")).collect();
            let link = urls.iter().map(|u| format!("<{u}>; rel=\"alternate\"")).collect::<Vec<_>>().join(", ");
            let message = format!("'{revision}' has multiple possibilities: {}", urls.join(", "));
            return Err(Fail { err: ApiError::new(300, message), link: Some(link) });
        }
    };
    let public = b.repos().is_public(repo.id).await?;
    let s = b.settings();
    let mut url = archive::codeload_url(&s.codeload_base, &repo.owner_login, &repo.name, format, &commitish);
    // `codeload_url(current_user)` (`archive_command.rb:97-110`).
    let user = p.actor_id();
    if let Some(uid) = user {
        if !public || s.private_mode || b.repos().is_spammy(uid).await? {
            let installation_id = match &p {
                Principal::Installation { installation_id, .. } => Some(*installation_id),
                _ => None,
            };
            let scope = archive::token_scope(&repo.owner_login, &repo.name);
            let expires = b.now() + archive::TOKEN_EXPIRATION_SECS;
            let token = b.tokens().issue(TokenGrant { principal: p.clone(), installation_id }, &scope, expires).await?;
            url.push_str("?token=");
            url.push_str(&token);
        }
    }
    // `expires 0, :public, :must_revalidate` then Sinatra `redirect` (302 on GET).
    let mut res = StatusCode::FOUND.into_response();
    set(&mut res, header::LOCATION, &url);
    set(&mut res, header::CACHE_CONTROL, "public, must-revalidate, max-age=0");
    set(&mut res, header::EXPIRES, &httpdate(b.now()));
    Ok(res)
}

// ------------------------------------------------------------- codeload

#[derive(serde::Deserialize, Default)]
pub struct TokenQuery {
    token: Option<String>,
}

pub async fn codeload_tar<B: ArchivesBackend>(
    State(b): State<Arc<B>>,
    Path((owner, name, commitish)): Path<(String, String, String)>,
    Query(q): Query<TokenQuery>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    codeload(&*b, &owner, &name, &commitish, q.token, &auth, &headers, ArchiveFormat::TarGz).await
}

pub async fn codeload_zip<B: ArchivesBackend>(
    State(b): State<Arc<B>>,
    Path((owner, name, commitish)): Path<(String, String, String)>,
    Query(q): Query<TokenQuery>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    codeload(&*b, &owner, &name, &commitish, q.token, &auth, &headers, ArchiveFormat::Zip).await
}

/// Follows annotated tags to the object they finally point at.
async fn peel<O: ObjectReader>(o: &O, repo: RepoId, mut oid: Oid) -> Result<Option<(Oid, ObjectType)>, GitError> {
    for _ in 0..8 {
        let Some((ty, _)) = o.object_info(repo, &oid).await? else { return Ok(None) };
        if ty != ObjectType::Tag {
            return Ok(Some((oid, ty)));
        }
        match o.read_tag(repo, &oid).await? {
            Lookup::Found(t) => oid = t.target,
            _ => return Ok(None),
        }
    }
    Ok(None)
}

/// The local codeload: may this caller download this repository?
async fn codeload_allowed<B: ArchivesBackend>(
    b: &B,
    repo: &RepoInfo,
    token: Option<&str>,
    auth: &Authed,
    headers: &HeaderMap,
) -> Result<bool, StorageError> {
    if b.repos().is_public(repo.id).await? {
        return Ok(true);
    }
    let api = b.api();
    if let Some(t) = token {
        let scope = archive::token_scope(&repo.owner_login, &repo.name);
        if let Some(g) = b.tokens().verify(t, &scope, b.now()).await? {
            return Ok(allowed(api, &g.principal, Action::ReadRefs, repo.id));
        }
        return Ok(false);
    }
    Ok(match principal(auth, api.authn(), headers) {
        Ok(p) => allowed(api, &p, Action::ReadRefs, repo.id),
        Err(_) => false,
    })
}

/// Serves `<owner>/<name>/legacy.{tar.gz,zip}/<commitish>`: the archive
/// `LegacyArchiveCommand` describes (`legacy_archive_command.rb`,
/// `archive_command.rb:119-199`). Anything not found or not allowed is a
/// bare 404.
#[allow(clippy::too_many_arguments)]
async fn codeload<B: ArchivesBackend>(
    b: &B,
    owner: &str,
    name: &str,
    commitish: &str,
    token: Option<String>,
    auth: &Authed,
    headers: &HeaderMap,
    format: ArchiveFormat,
) -> Response {
    match codeload_inner(b, owner, name, commitish, token, auth, headers, format).await {
        Ok(Some(res)) => res,
        Ok(None) => StatusCode::NOT_FOUND.into_response(),
        Err(Fail { err, .. }) => err.status.into_response(),
    }
}

#[allow(clippy::too_many_arguments)]
async fn codeload_inner<B: ArchivesBackend>(
    b: &B,
    owner: &str,
    name: &str,
    commitish: &str,
    token: Option<String>,
    auth: &Authed,
    headers: &HeaderMap,
    format: ArchiveFormat,
) -> R<Option<Response>> {
    let Some(repo) = b.repos().find_by_name(owner, name).await? else { return Ok(None) };
    if !codeload_allowed(b, &repo, token.as_deref(), auth, headers).await? {
        return Ok(None);
    }
    if commitish.is_empty() {
        return Ok(None);
    }
    let objects = b.api().objects();
    let Some(oid) = objects.resolve(repo.id, commitish).await? else { return Ok(None) };
    // `legacy_tag_deref` (`legacy_archive_command.rb:46`): one level.
    let commitish_oid = match objects.read_tag(repo.id, &oid).await? {
        Lookup::Found(t) => t.target,
        _ => oid.clone(),
    };
    // `commit_oid` (`#{commitish}^{}`) and `treeish_oid` (`^{tree}`):
    // `archivable?` needs both.
    let commit = match peel(objects, repo.id, oid).await? {
        Some((c, ObjectType::Commit | ObjectType::Tree)) => c,
        _ => return Ok(None),
    };
    let public = b.repos().is_public(repo.id).await?;
    let abbrev = archive::abbrev_len(public);
    let describe = b.archiver().describe(repo.id, commitish, abbrev).await?;
    let fallback = archive::fallback_tag_name(commitish, commit.as_str(), public);
    let filename = archive::legacy_filename(&repo.owner_login, &repo.name, describe.as_deref(), &fallback, format);
    let prefix = archive::legacy_prefix(&repo.owner_login, &repo.name, commitish_oid.as_str(), public);
    let data = b.archiver().archive(repo.id, format, &prefix, &commit).await?;
    let mut res = (StatusCode::OK, data).into_response();
    set(&mut res, header::CONTENT_TYPE, format.mime_type());
    set(&mut res, header::CONTENT_DISPOSITION, &format!("attachment; filename={filename}"));
    Ok(Some(res))
}

// ------------------------------------------------------------- readme / license

/// The commit `tree_name` names (`commit_sha`, `app/api/app/content_helpers.rb:81`).
async fn resolve_commit<O: ObjectReader>(o: &O, repo: RepoId, rev: &str) -> Result<Option<Commit>, GitError> {
    let Some(oid) = o.resolve(repo, rev).await? else { return Ok(None) };
    match peel(o, repo, oid).await? {
        Some((c, ObjectType::Commit)) => Ok(o.read_commit(repo, &c).await?.found()),
        _ => Ok(None),
    }
}

/// A preferred file. `entry.path` is the full path of the file found (the
/// symlink's path when it was a resolved symlink, as `resolve_symlink`
/// sets it, `tree_entry.rb:183`).
struct Preferred {
    entry: TreeEntry,
    data: Vec<u8>,
    /// The symlink this file was reached through (`symlink_source`).
    source: Option<TreeEntry>,
    /// The resolved target's own name, for the HTML `class`.
    target_name: String,
}

fn join(dir: &str, name: &str) -> String {
    if dir.is_empty() {
        name.to_owned()
    } else {
        format!("{dir}/{name}")
    }
}

/// Resolves a symlink target relative to the link's directory.
fn resolve_link_path(link_path: &str, target: &str) -> Option<String> {
    if target.starts_with('/') {
        return None;
    }
    let mut parts: Vec<&str> = link_path.split('/').collect();
    parts.pop();
    for c in target.split('/') {
        match c {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            c => parts.push(c),
        }
    }
    Some(parts.join("/"))
}

const BLOB_READ_LIMIT: u64 = 100 * 1024 * 1024;

/// `PreferredFile.find(directory:, type:)` (`preferred_file.rb:131-170`)
/// below `base` (a normalized directory path) at `commit`.
async fn find_preferred<O: ObjectReader>(
    o: &O,
    repo: RepoId,
    commit: &Commit,
    base: &str,
    kind: Kind,
) -> Result<Option<Preferred>, Fail> {
    let Some(base_entry) = o.entry_at(repo, &commit.oid, base).await? else { return Err(not_found()) };
    if base_entry.object_type != ObjectType::Tree {
        return Err(not_found());
    }
    let Some(base_listing) = o.list_tree(repo, &base_entry.oid, false).await?.found() else { return Err(not_found()) };
    for sub in kind.subdirectories() {
        // `actual_subdirectory_name` (:261).
        let (dir_path, listing) = if *sub == "." {
            (base.to_owned(), base_listing.entries.clone())
        } else {
            let Some(d) =
                base_listing.entries.iter().find(|e| e.object_type == ObjectType::Tree && preferred::same_dir_name(e.name(), sub))
            else {
                continue;
            };
            let Some(l) = o.list_tree(repo, &d.oid, false).await?.found() else { continue };
            (join(base, d.name()), l.entries)
        };
        // `search_blob_entries` (:282-304).
        let mut candidates = Vec::new();
        for e in listing {
            if e.object_type != ObjectType::Blob || !kind.matches(e.name()) {
                continue;
            }
            let formatted = preferred::formatted(e.name());
            if !formatted && !e.is_symlink() {
                let data = o.read_blob(repo, &e.oid, 8000).await?.found().map(|b| b.data).unwrap_or_default();
                if preferred::binary(&data) {
                    continue;
                }
            }
            candidates.push(Candidate { name: e.name().to_owned(), formatted, item: e });
        }
        preferred::sort_candidates(kind, &mut candidates);
        let Some(first) = candidates.into_iter().next() else { continue };
        let mut entry = first.item;
        entry.path = join(&dir_path, &first.name);
        return Ok(Some(resolve_symlink(o, repo, commit, entry).await?));
    }
    Ok(None)
}

/// `TreeEntry#resolve_symlink` (`tree_entry.rb:178`): a symlink to a file in
/// the repository becomes that file, keeping the link's path.
async fn resolve_symlink<O: ObjectReader>(o: &O, repo: RepoId, commit: &Commit, entry: TreeEntry) -> Result<Preferred, Fail> {
    let data = o.read_blob(repo, &entry.oid, BLOB_READ_LIMIT).await?.found().map(|b| b.data).unwrap_or_default();
    let unresolved = |entry: TreeEntry, data: Vec<u8>| Preferred {
        target_name: entry.name().to_owned(),
        entry,
        data,
        source: None,
    };
    if !entry.is_symlink() {
        return Ok(unresolved(entry, data));
    }
    let target_path = std::str::from_utf8(&data).ok().and_then(|t| resolve_link_path(&entry.path, t));
    let Some(target_path) = target_path.and_then(|p| normalize_path(&p)) else { return Ok(unresolved(entry, data)) };
    let target = match o.entry_at(repo, &commit.oid, &target_path).await? {
        Some(t) if t.object_type == ObjectType::Blob && !t.is_symlink() => t,
        _ => return Ok(unresolved(entry, data)),
    };
    let tdata = o.read_blob(repo, &target.oid, BLOB_READ_LIMIT).await?.found().map(|b| b.data).unwrap_or_default();
    let target_name = target.name().to_owned();
    let mut resolved = target;
    resolved.path = entry.path.clone();
    Ok(Preferred { entry: resolved, data: tdata, source: Some(entry), target_name })
}

/// `h(path)`: HTML escape.
fn escape_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

/// `render_file` (:406-413).
async fn render_file<B: ArchivesBackend>(b: &B, f: &Preferred) -> String {
    let html = b.markup().render(&f.entry.path, &f.data).await;
    let ext = match f.target_name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => ext,
        _ => "",
    };
    format!(
        "<div id=\"readme\" class=\"{}\" data-path=\"{}\">{html}</div>",
        escape_html(ext),
        escape_html(&f.entry.path)
    )
}

fn urls<B: ArchivesBackend>(b: &B, repo: &RepoInfo) -> Urls {
    let api = b.api();
    Urls {
        api: api.config().api_base.clone(),
        web: api.web_base(),
        raw: api.raw_base(),
        repo_path: format!("{}/{}", repo.owner_login, repo.name),
        repo_id: repo.id,
    }
}

/// `content_hash(readme, full: true, ref: tree_name)` for a found file.
fn content_body(u: &Urls, git_ref: &str, f: &Preferred) -> ContentBody {
    let ctx = ContentCtx { urls: u, git_ref };
    let mut e = f.entry.clone();
    if let Some(src) = &f.source {
        // `readme.info["sha"] = source.oid` (:58-60).
        e.oid = src.oid.clone();
    }
    ctx.file(&e, Some(&f.data))
}

/// `CacheHeaderSetter#apply` (`app/api/app/caching_helpers.rb:63-90`):
/// `Cache-Control`, `Vary`, `ETag`, `Last-Modified`, then 304 for a
/// matching `If-None-Match`.
fn cached(mut res: Response, req: &HeaderMap, p: &Principal, etag: &str, last_modified: i64) -> Response {
    let authenticated = !matches!(p, Principal::Anonymous);
    let vary = if authenticated { "Accept, Authorization, Cookie, X-GitVault-OTP" } else { "Accept" };
    let cc = if authenticated { "private, max-age=60, s-maxage=60" } else { "public, max-age=60, s-maxage=60" };
    let tag = format!("\"{etag}\"");
    set(&mut res, header::CACHE_CONTROL, cc);
    set(&mut res, header::VARY, vary);
    set(&mut res, header::ETAG, &tag);
    set(&mut res, header::LAST_MODIFIED, &httpdate(last_modified));
    let inm = req.get(header::IF_NONE_MATCH).and_then(|v| v.to_str().ok()).map(|v| v.strip_prefix("W/").unwrap_or(v));
    if inm.is_some_and(|l| l == "*" || l.split(',').map(str::trim).any(|e| e == tag)) {
        let (mut parts, _) = res.into_parts();
        parts.status = StatusCode::NOT_MODIFIED;
        parts.headers.remove(header::CONTENT_LENGTH);
        return Response::from_parts(parts, axum::body::Body::empty());
    }
    res
}

fn body_etag(req: &HeaderMap, p: &Principal, body: &[u8]) -> String {
    let vary: &[&str] = if matches!(p, Principal::Anonymous) {
        &["Accept"]
    } else {
        &["Accept", "Authorization", "Cookie", "X-GitVault-OTP"]
    };
    etag_for(req, vary, body)
}

pub async fn readme_root<B: ArchivesBackend>(
    State(b): State<Arc<B>>,
    Path(id): Path<String>,
    Query(q): Query<HashMap<String, String>>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    run(&*b, readme(&*b, &auth, &headers, &id, String::new(), q)).await
}

pub async fn readme_dir<B: ArchivesBackend>(
    State(b): State<Arc<B>>,
    Path((id, dir)): Path<(String, String)>,
    Query(q): Query<HashMap<String, String>>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    run(&*b, readme(&*b, &auth, &headers, &id, dir, q)).await
}

/// `tree_name` (`content_helpers.rb:70`): `params[:ref] || default_branch`.
fn tree_name(repo: &RepoInfo, q: &HashMap<String, String>) -> String {
    q.get("ref").cloned().unwrap_or_else(|| repo.default_branch.clone())
}

/// repos/get-readme, repos/get-readme-in-directory (:17-71).
async fn readme<B: ArchivesBackend>(
    b: &B,
    auth: &Authed,
    headers: &HeaderMap,
    id: &str,
    dir: String,
    q: HashMap<String, String>,
) -> R {
    let api = b.api();
    let p = principal(auth, api.authn(), headers)?;
    // control_access :get_readme (`repos_access.rb:51`).
    let repo = repo_for(api, &p, id, Action::ReadRefs).await?;
    let tree_name = tree_name(&repo, &q);
    // :35-37.
    if api.refs().list_refs(repo.id, "").await?.is_empty() || tree_name.trim().is_empty() {
        return Err(not_found());
    }
    let objects = api.objects();
    let Some(commit) = resolve_commit(objects, repo.id, &tree_name).await? else {
        // `commit_sha` (`content_helpers.rb:91-94`).
        let mut e = ApiError::new(404, format!("No commit found for the ref {tree_name}"));
        e.documentation_path = Some("/v3/repos/contents/");
        return Err(e.into());
    };
    let base = normalize_path(&dir).ok_or_else(not_found)?;
    // `rescue GitRPC::NoSuchPath` (:68) and `deliver_error(404)` (:65).
    let f = find_preferred(objects, repo.id, &commit, &base, Kind::Readme).await?.ok_or_else(not_found)?;
    let media = media_params(headers);
    let res = if has(&media, "raw") {
        raw_response(&raw_type(headers), f.data.clone())
    } else if has(&media, "html") {
        if preferred::binary(&f.data) {
            return Err(ApiError::new(
                422,
                "We can\u{2019}t display this README as HTML because it appears to contain binary data.",
            )
            .into());
        }
        raw_response(&raw_type(headers), render_file(b, &f).await.into_bytes())
    } else {
        json_response(StatusCode::OK, &content_body(&urls(b, &repo), &tree_name, &f))
    };
    // `set_caching_headers!(etag: readme.oid, last_modified:)` (:43).
    Ok(cached(res, headers, &p, f.entry.oid.as_str(), commit.committer.time))
}

#[derive(Serialize)]
struct LicenseBody {
    key: String,
    name: String,
    spdx_id: String,
    url: Option<String>,
    node_id: String,
}

/// `license_hash(license)` without `full` (`licenses_dependency.rb:13-26`).
fn license_body(api_base: &str, l: &License) -> LicenseBody {
    LicenseBody {
        key: l.key.clone(),
        name: l.name.clone(),
        spdx_id: l.spdx_id.clone(),
        url: (!l.pseudo_license).then(|| format!("{api_base}/licenses/{}", l.key)),
        node_id: l.node_id.clone(),
    }
}

/// `license_content_hash` (`licenses_dependency.rb:40-57`): the content
/// hash, then `license`.
#[derive(Serialize)]
struct LicenseContent {
    #[serde(flatten)]
    content: ContentBody,
    license: Option<LicenseBody>,
}

pub async fn license<B: ArchivesBackend>(
    State(b): State<Arc<B>>,
    Path(id): Path<String>,
    Query(q): Query<HashMap<String, String>>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    run(&*b, license_impl(&*b, &auth, &headers, &id, q)).await
}

/// licenses/get-for-repo (:73-100).
async fn license_impl<B: ArchivesBackend>(
    b: &B,
    auth: &Authed,
    headers: &HeaderMap,
    id: &str,
    q: HashMap<String, String>,
) -> R {
    let api = b.api();
    let p = principal(auth, api.authn(), headers)?;
    // control_access :get_license (`repos_access.rb:15`: everyone on public
    // repositories, else `repo_metadata_reader`).
    let repo = repo_for(api, &p, id, Action::ReadRefs).await?;
    let tree_name = tree_name(&repo, &q);
    // :80.
    if api.refs().list_refs(repo.id, "").await?.is_empty() || tree_name.trim().is_empty() {
        return Err(not_found());
    }
    // :81: `current_repository.license && license`.
    let Some(repo_license) = b.licenses().repository_license(repo.id).await? else { return Err(not_found()) };
    let objects = api.objects();
    // `preferred_license(tree_name:)`: an unknown ref finds nothing.
    let Some(commit) = resolve_commit(objects, repo.id, &tree_name).await? else { return Err(not_found()) };
    let f = match find_preferred(objects, repo.id, &commit, "", Kind::License).await {
        Ok(Some(f)) => f,
        Ok(None) | Err(_) => return Err(not_found()),
    };
    let media = media_params(headers);
    let (res, body) = if has(&media, "raw") {
        (raw_response(&raw_type(headers), f.data.clone()), f.data.clone())
    } else if has(&media, "html") {
        let html = render_file(b, &f).await.into_bytes();
        (raw_response(&raw_type(headers), html.clone()), html)
    } else {
        let license = if tree_name == repo.default_branch {
            Some(repo_license)
        } else {
            b.licenses().detect(repo.id, &tree_name).await?
        };
        let api_base = &api.config().api_base;
        let body = LicenseContent {
            content: content_body(&urls(b, &repo), &tree_name, &f),
            license: license.as_ref().map(|l| license_body(api_base, l)),
        };
        let bytes = serde_json::to_vec(&body).expect("response bodies serialize");
        (json_response(StatusCode::OK, &body), bytes)
    };
    let etag = body_etag(headers, &p, &body);
    Ok(cached(res, headers, &p, &etag, commit.committer.time))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn http_dates() {
        assert_eq!(httpdate(1_700_000_000), "Tue, 14 Nov 2023 22:13:20 GMT");
        assert_eq!(httpdate(0), "Thu, 01 Jan 1970 00:00:00 GMT");
    }

    #[test]
    fn link_paths() {
        assert_eq!(resolve_link_path("docs/README.md", "../README.md").as_deref(), Some("README.md"));
        assert_eq!(resolve_link_path("README", "docs/x.md").as_deref(), Some("docs/x.md"));
        assert_eq!(resolve_link_path("README", "../x"), None);
        assert_eq!(resolve_link_path("README", "/etc/passwd"), None);
    }
}
