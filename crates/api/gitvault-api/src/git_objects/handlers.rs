//! Handlers. Legacy file and line for each in its doc comment.

use std::collections::HashMap;
use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use serde::Serialize;

use gitvault_core::auth::Action;
use gitvault_core::error::GitError;
use gitvault_core::ids::RepoId;
use gitvault_core::ports::{RefReader, RepoInfo};
use gitvault_core::refs::{ObjectType, Oid};
use gitvault_git::objects::{normalize_path, Commit, LogQuery, Lookup, ObjectReader, TreeEntry};

use super::serial::{self, ContentCtx, Urls, RAW_OBJECT_ONLY_BLOB_SIZE};
use super::ObjectsBackend;
use crate::response::{json_response, ApiError};
use crate::shared::request::{self, Authed};
use crate::shared::commit::link_users;
use crate::shared::routes;
use crate::ApiConfig;

/// Legacy `Api::GitBlobs::MAX_BLOB_SIZE` and `Api::RepositoryContents::MAX_BLOB_SIZE`.
pub const MAX_BLOB_SIZE: u64 = 100 * 1024 * 1024;
const DEFAULT_PER_PAGE: usize = 30;
const MAX_PER_PAGE: usize = 100;
/// `GitVault::Diff::DEFAULT_MAX_FILES` (files per page on repos/get-commit).
const DIFF_PER_PAGE: usize = 300;
/// `GitRPC::Diff::DiffTreeParser::MAX_FILES`.
const DIFF_MAX_FILES: usize = 3000;
const TREE_DOC: &str = "/rest/git/trees#get-a-tree";
const GET_COMMIT_DOC: &str = "/rest/commits/commits#get-a-commit";
const SHA_MESSAGE: &str = "The sha parameter must be exactly 40 characters and contain only [0-9a-f].";

// ---------------------------------------------------------------- errors

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
struct ErrItem {
    resource: &'static str,
    field: &'static str,
    code: &'static str,
}

/// `deliver_error!` with optional `errors` and documentation URL.
#[derive(Debug, Clone)]
struct Fail {
    status: u16,
    message: String,
    errors: Option<Vec<ErrItem>>,
    doc: Option<&'static str>,
}

impl Fail {
    fn new(status: u16, message: impl Into<String>) -> Self {
        Self { status, message: message.into(), errors: None, doc: None }
    }
    fn status(status: u16) -> Self {
        Self::new(status, crate::response::default_message(status))
    }
    fn not_found() -> Self {
        Self::status(404)
    }
    fn doc(mut self, d: &'static str) -> Self {
        self.doc = Some(d);
        self
    }
    fn git(e: GitError) -> Self {
        match e {
            GitError::RepoNotFound => Self::not_found(),
            GitError::Unreachable | GitError::Locked => Self::status(503),
            _ => Self::status(500),
        }
    }
    fn render(&self, cfg: &ApiConfig) -> Response {
        #[derive(Serialize)]
        struct Body<'a> {
            message: &'a str,
            #[serde(skip_serializing_if = "Option::is_none")]
            errors: Option<&'a Vec<ErrItem>>,
            documentation_url: String,
            status: String,
        }
        let doc = self.doc.unwrap_or("/rest");
        let documentation_url = if doc.starts_with("http") { doc.to_owned() } else { format!("{}{doc}", cfg.docs_base) };
        let status = StatusCode::from_u16(self.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
        json_response(
            status,
            &Body { message: &self.message, errors: self.errors.as_ref(), documentation_url, status: self.status.to_string() },
        )
    }
}

impl From<ApiError> for Fail {
    fn from(e: ApiError) -> Self {
        Self { status: e.status.as_u16(), message: e.message, errors: None, doc: e.documentation_path }
    }
}

impl From<GitError> for Fail {
    fn from(e: GitError) -> Self {
        Fail::git(e)
    }
}

type Result<T> = std::result::Result<T, Fail>;

async fn respond(cfg: &ApiConfig, work: impl std::future::Future<Output = Result<Response>>) -> Response {
    match work.await {
        Ok(r) => r,
        Err(e) => e.render(cfg),
    }
}

// ---------------------------------------------------------------- shared steps

/// The caller, then `find_repo!` + `control_access`. The legacy read actions
/// (`get_commit`, `get_tree`, `get_blob`, `get_tag`, `list_commits`,
/// `get_contents`) map to `Action::ReadRefs` until the core has finer actions.
/// Hidden is 404.
async fn repo<B: ObjectsBackend>(b: &B, auth: &Authed, headers: &HeaderMap, id: &str) -> Result<RepoInfo> {
    let principal = request::principal(auth, b.authn(), headers)?;
    Ok(request::repo_for(b, &principal, id, Action::ReadRefs).await?)
}

/// `ensure_repo_content!`.
async fn ensure_content<B: ObjectsBackend>(b: &B, repo: &RepoInfo) -> Result<()> {
    if b.refs().list_refs(repo.id, "").await?.is_empty() {
        return Err(Fail::new(409, "Git Repository is empty."));
    }
    Ok(())
}

fn urls<B: ObjectsBackend>(b: &B, repo: &RepoInfo) -> Urls {
    Urls {
        api: b.config().api_base.clone(),
        web: b.web_base(),
        raw: b.raw_base(),
        repo_path: format!("{}/{}", repo.owner_login, repo.name),
        repo_id: repo.id,
    }
}

/// The `api_params` of the `Accept` header: for
/// `application/vnd.gitvault[.version].raw[+json]`, the `raw`.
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

fn has_param(params: &[String], p: &str) -> bool {
    params.iter().any(|x| x == p)
}

fn accept_string(headers: &HeaderMap) -> String {
    headers.get(header::ACCEPT).and_then(|v| v.to_str().ok()).unwrap_or("").to_owned()
}

fn raw_response(content_type: &str, body: Vec<u8>) -> Response {
    let mut res = (StatusCode::OK, body).into_response();
    if let Ok(v) = HeaderValue::from_str(content_type) {
        res.headers_mut().insert(header::CONTENT_TYPE, v);
    }
    res
}

fn ok_json<T: Serialize>(body: &T) -> Response {
    json_response(StatusCode::OK, body)
}

fn positive(q: &HashMap<String, String>, key: &str) -> Option<usize> {
    q.get(key).and_then(|v| v.parse::<usize>().ok()).filter(|&n| n > 0)
}

/// Builds the `Link` header from `(rel, page)` pairs, keeping the other
/// query parameters of the request.
fn link_header(base: &str, path: &str, query: &HashMap<String, String>, rels: &[(&str, usize)]) -> Option<HeaderValue> {
    if rels.is_empty() {
        return None;
    }
    let mut keys: Vec<&String> = query.keys().filter(|k| k.as_str() != "page").collect();
    keys.sort();
    let parts: Vec<String> = rels
        .iter()
        .map(|(rel, page)| {
            let mut q: Vec<String> = keys.iter().map(|k| format!("{}={}", serial::u(k), serial::u(&query[*k]))).collect();
            q.push(format!("page={page}"));
            format!("<{base}{path}?{}>; rel=\"{rel}\"", q.join("&"))
        })
        .collect();
    HeaderValue::from_str(&parts.join(", ")).ok()
}

/// Follows annotated tags to the object they finally point at.
async fn peel<B: ObjectsBackend>(b: &B, repo: RepoId, mut oid: Oid) -> Result<Option<(Oid, ObjectType)>> {
    for _ in 0..8 {
        let Some((ty, _)) = b.objects().object_info(repo, &oid).await? else {
            return Ok(None);
        };
        if ty != ObjectType::Tag {
            return Ok(Some((oid, ty)));
        }
        match b.objects().read_tag(repo, &oid).await? {
            Lookup::Found(t) => oid = t.target,
            _ => return Ok(None),
        }
    }
    Ok(None)
}

// ---------------------------------------------------------------- git data

/// git/get-commit (`app/api/git_commits.rb:9-25`).
pub async fn git_commit<B: ObjectsBackend>(
    State(b): State<Arc<B>>,
    Path((id, commit_id)): Path<(String, String)>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let cfg = b.config().clone();
    respond(&cfg, async {
        let repo = repo(&*b, &auth, &headers, &id).await?;
        ensure_content(&*b, &repo).await?;
        // InvalidObjectId, ObjectMissing and InvalidObject are all 404.
        let oid = Oid::new(&commit_id).ok_or_else(Fail::not_found)?;
        let commit = b.objects().read_commit(repo.id, &oid).await?.found().ok_or_else(Fail::not_found)?;
        Ok(ok_json(&serial::git_commit(&urls(&*b, &repo), &commit)))
    })
    .await
}

/// git/get-tree (`app/api/git_trees.rb:37-91`).
pub async fn git_tree<B: ObjectsBackend>(
    State(b): State<Arc<B>>,
    Path((id, tree_ref)): Path<(String, String)>,
    Query(query): Query<HashMap<String, String>>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let cfg = b.config().clone();
    respond(&cfg, async {
        let repo = repo(&*b, &auth, &headers, &id).await?;
        ensure_content(&*b, &repo).await?;
        let sha = b.objects().resolve(repo.id, &tree_ref).await?.ok_or_else(Fail::not_found)?;
        // Any value, even empty, turns recursion on (`if params[:recursive]`).
        let recursive = query.contains_key("recursive");
        let listing = match b.objects().list_tree(repo.id, &sha, recursive).await? {
            Lookup::Found(l) => l,
            Lookup::Missing => return Err(Fail::not_found()),
            Lookup::WrongType(_) => {
                return Err(Fail::new(422, "Invalid object requested. SHA must identify a commit or a tree.").doc(TREE_DOC))
            }
        };
        if listing.entries.is_empty() {
            return Err(Fail::not_found());
        }
        // The legacy response `sha` is the resolved id, which is the commit
        // when a commit or branch was requested.
        let body = serial::tree(&urls(&*b, &repo), sha.as_str(), &listing.entries, listing.truncated);
        Ok(ok_json(&body))
    })
    .await
}

/// git/get-blob (`app/api/git_blobs.rb:9-31`).
pub async fn git_blob<B: ObjectsBackend>(
    State(b): State<Arc<B>>,
    Path((id, sha)): Path<(String, String)>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let cfg = b.config().clone();
    respond(&cfg, async {
        let repo = repo(&*b, &auth, &headers, &id).await?;
        ensure_content(&*b, &repo).await?;
        // sha_param!(:sha)
        let oid = Oid::new(&sha).filter(|_| sha.len() == 40).ok_or_else(|| Fail::new(422, SHA_MESSAGE))?;
        let blob = b.objects().read_blob(repo.id, &oid, MAX_BLOB_SIZE).await?.found().ok_or_else(Fail::not_found)?;
        if blob.size > MAX_BLOB_SIZE {
            let mut f = Fail::new(
                403,
                "This API returns blobs up to 100 MB in size. The requested blob is too large to fetch via the API, \
                 but you can always clone the repository via Git in order to obtain this blob.",
            )
            .doc("/v3/git/blobs/#get-a-blob");
            f.errors = Some(vec![ErrItem { resource: "Blob", field: "data", code: "too_large" }]);
            return Err(f);
        }
        if has_param(&media_params(&headers), "raw") {
            return Ok(raw_response(raw_content_type(&blob.data), blob.data));
        }
        Ok(ok_json(&serial::blob(&urls(&*b, &repo), oid.as_str(), blob.size, &blob.data)))
    })
    .await
}

/// `Blob#raw_content_type`. Charset detection is reduced to UTF-8 or none.
fn raw_content_type(data: &[u8]) -> &'static str {
    let probe = &data[..data.len().min(8000)];
    if probe.contains(&0) {
        "application/octet-stream"
    } else if std::str::from_utf8(data).is_ok() {
        "text/plain; charset=utf-8"
    } else {
        "text/plain"
    }
}

/// git/get-tag (`app/api/git_tags.rb:9-24`).
pub async fn git_tag<B: ObjectsBackend>(
    State(b): State<Arc<B>>,
    Path((id, tag_id)): Path<(String, String)>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let cfg = b.config().clone();
    respond(&cfg, async {
        let repo = repo(&*b, &auth, &headers, &id).await?;
        ensure_content(&*b, &repo).await?;
        let oid = Oid::new(&tag_id).ok_or_else(Fail::not_found)?;
        let tag = b.objects().read_tag(repo.id, &oid).await?.found().ok_or_else(Fail::not_found)?;
        Ok(ok_json(&serial::tag(&urls(&*b, &repo), &tag)))
    })
    .await
}

// ---------------------------------------------------------------- commits

/// repos/list-commits (`app/api/repository_commits.rb:15-122`).
pub async fn list_commits<B: ObjectsBackend>(
    State(b): State<Arc<B>>,
    Path(id): Path<String>,
    Query(query): Query<HashMap<String, String>>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let cfg = b.config().clone();
    respond(&cfg, async {
        let repo = repo(&*b, &auth, &headers, &id).await?;
        ensure_content(&*b, &repo).await?;
        let mut q = LogQuery {
            path: query.get("path").cloned(),
            since: query.get("since").cloned(),
            until: query.get("until").cloned(),
            author: query.get("author").cloned(),
            committer: query.get("committer").cloned(),
            ..Default::default()
        };
        let present = |k: &str| query.get(k).filter(|v| !v.trim().is_empty()).cloned();
        let start = if let Some(s) = present("last_sha") {
            q.skip = 1;
            s
        } else if let Some(s) = present("sha") {
            s
        } else {
            repo.default_branch.clone()
        };
        let start_oid = b.objects().resolve(repo.id, &start).await?.ok_or_else(Fail::not_found)?;
        let per_page = positive(&query, "per_page").map_or(DEFAULT_PER_PAGE, |n| n.min(MAX_PER_PAGE));
        // `top` (legacy cursor pagination) always reads page 1.
        let legacy_cursor = present("top").is_some();
        let page = if legacy_cursor { 1 } else { positive(&query, "page").unwrap_or(1) };
        q.skip += (page - 1).saturating_mul(per_page);
        q.max_count = per_page;
        let oids = b.objects().log(repo.id, &start_oid, &q).await?;
        let commits = b.objects().read_commits(repo.id, &oids).await?;
        let u = urls(&*b, &repo);
        let mut bodies: Vec<_> = commits.iter().map(|c| serial::repo_commit(&u, c)).collect();
        for body in &mut bodies {
            link_users(&*b, body);
        }

        let mut rels: Vec<(&str, usize)> = Vec::new();
        if !legacy_cursor {
            // A full page may still be the last one: like
            // `set_pagination_headers` (app/api/app/pagination_dependency.rb),
            // next and last appear only before the last page.
            if commits.len() == per_page {
                let total = b.objects().count(repo.id, &start_oid, &LogQuery { skip: 0, max_count: 0, ..q.clone() }).await;
                match total {
                    Ok(total) => {
                        let last = (total as usize).div_ceil(per_page).max(1);
                        if page < last {
                            rels.push(("next", page + 1));
                            rels.push(("last", last));
                        }
                    }
                    // Unknown total: the full page suggests more.
                    Err(_) => rels.push(("next", page + 1)),
                }
            }
            if page > 1 {
                rels.push(("first", 1));
                rels.push(("prev", page - 1));
            }
        }
        let mut res = ok_json(&bodies);
        if let Some(link) = link_header(&cfg.api_base, &format!("/repositories/{id}/commits"), &query, &rels) {
            res.headers_mut().insert(header::LINK, link);
        }
        Ok(res)
    })
    .await
}

/// `find_commit!` (`app/api/finders_dependency.rb:111-128`).
async fn find_commit<B: ObjectsBackend>(b: &B, repo: RepoId, rev: &str) -> Result<Commit> {
    let missing = || Fail::new(422, format!("No commit found for SHA: {rev}")).doc(GET_COMMIT_DOC);
    let oid = b.objects().resolve(repo, rev).await?.ok_or_else(missing)?;
    let (oid, _) = peel(b, repo, oid).await?.ok_or_else(missing)?;
    b.objects().read_commit(repo, &oid).await?.found().ok_or_else(missing)
}

/// repos/get-commit (`app/api/repository_commits.rb:178-249`), JSON and
/// `sha` media types.
pub async fn get_commit<B: ObjectsBackend>(
    State(b): State<Arc<B>>,
    Path((id, commit_ref)): Path<(String, String)>,
    Query(query): Query<HashMap<String, String>>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let cfg = b.config().clone();
    respond(&cfg, async {
        // `commits/*/pulls` and friends are other endpoints (shared::routes).
        if routes::claimed(&commit_ref, routes::COMMIT_SUFFIXES) {
            return Err(Fail::not_found());
        }
        let repo = repo(&*b, &auth, &headers, &id).await?;
        ensure_content(&*b, &repo).await?;
        let commit = find_commit(&*b, repo.id, &commit_ref).await?;
        let media = media_params(&headers);
        if has_param(&media, "sha") {
            return Ok(raw_response(&format!("{}; charset=utf-8", accept_string(&headers)), commit.oid.as_str().as_bytes().to_vec()));
        }
        if has_param(&media, "diff") || has_param(&media, "patch") {
            // Raw diff and patch output is not ported yet.
            return Err(Fail::status(415));
        }
        let per_page = positive(&query, "per_page").map_or(DIFF_PER_PAGE, |n| n.min(DIFF_PER_PAGE));
        let page = positive(&query, "page").unwrap_or(1);
        let diff = b.objects().diff(repo.id, &commit).await?;
        let u = urls(&*b, &repo);
        let mut body = serial::repo_commit(&u, &commit);
        link_users(&*b, &mut body);
        let additions: u64 = diff.iter().map(|d| d.additions).sum();
        let deletions: u64 = diff.iter().map(|d| d.deletions).sum();
        body.stats = Some(serial::Stats { total: additions + deletions, additions, deletions });
        let from = (page - 1).saturating_mul(per_page);
        body.files = Some(diff.iter().skip(from).take(per_page).map(|d| serial::file(&u, &commit, d)).collect());

        let collection = diff.len().min(DIFF_MAX_FILES);
        let last = collection.div_ceil(per_page).max(1);
        let mut rels: Vec<(&str, usize)> = Vec::new();
        if page < last {
            rels.push(("next", page + 1));
            rels.push(("last", last));
        }
        if page > 1 {
            rels.push(("first", 1));
            rels.push(("prev", page - 1));
        }
        let mut res = ok_json(&body);
        if let Some(link) = link_header(&cfg.api_base, &format!("/repositories/{id}/commits/{commit_ref}"), &query, &rels) {
            res.headers_mut().insert(header::LINK, link);
        }
        Ok(res)
    })
    .await
}

// ---------------------------------------------------------------- contents

/// repos/get-content for the repository root.
pub async fn contents_root<B: ObjectsBackend>(
    state: State<Arc<B>>,
    Path(id): Path<String>,
    query: Query<HashMap<String, String>>,
    uri: Uri,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    contents_impl(state, id, String::new(), query, uri, auth, headers).await
}

/// repos/get-content (`app/api/repository_contents.rb:102-110`,
/// `app/api/app/repository_content_helpers.rb:12-125, 181-210`).
pub async fn contents<B: ObjectsBackend>(
    state: State<Arc<B>>,
    Path((id, path)): Path<(String, String)>,
    query: Query<HashMap<String, String>>,
    uri: Uri,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    contents_impl(state, id, path, query, uri, auth, headers).await
}

const CONTENTS_DOC: &str = "/v3/repos/contents/";

async fn contents_impl<B: ObjectsBackend>(
    State(b): State<Arc<B>>,
    id: String,
    path: String,
    Query(query): Query<HashMap<String, String>>,
    uri: Uri,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let cfg = b.config().clone();
    respond(&cfg, async {
        let repo = repo(&*b, &auth, &headers, &id).await?;
        // A path ending in `/` redirects to the path without it.
        if path.ends_with('/') {
            let p = uri.path();
            let location = format!("{}{}", cfg.api_base, &p[..p.len() - 1]);
            let mut res = StatusCode::FOUND.into_response();
            if let Ok(v) = HeaderValue::from_str(&location) {
                res.headers_mut().insert(header::LOCATION, v);
            }
            return Ok(res);
        }
        if b.refs().list_refs(repo.id, "").await?.is_empty() {
            return Err(Fail::new(404, "This repository is empty.").doc("/v3/repos/contents/#get-contents"));
        }
        let ref_name = query.get("ref").filter(|r| !r.is_empty()).cloned().unwrap_or_else(|| repo.default_branch.clone());
        let no_commit = || Fail::new(404, format!("No commit found for the ref {ref_name}")).doc(CONTENTS_DOC);
        let oid = b.objects().resolve(repo.id, &ref_name).await?.ok_or_else(no_commit)?;
        let commit = match peel(&*b, repo.id, oid).await? {
            Some((oid, ObjectType::Commit)) => oid,
            _ => return Err(no_commit()),
        };
        let norm = normalize_path(&path).ok_or_else(Fail::not_found)?;
        let entry = b.objects().entry_at(repo.id, &commit, &norm).await?.ok_or_else(Fail::not_found)?;
        let u = urls(&*b, &repo);
        let ctx = ContentCtx { urls: &u, git_ref: &ref_name };
        let media = media_params(&headers);

        match entry.object_type {
            ObjectType::Tree => {
                let listing = b.objects().list_tree(repo.id, &entry.oid, false).await?.found().ok_or_else(Fail::not_found)?;
                let children: Vec<_> = listing
                    .entries
                    .into_iter()
                    .map(|mut e| {
                        if !norm.is_empty() {
                            e.path = format!("{norm}/{}", e.path);
                        }
                        ctx.entry(&e)
                    })
                    .collect();
                if has_param(&media, "object") {
                    let mut root = ctx.dir(&entry);
                    root.entries = Some(children);
                    return Ok(ok_json(&root));
                }
                Ok(ok_json(&children))
            }
            ObjectType::Commit => {
                let url = submodule_url(&*b, repo.id, &commit, &norm).await?;
                Ok(ok_json(&ctx.submodule(&entry, Some(url))))
            }
            _ => blob_contents(&*b, repo.id, &entry, &ctx, &media, &headers).await,
        }
    })
    .await
}

/// `deliver_blob_contents_spokes!` (`repository_content_helpers.rb:85-125`)
/// and `deliver_too_large_error!` (`repository_contents.rb:529-545`).
async fn blob_contents<B: ObjectsBackend>(
    b: &B,
    repo: RepoId,
    entry: &TreeEntry,
    ctx: &ContentCtx<'_>,
    media: &[String],
    headers: &HeaderMap,
) -> Result<Response> {
    let size = entry.size.unwrap_or(0);
    let html = has_param(media, "html");
    if size > MAX_BLOB_SIZE || (size > RAW_OBJECT_ONLY_BLOB_SIZE && html) {
        let message = if size > RAW_OBJECT_ONLY_BLOB_SIZE && size <= MAX_BLOB_SIZE {
            "Either the raw or object media type must be used for this endpoint for blobs between 1-100 MB. \
             The raw type will return the file contents, and the JSON type will return the file's metadata. Please try \
             again with a valid media type."
        } else {
            "This endpoint can only return blobs smaller than 100 MB in size. The requested blob is too large \
             to fetch via the API, but you can always clone the repository via Git to obtain it."
        };
        let mut f = Fail::new(403, message).doc("/rest/reference/repos#get-repository-content");
        f.errors = Some(vec![ErrItem { resource: "Blob", field: "data", code: "too_large" }]);
        return Err(f);
    }
    if html {
        // Markup rendering is not ported.
        return Err(Fail::status(415));
    }
    let raw = has_param(media, "raw");
    let max_read = if raw { MAX_BLOB_SIZE } else { RAW_OBJECT_ONLY_BLOB_SIZE };
    let blob = b.objects().read_blob(repo, &entry.oid, max_read).await?.found().ok_or_else(Fail::not_found)?;
    if raw {
        return Ok(raw_response(&format!("{}; charset=utf-8", accept_string(headers)), blob.data));
    }
    Ok(ok_json(&ctx.file(entry, Some(&blob.data))))
}

/// `submodule_git_url`: the `url` of the `.gitmodules` section whose `path`
/// matches, at the commit. `None` when absent.
async fn submodule_url<B: ObjectsBackend>(b: &B, repo: RepoId, commit: &Oid, path: &str) -> Result<Option<String>> {
    let Some(e) = b.objects().entry_at(repo, commit, ".gitmodules").await? else {
        return Ok(None);
    };
    let Some(blob) = b.objects().read_blob(repo, &e.oid, RAW_OBJECT_ONLY_BLOB_SIZE).await?.found() else {
        return Ok(None);
    };
    Ok(parse_gitmodules(&String::from_utf8_lossy(&blob.data), path))
}

fn parse_gitmodules(text: &str, want: &str) -> Option<String> {
    let mut cur_path: Option<String> = None;
    let mut cur_url: Option<String> = None;
    let mut found = None;
    let mut flush = |p: &mut Option<String>, u: &mut Option<String>| {
        if p.as_deref() == Some(want) && found.is_none() {
            found = u.take();
        }
        *p = None;
        *u = None;
    };
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            flush(&mut cur_path, &mut cur_url);
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            let v = v.trim().trim_matches('"').to_owned();
            match k.trim() {
                "path" => cur_path = Some(v),
                "url" => cur_url = Some(v),
                _ => {}
            }
        }
    }
    flush(&mut cur_path, &mut cur_url);
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn media_params_parse_vendor_types() {
        let mut h = HeaderMap::new();
        h.insert(header::ACCEPT, HeaderValue::from_static("application/vnd.gitvault.v3.raw+json, text/html"));
        assert_eq!(media_params(&h), ["raw"]);
        h.insert(header::ACCEPT, HeaderValue::from_static("application/vnd.gitvault.object"));
        assert_eq!(media_params(&h), ["object"]);
    }

    #[test]
    fn gitmodules_lookup() {
        let t = "[submodule \"x\"]\n\tpath = lib/x\n\turl = https://example.invalid/x.git\n[submodule \"y\"]\n\tpath = y\n";
        assert_eq!(parse_gitmodules(t, "lib/x").as_deref(), Some("https://example.invalid/x.git"));
        assert_eq!(parse_gitmodules(t, "y"), None);
    }
}
