//! Release handlers and the model's save path (validations and callbacks of
//! `packages/releases/app/models/release.rb`, in the legacy order).

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, Query, RawQuery, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

use gitvault_core::auth::{Action, Principal};
use gitvault_core::error::{Rejection, ServiceError, StorageError};
use gitvault_core::ports::{RefReader, RepoInfo};
use gitvault_core::refs::{Oid, RefName, UpdateRef};
use gitvault_core::service::write_name_guard;
use gitvault_git::compare::CompareReader;

use super::{Release, ReleaseStore, ReleasesBackend, BODY_CHAR_LIMIT, NAME_MAX_BYTES, UNTAGGED_PREFIX};
use crate::branches::common::{
    allowed, authenticate, control_access, ensure_repo_writable, find_repo, internal, invalid_request,
    opt_string, parse_object, release_node_id, repo_path, respond, service, time, validation_failed,
    web_base, Authed, FieldError, Result, ZERO_OID,
};
use crate::encode::legacy_encode;
use crate::platform::clock::Clock;
use crate::platform::pagination::{LinkCollection, Paginator};
use crate::response::{json_response, ApiError};

const RESOURCE: &str = "Release";
const DOC_CREATE: &str = "/rest/releases/releases#create-a-release";
const DOC_UPDATE: &str = "/rest/releases/releases#update-a-release";

// ------------------------------------------------------------- JSON

/// `release_hash`, without reactions, mentions and discussions. `assets`
/// come from [`ReleasesBackend::assets_json`].
#[derive(Serialize)]
struct ReleaseBody {
    url: String,
    assets_url: String,
    upload_url: String,
    html_url: String,
    id: u64,
    author: Value,
    node_id: String,
    tag_name: String,
    target_commitish: String,
    name: Option<String>,
    draft: bool,
    immutable: bool,
    prerelease: bool,
    created_at: String,
    updated_at: String,
    published_at: Option<String>,
    assets: Vec<Value>,
    tarball_url: Option<String>,
    zipball_url: Option<String>,
    body: Option<String>,
}

async fn release_body<B: ReleasesBackend>(b: &B, repo: &RepoInfo, r: &Release) -> ReleaseBody {
    let assets = b.assets_json(repo, r).await;
    let cfg = b.config();
    let repo_api = format!("{}/repos/{}", cfg.api_base, repo_path(repo));
    let path = format!("/repos/{}/releases/{}", repo_path(repo), r.id);
    let published = r.published();
    ReleaseBody {
        url: format!("{}{path}", cfg.api_base),
        assets_url: format!("{}{path}/assets", cfg.api_base),
        upload_url: format!("{}{path}/assets{{?name,label}}", b.upload_base()),
        html_url: format!(
            "{}/{}/releases/tag/{}",
            web_base(cfg),
            repo_path(repo),
            legacy_encode(&r.tag_name)
        ),
        id: r.id,
        author: b.author_json(r.author_id),
        node_id: release_node_id(repo.id, r.id),
        tag_name: r.exposed_tag_name().to_owned(),
        target_commitish: r.target_commitish.clone().unwrap_or_else(|| repo.default_branch.clone()),
        name: r.name.clone(),
        draft: r.draft,
        immutable: false,
        prerelease: r.prerelease,
        created_at: time(r.created_at as i64),
        updated_at: time(r.updated_at as i64),
        published_at: r.published_at.map(|t| time(t as i64)),
        assets,
        tarball_url: published.then(|| format!("{repo_api}/tarball/{}", r.tag_name)),
        zipball_url: published.then(|| format!("{repo_api}/zipball/{}", r.tag_name)),
        body: r.body.clone(),
    }
}

// ------------------------------------------------------------- ordering

/// Leading `major.minor.patch` numbers of a tag (`v1.2.3` -> 1, 2, 3), as the
/// search index's `version_*` fields.
fn version(tag: &str) -> [Option<u64>; 3] {
    let t = tag.trim_start_matches(|c: char| !c.is_ascii_digit());
    let mut out = [None; 3];
    for (i, part) in t.split('.').take(3).enumerate() {
        let digits: String = part.chars().take_while(char::is_ascii_digit).collect();
        out[i] = digits.parse().ok();
        if digits.len() != part.len() {
            break;
        }
    }
    out
}

/// `ReleaseQuery::DEFAULT_SORT`: draft desc, created_day desc, version desc,
/// prerelease asc, tag desc.
fn sort_releases(rows: &mut [Release]) {
    rows.sort_by(|a, b| {
        b.draft
            .cmp(&a.draft)
            .then((b.created_at / 86_400).cmp(&(a.created_at / 86_400)))
            .then(version(b.exposed_tag_name()).cmp(&version(a.exposed_tag_name())))
            .then(a.prerelease.cmp(&b.prerelease))
            .then(b.exposed_tag_name().cmp(a.exposed_tag_name()))
    });
}

/// `Releases::Public.latest_for_repository`: the stored latest release when
/// still valid, else the first published non-prerelease in index order.
async fn latest_release<B: ReleasesBackend>(b: &B, repo: &RepoInfo) -> Result<Option<Release>> {
    let store = b.releases();
    if let Some(id) = store.latest_id(repo.id).await.map_err(internal)? {
        if let Some(r) = store.get(repo.id, id).await.map_err(internal)? {
            if r.allowed_as_latest() {
                return Ok(Some(r));
            }
        }
    }
    let mut rows: Vec<Release> = store
        .list(repo.id)
        .await
        .map_err(internal)?
        .into_iter()
        .filter(Release::allowed_as_latest)
        .collect();
    sort_releases(&mut rows);
    Ok(rows.into_iter().next())
}

// ------------------------------------------------------------- handlers

async fn ok<B: ReleasesBackend>(b: &B, repo: &RepoInfo, r: &Release, status: StatusCode) -> Response {
    json_response(status, &release_body(b, repo, r).await)
}

/// repos/list-releases (`repository_releases.rb:19`).
pub async fn list<B: ReleasesBackend>(
    State(b): State<Arc<B>>,
    Path(id): Path<String>,
    Query(query): Query<HashMap<String, String>>,
    RawQuery(raw): RawQuery,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let cfg = b.config().clone();
    respond(&cfg, async {
        let principal = authenticate(&*b, &auth, &headers)?;
        let repo = find_repo(&*b, &id).await?;
        control_access(&*b, &principal, &repo, Action::ReadRefs)?;
        let can_list_drafts = allowed(&*b, &principal, Action::WriteRef, repo.id);

        let mut rows: Vec<Release> = b
            .releases()
            .list(repo.id)
            .await
            .map_err(internal)?
            .into_iter()
            .filter(|r| can_list_drafts || !r.draft)
            .collect();
        sort_releases(&mut rows);

        let mut pager =
            Paginator::new(query.get("page").map(String::as_str), query.get("per_page").map(String::as_str));
        pager.collection_size = Some(rows.len() as u64);
        let mut body = Vec::new();
        for r in rows.iter().skip(pager.offset() as usize).take(pager.per_page as usize) {
            body.push(release_body(&*b, &repo, r).await);
        }
        let mut res = json_response(StatusCode::OK, &body);
        let mut links =
            LinkCollection::new(format!("{}/repositories/{}/releases", cfg.api_base, id), raw.as_deref());
        pager.add_links(&mut links, false);
        if let Some(v) = links.to_header() {
            res.headers_mut().insert(header::LINK, v);
        }
        Ok(res)
    })
    .await
}

/// repos/get-latest-release (`repository_releases.rb:48`). Drafts and
/// prereleases are never the latest.
pub async fn latest<B: ReleasesBackend>(
    State(b): State<Arc<B>>,
    Path(id): Path<String>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let cfg = b.config().clone();
    respond(&cfg, async {
        let principal = authenticate(&*b, &auth, &headers)?;
        let repo = find_repo(&*b, &id).await?;
        control_access(&*b, &principal, &repo, Action::ReadRefs)?;
        let r = latest_release(&*b, &repo).await?.ok_or_else(ApiError::not_found)?;
        Ok(ok(&*b, &repo, &r, StatusCode::OK).await)
    })
    .await
}

/// `control_access :get_release`: readers see published releases, writers
/// also drafts.
fn can_get<B: ReleasesBackend>(b: &B, p: &Principal, repo: &RepoInfo, r: &Release) -> Result<()> {
    control_access(b, p, repo, Action::ReadRefs)?;
    if r.draft && !allowed(b, p, Action::WriteRef, repo.id) {
        return Err(ApiError::not_found());
    }
    Ok(())
}

/// repos/get-release-by-tag (`repository_releases.rb:64`). Matches the stored
/// tag name, so a draft is found only by its `untagged-` name.
pub async fn by_tag<B: ReleasesBackend>(
    State(b): State<Arc<B>>,
    Path((id, tag)): Path<(String, String)>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let cfg = b.config().clone();
    respond(&cfg, async {
        let principal = authenticate(&*b, &auth, &headers)?;
        let repo = find_repo(&*b, &id).await?;
        let include_drafts = allowed(&*b, &principal, Action::WriteRef, repo.id);
        let r = b
            .releases()
            .list(repo.id)
            .await
            .map_err(internal)?
            .into_iter()
            .find(|r| r.tag_name == tag && (include_drafts || !r.draft))
            .ok_or_else(ApiError::not_found)?;
        can_get(&*b, &principal, &repo, &r)?;
        Ok(ok(&*b, &repo, &r, StatusCode::OK).await)
    })
    .await
}

/// `int_id_param!` then the release lookup: 404 when either fails.
async fn find_release<B: ReleasesBackend>(b: &B, repo: &RepoInfo, raw: &str) -> Result<Release> {
    let id: u64 = raw.parse().map_err(|_| ApiError::not_found())?;
    b.releases()
        .get(repo.id, id)
        .await
        .map_err(internal)?
        .ok_or_else(ApiError::not_found)
}

/// repos/get-release (`repository_releases.rb:83`).
pub async fn get_one<B: ReleasesBackend>(
    State(b): State<Arc<B>>,
    Path((id, release_id)): Path<(String, String)>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let cfg = b.config().clone();
    respond(&cfg, async {
        let principal = authenticate(&*b, &auth, &headers)?;
        let repo = find_repo(&*b, &id).await?;
        let r = find_release(&*b, &repo, &release_id).await?;
        can_get(&*b, &principal, &repo, &r)?;
        Ok(ok(&*b, &repo, &r, StatusCode::OK).await)
    })
    .await
}

/// repos/delete-release (`repository_releases.rb:102`). The tag stays.
pub async fn delete<B: ReleasesBackend>(
    State(b): State<Arc<B>>,
    Path((id, release_id)): Path<(String, String)>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let cfg = b.config().clone();
    respond(&cfg, async {
        let principal = authenticate(&*b, &auth, &headers)?;
        // receive_with_schema(..., skip_validation: true): the body is ignored.
        let repo = find_repo(&*b, &id).await?;
        let r = find_release(&*b, &repo, &release_id).await?;
        control_access(&*b, &principal, &repo, Action::WriteRef)?;
        ensure_repo_writable(&repo)?;
        // `has_many :release_assets, dependent: :destroy`: assets go first,
        // and a failure keeps the release.
        b.release_deleting(&repo, &r).await.map_err(|e| internal(StorageError::Other(e)))?;
        b.releases().delete(repo.id, r.id).await.map_err(internal)?;
        Ok(StatusCode::NO_CONTENT.into_response())
    })
    .await
}

/// repos/create-release (`repository_releases.rb:248`).
pub async fn create<B: ReleasesBackend>(
    State(b): State<Arc<B>>,
    Path(id): Path<String>,
    auth: Authed,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = b.config().clone();
    respond(&cfg, async {
        let principal = authenticate(&*b, &auth, &headers)?;
        // receive_with_schema("release", "create-legacy").
        let data = parse_object(&body)?;
        if matches!(data.get("tag_name"), None | Some(Value::Null)) {
            return Err(invalid_request("\"tag_name\" wasn't supplied."));
        }
        let params = Params::from_schema(&data)?;
        let repo = find_repo(&*b, &id).await?;
        control_access(&*b, &principal, &repo, Action::WriteRef)?;
        ensure_repo_writable(&repo)?;

        let make_latest = handle_make_latest(&data, None);
        let now = b.clock().now_unix();
        let Some(author_id) = principal.actor_id() else {
            return Err(ApiError::not_found());
        };
        let mut r = Release {
            id: 0,
            repo: repo.id,
            tag_name: String::new(),
            pending_tag: None,
            target_commitish: None,
            name: None,
            body: None,
            draft: false,
            prerelease: false,
            author_id,
            created_at: now,
            updated_at: now,
            published_at: None,
        };
        let mut dirty = Dirty::default();
        params.apply(&mut r, &mut dirty, true);
        match save(&*b, &principal, &repo, None, r, dirty, make_latest).await? {
            Ok(saved) => {
                if data.get("make_latest").and_then(Value::as_str) == Some("legacy") {
                    b.releases().set_latest_id(repo.id, None).await.map_err(internal)?;
                }
                Ok(ok(&*b, &repo, &saved, StatusCode::CREATED).await)
            }
            Err(errors) => Ok(validation_failed(&cfg, &errors, DOC_CREATE)),
        }
    })
    .await
}

/// repos/update-release, PATCH or POST (`repository_releases.rb:197`).
pub async fn update<B: ReleasesBackend>(
    State(b): State<Arc<B>>,
    Path((id, release_id)): Path<(String, String)>,
    auth: Authed,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = b.config().clone();
    respond(&cfg, async {
        let principal = authenticate(&*b, &auth, &headers)?;
        let repo = find_repo(&*b, &id).await?;
        let mut r = find_release(&*b, &repo, &release_id).await?;
        // receive_with_schema("release", "update", skip_validation: true).
        let data = parse_object(&body)?;
        let params = Params::lenient(&data)?;
        control_access(&*b, &principal, &repo, Action::WriteRef)?;
        ensure_repo_writable(&repo)?;

        let make_latest = handle_make_latest(&data, Some(&r));
        let before = r.clone();
        let mut dirty = Dirty::default();
        params.apply(&mut r, &mut dirty, false);
        match save(&*b, &principal, &repo, Some(&before), r, dirty, make_latest).await? {
            Ok(saved) => {
                if data.get("make_latest").and_then(Value::as_str) == Some("legacy") {
                    b.releases().set_latest_id(repo.id, None).await.map_err(internal)?;
                }
                Ok(ok(&*b, &repo, &saved, StatusCode::OK).await)
            }
            Err(errors) => Ok(validation_failed(&cfg, &errors, DOC_UPDATE)),
        }
    })
    .await
}

// ------------------------------------------------------------- parameters

/// The permitted keys: tag_name, name, body, draft, prerelease,
/// target_commitish. `null` values are ignored (`with_params`).
#[derive(Default)]
struct Params {
    tag_name: Option<String>,
    name: Option<String>,
    body: Option<String>,
    draft: Option<bool>,
    prerelease: Option<bool>,
    target_commitish: Option<String>,
}

#[derive(Default)]
struct Dirty {
    tag_name: bool,
    target_commitish: bool,
    name: bool,
    body: bool,
}

/// `ActiveModel::Type::Boolean#cast` for JSON values; `None` for null/"".
fn cast_bool(v: &Value) -> Option<bool> {
    match v {
        Value::Null => None,
        Value::Bool(b) => Some(*b),
        Value::String(s) if s.is_empty() => None,
        Value::String(s) => Some(!matches!(s.as_str(), "0" | "f" | "F" | "false" | "FALSE" | "off" | "OFF")),
        Value::Number(n) => Some(n.as_f64() != Some(0.0)),
        _ => Some(true),
    }
}

fn truthy(v: Option<&Value>) -> bool {
    !matches!(v, None | Some(Value::Null) | Some(Value::Bool(false)))
}

impl Params {
    /// create-legacy schema: strings and booleans by type.
    fn from_schema(d: &Map<String, Value>) -> Result<Self> {
        let boolean = |k: &str| match d.get(k) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::Bool(b)) => Ok(Some(*b)),
            Some(_) => Err(invalid_request(&format!("\"{k}\" must be a boolean."))),
        };
        // Typed but unused here: generate_release_notes, discussion_category_name, make_latest.
        boolean("generate_release_notes")?;
        opt_string(d, "discussion_category_name")?;
        opt_string(d, "make_latest")?;
        Ok(Self {
            tag_name: opt_string(d, "tag_name")?,
            name: opt_string(d, "name")?,
            body: opt_string(d, "body")?,
            draft: boolean("draft")?,
            prerelease: boolean("prerelease")?,
            target_commitish: opt_string(d, "target_commitish")?,
        })
    }

    /// The update schema is not enforced; values are cast the way the
    /// model's setters cast them. Non-string values for string fields are
    /// rejected (legacy would store their `to_s`).
    fn lenient(d: &Map<String, Value>) -> Result<Self> {
        let draft = match d.get("draft") {
            None | Some(Value::Null) => None,
            // `draft=`: strings are `to_i > 0`.
            Some(Value::String(s)) => Some(s.trim().parse::<i64>().unwrap_or(0) > 0),
            Some(v) => cast_bool(v),
        };
        Ok(Self {
            tag_name: opt_string(d, "tag_name")?,
            name: opt_string(d, "name")?,
            body: opt_string(d, "body")?,
            draft,
            prerelease: d.get("prerelease").and_then(cast_bool),
            target_commitish: opt_string(d, "target_commitish")?,
        })
    }

    /// Setter order: `with_params` slices draft first; `Release.create`
    /// assigns tag_name first. Both end in the same state.
    fn apply(self, r: &mut Release, dirty: &mut Dirty, creating: bool) {
        let set_tag = |r: &mut Release, dirty: &mut Dirty, v: String| {
            // `tag_name=`: a published release remembers it as pending.
            if r.published() {
                r.pending_tag = Some(v.clone());
            }
            dirty.tag_name |= r.tag_name != v;
            r.tag_name = v;
        };
        if creating {
            if let Some(v) = self.tag_name.clone() {
                set_tag(r, dirty, v);
            }
        }
        if let Some(d) = self.draft {
            r.draft = d;
        }
        if !creating {
            if let Some(v) = self.tag_name {
                set_tag(r, dirty, v);
            }
        }
        if let Some(v) = self.name {
            dirty.name |= r.name.as_deref() != Some(&v);
            r.name = Some(v);
        }
        if let Some(v) = self.body {
            dirty.body |= r.body.as_deref() != Some(&v);
            r.body = Some(v);
        }
        if let Some(p) = self.prerelease {
            r.prerelease = p;
        }
        if let Some(v) = self.target_commitish {
            // `target_commitish=`: blank is nil.
            let v = (!v.is_empty()).then_some(v);
            dirty.target_commitish |= r.target_commitish != v;
            r.target_commitish = v;
        }
        if creating {
            // The getter writes the default branch into a new record.
            dirty.target_commitish = true;
        }
    }
}

/// `handle_make_latest_param` (`repository_releases.rb:478`).
fn handle_make_latest(d: &Map<String, Value>, release: Option<&Release>) -> bool {
    if d.get("make_latest").and_then(Value::as_str) == Some("legacy")
        || truthy(d.get("draft"))
        || truthy(d.get("prerelease"))
    {
        return false;
    }
    let is_publishing = d.get("draft") == Some(&Value::Bool(false));
    let default = !release.is_some_and(|r| r.published() || r.prerelease || (r.draft && !is_publishing));
    match d.get("make_latest") {
        None => default,
        Some(v) => cast_bool(v).unwrap_or(false),
    }
}

// ------------------------------------------------------------- save

/// `SecureRandom.hex(10)` stand-in: 20 hex characters, unique per process.
fn untagged_name(seed: u64) -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let digest = Sha256::digest(format!("{seed}:{n}:{:p}", &COUNTER).as_bytes());
    let hex: String = digest.iter().take(10).map(|b| format!("{b:02x}")).collect();
    format!("{UNTAGGED_PREFIX}{hex}")
}

/// `repo.heads.find(c)&.target || repo.commits.find(c)`.
async fn target_commit<B: ReleasesBackend>(b: &B, repo: &RepoInfo, commitish: &str) -> Result<Option<Oid>> {
    let qualified = format!("refs/heads/{commitish}");
    let heads = b.refs().list_refs(repo.id, &qualified).await.map_err(internal)?;
    if let Some(h) = heads.iter().find(|r| r.name.as_str() == qualified) {
        return Ok(Some(h.oid.clone()));
    }
    if commitish.len() >= 4 && commitish.len() <= 40 && commitish.bytes().all(|c| c.is_ascii_hexdigit()) {
        return b.compare().resolve_commit(repo.id, commitish).await.map_err(internal);
    }
    Ok(None)
}

async fn tag_exists<B: ReleasesBackend>(b: &B, repo: &RepoInfo, name: &str) -> Result<bool> {
    let qualified = format!("refs/tags/{name}");
    let tags = b.refs().list_refs(repo.id, &qualified).await.map_err(internal)?;
    Ok(tags.iter().any(|r| r.name.as_str() == qualified))
}

fn well_formed(tag: &str) -> bool {
    !tag.is_empty() && RefName::new(&format!("refs/tags/{tag}")).is_ok()
}

/// Validates and stores the release. `Ok(Err(errors))` is a 422 with model
/// errors; `Err` is any other failure.
#[allow(clippy::too_many_arguments)]
async fn save<B: ReleasesBackend>(
    b: &B,
    principal: &Principal,
    repo: &RepoInfo,
    before: Option<&Release>,
    mut r: Release,
    mut dirty: Dirty,
    make_latest: bool,
) -> Result<std::result::Result<Release, Vec<FieldError>>> {
    let mut errors = Vec::new();
    let err = |errors: &mut Vec<FieldError>, field: &'static str, m: &str| {
        errors.push(FieldError::new(RESOURCE, field, m));
    };
    let empty = b.refs().list_refs(repo.id, "").await.map_err(internal)?.is_empty();
    let commitish = r.target_commitish.clone().unwrap_or_else(|| repo.default_branch.clone());

    // before_validation :create_tag_on_publish
    if r.published() {
        if let Some(p) = r.pending_tag.clone().filter(|p| !p.is_empty()) {
            dirty.tag_name |= r.tag_name != p;
            r.tag_name = p;
        }
        if !empty && !r.tag_name.is_empty() {
            let name = r.tag_name.strip_prefix("refs/tags/").unwrap_or(&r.tag_name).to_owned();
            if !tag_exists(b, repo, &name).await? {
                match target_commit(b, repo, &commitish).await? {
                    Some(commit) if well_formed(&name) => {
                        if let Err((field, m)) = create_tag(b, principal, repo, &name, commit).await? {
                            err(&mut errors, field, &m);
                        }
                    }
                    _ => err(&mut errors, "tag_name", "is not a valid tag"),
                }
            }
            if tag_exists(b, repo, &name).await? {
                r.tag_name = name;
            }
        }
    }
    // before_validation :fake_tag_if_draft
    if r.draft {
        if !r.tag_name.is_empty() && !r.tag_name.starts_with(UNTAGGED_PREFIX) {
            r.pending_tag = Some(r.tag_name.clone());
        }
        if !r.tag_name.starts_with(UNTAGGED_PREFIX) {
            r.tag_name = untagged_name(b.clock().now_unix());
            dirty.tag_name = true;
        }
    }

    // validates_presence_of :tag_name
    if r.tag_name.trim().is_empty() {
        err(&mut errors, "tag_name", "can't be blank");
    }
    // validates_uniqueness_of :tag_name, scope: :repository_id
    let others = b.releases().list(repo.id).await.map_err(internal)?;
    if !r.tag_name.is_empty() && others.iter().any(|o| o.id != r.id && o.tag_name == r.tag_name) {
        err(&mut errors, "tag_name", "has already been taken");
    }
    // validate :tag_name_is_well_formed
    if !(r.published() && !dirty.tag_name) && !well_formed(&r.tag_name) {
        err(&mut errors, "tag_name", "is not well-formed");
    }
    // validate :published_releases_are_tagged
    let tagged = r.published() && !r.tag_name.is_empty() && tag_exists(b, repo, &r.tag_name).await?;
    if r.published() {
        if empty {
            err(&mut errors, "base", "Repository is empty.");
        } else if !tagged {
            err(&mut errors, "base", "Published releases must have a valid tag");
        }
    }
    // validate :target_commitish_is_valid
    if !(r.published() && !dirty.target_commitish) {
        let ok = target_commit(b, repo, &commitish).await?.is_some()
            || (r.draft && commitish == repo.default_branch);
        if !ok {
            err(&mut errors, "target_commitish", "is invalid");
        }
    }
    // validates :name, bytesize: { maximum: 1024 }
    if dirty.name && r.name.as_ref().is_some_and(|n| n.len() > NAME_MAX_BYTES) {
        let m = format!("is too long (maximum is {} characters)", NAME_MAX_BYTES / 4);
        err(&mut errors, "name", &m);
    }
    // validates_length_of :body, maximum: BODY_CHAR_LIMIT
    if dirty.body && r.body.as_ref().is_some_and(|t| t.chars().count() > BODY_CHAR_LIMIT) {
        let m = format!("is too long (maximum is {BODY_CHAR_LIMIT} characters)");
        err(&mut errors, "body", &m);
    }
    // validate :valid_for_latest, if: :make_latest
    if make_latest && !r.allowed_as_latest() {
        err(&mut errors, "base", "Latest release cannot be draft or prerelease.");
    }
    if !errors.is_empty() {
        return Ok(Err(errors));
    }

    // before_save :backdate_if_tagged, :set_published_at
    if tagged {
        if let Some(c) = b.compare().resolve_commit(repo.id, &format!("refs/tags/{}", r.tag_name)).await.map_err(internal)? {
            if let Some(s) = b.compare().commit_summaries(repo.id, &[c]).await.map_err(internal)?.first() {
                r.created_at = s.committer.time.max(0) as u64;
            }
        }
    }
    let now = b.clock().now_unix();
    if r.published() {
        let state_changed = before.is_none_or(|p| p.draft);
        if state_changed || r.published_at.is_none() {
            r.published_at = Some(now);
        }
    }
    r.updated_at = now;

    let store = b.releases();
    let saved = if before.is_some() {
        store.update(r.clone()).await.map_err(internal)?;
        r
    } else {
        match store.insert(r).await {
            Ok(saved) => saved,
            // The unique index lost a race with another insert.
            Err(StorageError::Conflict { .. }) => {
                return Ok(Err(vec![FieldError::new(RESOURCE, "tag_name", "has already been taken")]));
            }
            Err(e) => return Err(internal(e)),
        }
    };
    // after_commit :clear_latest_if_no_longer_valid, :set_as_latest
    let latest = store.latest_id(repo.id).await.map_err(internal)?;
    if latest == Some(saved.id) && !saved.allowed_as_latest() {
        store.set_latest_id(repo.id, None).await.map_err(internal)?;
    }
    if make_latest {
        store.set_latest_id(repo.id, Some(saved.id)).await.map_err(internal)?;
    }
    Ok(Ok(saved))
}

/// `Ref#create` for the tag, through the write path. A rejection becomes a
/// model error on `pre_receive`, as in `create_tag_on_publish`.
async fn create_tag<B: ReleasesBackend>(
    b: &B,
    principal: &Principal,
    repo: &RepoInfo,
    name: &str,
    commit: Oid,
) -> Result<std::result::Result<(), (&'static str, String)>> {
    let qualified = format!("refs/tags/{name}");
    if let Err(m) = write_name_guard(&qualified) {
        return Ok(Err(("pre_receive", m)));
    }
    let Ok(ref_name) = RefName::new(&qualified) else {
        return Ok(Err(("tag_name", "is not a valid tag".into())));
    };
    let zero = Oid::new(ZERO_OID).expect("zero oid is valid");
    let cmd = UpdateRef::new(repo.id, ref_name, zero, commit).map_err(|_| ApiError::status(422))?;
    match service(b).update_ref(principal, cmd).await {
        Ok(_) => Ok(Ok(())),
        Err(ServiceError::Rejected(
            Rejection::HookFailed { output: m }
            | Rejection::InvalidName(m)
            | Rejection::ProtectedBranch { message: m }
            | Rejection::RulesetViolation { message: m },
        )) => Ok(Err(("pre_receive", m))),
        // A failure after the git write may have created the tag: retryable.
        Err(e @ ServiceError::Storage(_)) => Err(ApiError::from_service(&e)),
        // `ensure_published_tag` returned false.
        Err(_) => Ok(Err(("tag_name", "is not a valid tag".into()))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_parse_leading_numbers() {
        assert_eq!(version("v1.2.3"), [Some(1), Some(2), Some(3)]);
        assert_eq!(version("release-10.4"), [Some(10), Some(4), None]);
        assert_eq!(version("1.2.3-beta"), [Some(1), Some(2), Some(3)]);
        assert_eq!(version("abc"), [None, None, None]);
    }

    #[test]
    fn make_latest_defaults() {
        let d = |v: Value| v.as_object().unwrap().clone();
        assert!(handle_make_latest(&d(serde_json::json!({})), None));
        assert!(!handle_make_latest(&d(serde_json::json!({"draft": true})), None));
        assert!(!handle_make_latest(&d(serde_json::json!({"make_latest": "legacy"})), None));
        assert!(!handle_make_latest(&d(serde_json::json!({"make_latest": "false"})), None));
        let mut r = Release {
            id: 1,
            repo: gitvault_core::ids::RepoId::new(1).unwrap(),
            tag_name: "v1".into(),
            pending_tag: None,
            target_commitish: None,
            name: None,
            body: None,
            draft: false,
            prerelease: false,
            author_id: 1,
            created_at: 0,
            updated_at: 0,
            published_at: None,
        };
        // Editing a published release does not make it latest by default.
        assert!(!handle_make_latest(&d(serde_json::json!({})), Some(&r)));
        r.draft = true;
        assert!(handle_make_latest(&d(serde_json::json!({"draft": false})), Some(&r)));
    }
}
