//! Handlers. Citations are `repository_releases.rb` (RR), `policies.rb` (P)
//! and `release_asset.rb` (RA).

use std::collections::HashMap;
use std::sync::Arc;

use axum::body::{Body, Bytes};
use axum::extract::{Path, Query, RawQuery, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use serde_json::{Map, Value};

use gitvault_api::platform::pagination::{LinkCollection, Paginator};
use gitvault_api::releases::{Release, ReleaseStore};
use gitvault_api::response::{json_response, ApiError};
use gitvault_api::shared::request::{allowed, control_access, find_repo, principal, Authed};
use gitvault_api::Backend;
use gitvault_blobs::{BlobError, BlobStore, DownloadHints, Namespace, PutOptions};
use gitvault_core::auth::{Action, Principal};
use gitvault_core::error::StorageError;
use gitvault_core::ports::RepoInfo;
use gitvault_release_assets::rules::{self, ValidationContext};
use gitvault_release_assets::{
    AssetState, AssetStore, ModelError, ReleaseAsset, DOWNLOAD_EXPIRATION_SECS, MAX_SIZE_EXCLUSIVE,
};

use crate::body::BodySource;
use crate::serial::{asset_body, http_date, validation_failed};
use crate::ReleaseAssetsBackend;

/// The policy endpoint is internal: the default documentation URL.
const DOC_UPLOAD: &str = "/rest";
const DOC_UPDATE: &str = "/rest/releases/assets#update-a-release-asset";
/// `deliver_error 422, errors:` without a documentation URL (RR:421).
const DOC_DELETE: &str = "/rest";

/// A failed step: an `ApiError`, or a ready response (validation bodies).
enum Fail {
    Api(ApiError),
    Response(Response),
}

impl From<ApiError> for Fail {
    fn from(e: ApiError) -> Self {
        Fail::Api(e)
    }
}

type R<T = Response> = Result<T, Fail>;

async fn run<B: ReleaseAssetsBackend>(b: &B, f: impl std::future::Future<Output = R>) -> Response {
    match f.await {
        Ok(r) => r,
        Err(Fail::Api(e)) => e.render(b.api().config()),
        Err(Fail::Response(r)) => r,
    }
}

fn storage(_: StorageError) -> Fail {
    Fail::Api(ApiError::status(500))
}

fn blob_storage(_: BlobError) -> Fail {
    Fail::Api(ApiError::status(500))
}

fn invalid(b: &impl ReleaseAssetsBackend, errors: &[ModelError], doc: &str) -> Fail {
    Fail::Response(validation_failed(b.api().config(), errors, doc))
}

fn invalid_request(errs: &[String]) -> Fail {
    Fail::Api(ApiError::validation(format!("Invalid request.\n\n{}", errs.join("\n"))))
}

/// `ensure_repo_writable!` (archived, then locked).
fn ensure_repo_writable(repo: &RepoInfo) -> R<()> {
    if repo.archived {
        return Err(ApiError::new(403, "Repository was archived so is read-only.").into());
    }
    if repo.locked {
        return Err(ApiError::new(403, "Repository has been locked.").into());
    }
    Ok(())
}

/// `int_id_param!` then a lookup in the repository: 404 on either.
fn parse_id(raw: &str) -> R<u64> {
    raw.parse().map_err(|_| ApiError::not_found().into())
}

async fn find_release<B: ReleaseAssetsBackend>(b: &B, repo: &RepoInfo, raw: &str) -> R<Release> {
    let id = parse_id(raw)?;
    b.releases().get(repo.id, id).await.map_err(storage)?.ok_or_else(|| ApiError::not_found().into())
}

/// `find_repo_and_release_asset` (RR:460) plus the asset's release.
async fn find_asset<B: ReleaseAssetsBackend>(b: &B, repo: &RepoInfo, raw: &str) -> R<(ReleaseAsset, Release)> {
    let id = parse_id(raw)?;
    let asset = b.assets().get(repo.id, id).await.map_err(storage)?.ok_or_else(ApiError::not_found)?;
    let release = b
        .releases()
        .get(repo.id, asset.release_id)
        .await
        .map_err(storage)?
        .ok_or_else(ApiError::not_found)?;
    Ok((asset, release))
}

/// `control_access :get_release, resource: release`: readers see published
/// releases, writers also drafts; anything else is a 404.
fn can_get<B: ReleaseAssetsBackend>(b: &B, p: &Principal, repo: &RepoInfo, r: &Release) -> R<()> {
    control_access(b.api(), p, repo, Action::ReadRefs)?;
    if r.draft && !allowed(b.api(), p, Action::WriteRef, repo.id) {
        return Err(ApiError::not_found().into());
    }
    Ok(())
}

/// `control_access :edit_release` / `:delete_release`: write on the repository.
fn can_edit<B: ReleaseAssetsBackend>(b: &B, p: &Principal, repo: &RepoInfo) -> R<()> {
    control_access(b.api(), p, repo, Action::WriteRef).map_err(Fail::from)
}

fn asset_json<B: ReleaseAssetsBackend>(b: &B, repo: &RepoInfo, r: &Release, a: &ReleaseAsset) -> crate::serial::AssetBody {
    asset_body(b.api().config(), repo, r, a, b.user_json(a.uploader_id))
}

/// `deliver :release_asset_hash, asset, last_modified: ...`.
fn deliver<B: ReleaseAssetsBackend>(b: &B, repo: &RepoInfo, r: &Release, a: &ReleaseAsset, status: StatusCode) -> Response {
    let mut res = json_response(status, &asset_json(b, repo, r, a));
    if let Ok(v) = HeaderValue::from_str(&http_date(a.updated_at)) {
        res.headers_mut().insert(header::LAST_MODIFIED, v);
    }
    res
}

/// Removes a blob no asset row points at any more (`storage_delete_object`,
/// `after_commit on: :destroy`). Failures are not the caller's problem.
async fn release_blob<B: ReleaseAssetsBackend>(b: &B, blob_oid: Option<&str>) {
    if let Some(oid) = blob_oid {
        if let Ok(false) = b.assets().blob_in_use(oid).await {
            let _ = b.blobs().delete(Namespace::ReleaseAssets, oid).await;
        }
    }
}

/// Removes the row a save replaced (`destroy_duplicate`, RA:470).
async fn drop_replaced<B: ReleaseAssetsBackend>(b: &B, replaced: Option<&ReleaseAsset>) {
    if let Some(old) = replaced {
        release_blob(b, old.blob_oid.as_deref()).await;
    }
}

// ------------------------------------------------------------- list

/// repos/list-release-assets (RR:303). Every row of the release
/// (`release.release_assets`), in any state, paginated.
pub async fn list<B: ReleaseAssetsBackend>(
    State(b): State<Arc<B>>,
    Path((id, release_id)): Path<(String, String)>,
    Query(query): Query<HashMap<String, String>>,
    RawQuery(raw): RawQuery,
    authed: Authed,
    headers: HeaderMap,
) -> Response {
    run(&*b, async {
        let p = principal(&authed, b.api().authn(), &headers)?;
        let repo = find_repo(b.api(), &id).await?;
        let release = find_release(&*b, &repo, &release_id).await?;
        can_get(&*b, &p, &repo, &release)?;
        let rows = b.assets().list_for_release(repo.id, release.id).await.map_err(storage)?;
        let mut pager =
            Paginator::new(query.get("page").map(String::as_str), query.get("per_page").map(String::as_str));
        pager.collection_size = Some(rows.len() as u64);
        let body: Vec<_> = rows
            .iter()
            .skip(pager.offset() as usize)
            .take(pager.per_page as usize)
            .map(|a| asset_json(&*b, &repo, &release, a))
            .collect();
        let mut res = json_response(StatusCode::OK, &body);
        let mut links = LinkCollection::new(
            format!("{}/repositories/{}/releases/{}/assets", b.api().config().api_base, id, release_id),
            raw.as_deref(),
        );
        pager.add_links(&mut links, false);
        if let Some(v) = links.to_header() {
            res.headers_mut().insert(header::LINK, v);
        }
        Ok(res)
    })
    .await
}

// ------------------------------------------------------------- get / download

/// `allow_media ReleaseAsset::DOWNLOAD_CONTENT_TYPE` (RR:322): the client
/// asks for the bytes when it accepts `application/octet-stream`.
fn wants_download(headers: &HeaderMap) -> bool {
    headers
        .get_all(header::ACCEPT)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .any(|m| m.split(';').next().unwrap_or("").trim().eq_ignore_ascii_case(rules_download_type()))
}

fn rules_download_type() -> &'static str {
    gitvault_release_assets::DOWNLOAD_CONTENT_TYPE
}

/// repos/get-release-asset (RR:321).
pub async fn get_one<B: ReleaseAssetsBackend>(
    State(b): State<Arc<B>>,
    Path((id, asset_id)): Path<(String, String)>,
    authed: Authed,
    headers: HeaderMap,
) -> Response {
    run(&*b, async {
        let p = principal(&authed, b.api().authn(), &headers)?;
        let repo = find_repo(b.api(), &id).await?;
        let (asset, release) = find_asset(&*b, &repo, &asset_id).await?;
        can_get(&*b, &p, &repo, &release)?;
        if !wants_download(&headers) {
            return Ok(deliver(&*b, &repo, &release, &asset, StatusCode::OK));
        }
        // RR:334
        if matches!(p, Principal::Anonymous) && b.anonymous_release_download_disabled(repo.id) {
            return Err(ApiError::new(401, "Must authenticate to access this API.").into());
        }
        // `asset.download`: count, then redirect to the storage URL.
        b.assets().record_download(repo.id, asset.id).await.map_err(storage)?;
        let Some(oid) = asset.blob_oid.as_deref().filter(|_| asset.uploaded()) else {
            // Legacy redirects to a storage URL that answers 404.
            return Err(ApiError::not_found().into());
        };
        let hints = DownloadHints {
            content_type: rules::storage_download_content_type(&asset).to_owned(),
            content_disposition: rules::served_content_disposition(&asset),
            expires_in: DOWNLOAD_EXPIRATION_SECS,
        };
        if let Some(url) = b.blobs().presigned_url(Namespace::ReleaseAssets, oid, &hints) {
            let mut res = StatusCode::FOUND.into_response();
            let v = HeaderValue::from_str(&url).map_err(|_| ApiError::status(500))?;
            res.headers_mut().insert(header::LOCATION, v);
            return Ok(res);
        }
        let blob = b
            .blobs()
            .open(Namespace::ReleaseAssets, oid)
            .await
            .map_err(blob_storage)?
            .ok_or_else(ApiError::not_found)?;
        let mut res = Response::new(Body::from_stream(blob.body));
        let h = res.headers_mut();
        h.insert(header::CONTENT_TYPE, HeaderValue::from_static(rules::storage_download_content_type(&asset)));
        h.insert(header::CONTENT_LENGTH, HeaderValue::from(blob.size));
        if let Ok(v) = HeaderValue::from_str(&hints.content_disposition) {
            h.insert(header::CONTENT_DISPOSITION, v);
        }
        Ok(res)
    })
    .await
}

// ------------------------------------------------------------- upload

/// repos/upload-release-asset on the uploads host. The checks of the policy
/// endpoint (P:34-90), the model validations (RA:26-39), then the body.
pub async fn upload<B: ReleaseAssetsBackend>(
    State(b): State<Arc<B>>,
    Path((id, release_id)): Path<(String, String)>,
    Query(query): Query<HashMap<String, String>>,
    authed: Authed,
    headers: HeaderMap,
    body: Body,
) -> Response {
    run(&*b, async {
        let p = principal(&authed, b.api().authn(), &headers)?;
        // P:36 `deliver_error!(404) unless logged_in?`
        let Some(uploader_id) = p.actor_id() else { return Err(ApiError::not_found().into()) };
        let repo = find_repo(b.api(), &id).await?;
        let release = find_release(&*b, &repo, &release_id).await?;
        can_edit(&*b, &p, &repo)?;
        if b.release_immutable(&release) {
            return Err(ApiError::validation("Cannot upload assets to an immutable release.").into());
        }
        // `name` is a required query parameter (upload-release-asset.yaml).
        let Some(raw_name) = query.get("name") else {
            return Err(invalid(&*b, &[ModelError::new("name", "can't be blank")], DOC_UPLOAD));
        };
        let declared_size = headers
            .get(header::CONTENT_LENGTH)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.trim().parse::<u64>().ok());
        let now = b.now();
        let mut asset = ReleaseAsset {
            id: 0,
            repo: repo.id,
            release_id: release.id,
            name: rules::sanitize_file_name(raw_name),
            label: query.get("label").cloned(),
            content_type: headers
                .get(header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .unwrap_or("")
                .to_owned(),
            size: declared_size.unwrap_or(0),
            state: AssetState::Starter,
            digest: None,
            blob_oid: None,
            uploader_id,
            downloads: 0,
            created_at: now,
            updated_at: now,
        };
        let siblings = b.assets().list_for_release(repo.id, release.id).await.map_err(storage)?;
        let mut v = rules::validate(
            &mut asset,
            &ValidationContext { creating: true, siblings: &siblings, ..Default::default() },
        );
        if declared_size.is_none() {
            // `validates_numericality_of :size` on nil.
            v.errors.retain(|e| e.field != "size");
            v.errors.push(ModelError::new("size", "is not a number"));
        }
        if !v.ok() {
            return Err(invalid(&*b, &v.errors, DOC_UPLOAD));
        }
        let replaced = v.replacing.and_then(|r| siblings.iter().find(|s| s.id == r));
        // `save_for_policy`: a `starter` row first.
        let starter = match b.assets().insert(asset, v.replacing).await {
            Ok(a) => a,
            // RecordNotUnique: a concurrent upload took the name.
            Err(StorageError::Conflict { .. }) => {
                return Err(invalid(&*b, &[ModelError::new("name", "has already been taken")], DOC_UPLOAD))
            }
            Err(e) => return Err(storage(e)),
        };
        drop_replaced(&*b, replaced).await;

        let opts = PutOptions { max_size: MAX_SIZE_EXCLUSIVE - 1, expected_size: declared_size, expected_oid: None };
        let stored = match b.blobs().put(Namespace::ReleaseAssets, BodySource(body), opts).await {
            Ok(s) => s,
            Err(e) => {
                let _ = b.assets().delete(repo.id, starter.id).await;
                return Err(match e {
                    BlobError::SizeMismatch { .. } | BlobError::TooLarge { .. } => {
                        invalid(&*b, &[ModelError::new("size", "does not match the uploaded content")], DOC_UPLOAD)
                    }
                    BlobError::Source(_) => ApiError::status(400).into(),
                    // "When an upstream failure occurs, you will receive a
                    // 502 Bad Gateway" (upload-release-asset.yaml).
                    _ => ApiError::new(502, "Server Error").into(),
                });
            }
        };
        // `track_uploaded` / `storage_create`: uploaded, with the digest.
        let mut done = starter;
        done.state = AssetState::Uploaded;
        done.digest = Some(format!("sha256:{}", stored.oid));
        done.blob_oid = Some(stored.oid);
        done.size = stored.size;
        done.updated_at = b.now();
        b.assets().update(done.clone(), None).await.map_err(storage)?;
        Ok(deliver(&*b, &repo, &release, &done, StatusCode::CREATED))
    })
    .await
}

// ------------------------------------------------------------- update

fn inspect(v: &Value) -> String {
    match v {
        Value::Null => "nil".into(),
        other => other.to_string(),
    }
}

/// `receive_with_schema("release-asset", "update")` (RR:359): an object or
/// null with string `name`, `label` and `state` (enum `uploaded`), nothing
/// else.
fn update_body(raw: &[u8]) -> R<Map<String, Value>> {
    if raw.iter().all(u8::is_ascii_whitespace) {
        return Ok(Map::new());
    }
    let v: Value = serde_json::from_slice(raw).map_err(|_| ApiError::new(400, "Problems parsing JSON"))?;
    let m = match v {
        Value::Null => return Ok(Map::new()),
        Value::Object(m) => m,
        other => return Err(invalid_request(&[format!("For 'links/0/schema', {} is not an object or null.", inspect(&other))])),
    };
    let mut errs = Vec::new();
    let mut extra: Vec<&String> = m.keys().filter(|k| !matches!(k.as_str(), "name" | "label" | "state")).collect();
    extra.sort();
    match extra.as_slice() {
        [] => {}
        [one] => errs.push(format!("{one:?} is not a permitted key.")),
        many => errs.push(format!(
            "{} are not permitted keys.",
            many.iter().map(|k| format!("{k:?}")).collect::<Vec<_>>().join(", ")
        )),
    }
    for key in ["name", "label", "state"] {
        match m.get(key) {
            None | Some(Value::String(_)) => {}
            Some(v) => errs.push(format!("For 'properties/{key}', {} is not a string.", inspect(v))),
        }
    }
    if let Some(Value::String(s)) = m.get("state") {
        if s != "uploaded" {
            errs.push(format!("For 'properties/state', {s:?} is not a member of [\"uploaded\"]."));
        }
    }
    if errs.is_empty() {
        Ok(m)
    } else {
        Err(invalid_request(&errs))
    }
}

/// repos/update-release-asset (RR:348).
pub async fn update<B: ReleaseAssetsBackend>(
    State(b): State<Arc<B>>,
    Path((id, asset_id)): Path<(String, String)>,
    authed: Authed,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    run(&*b, async {
        let p = principal(&authed, b.api().authn(), &headers)?;
        let repo = find_repo(b.api(), &id).await?;
        let (mut asset, release) = find_asset(&*b, &repo, &asset_id).await?;
        can_edit(&*b, &p, &repo)?;
        ensure_repo_writable(&repo)?;
        let data = update_body(&body)?;

        let previous_name = asset.name.clone();
        let mut edited = false;
        // RR:363 `next unless value = data[key]`.
        if let Some(Value::String(n)) = data.get("name") {
            asset.name = rules::sanitize_file_name(n);
            edited = true;
        }
        if let Some(Value::String(l)) = data.get("label") {
            asset.label = Some(l.clone());
            edited = true;
        }
        // RR:368 `track_uploaded`.
        if asset.state == AssetState::Starter && data.get("state").and_then(Value::as_str) == Some("uploaded") {
            asset.state = AssetState::Uploaded;
            edited = true;
        }
        if !edited {
            return Ok(deliver(&*b, &repo, &release, &asset, StatusCode::OK));
        }
        let siblings = b.assets().list_for_release(repo.id, release.id).await.map_err(storage)?;
        let v = rules::validate(
            &mut asset,
            &ValidationContext {
                creating: false,
                release_immutable: b.release_immutable(&release),
                siblings: &siblings,
                previous_name: Some(&previous_name),
                deletion_candidates: &[],
            },
        );
        if !v.ok() {
            return Err(invalid(&*b, &v.errors, DOC_UPDATE));
        }
        asset.updated_at = b.now();
        match b.assets().update(asset.clone(), v.replacing).await {
            Ok(()) => {}
            Err(StorageError::Conflict { .. }) => {
                return Err(invalid(&*b, &[ModelError::new("name", "has already been taken")], DOC_UPDATE))
            }
            Err(e) => return Err(storage(e)),
        }
        drop_replaced(&*b, v.replacing.and_then(|r| siblings.iter().find(|s| s.id == r))).await;
        Ok(deliver(&*b, &repo, &release, &asset, StatusCode::OK))
    })
    .await
}

// ------------------------------------------------------------- delete

/// repos/delete-release-asset (RR:401). The body is not validated
/// (`skip_validation: true`).
pub async fn delete<B: ReleaseAssetsBackend>(
    State(b): State<Arc<B>>,
    Path((id, asset_id)): Path<(String, String)>,
    authed: Authed,
    headers: HeaderMap,
) -> Response {
    run(&*b, async {
        let p = principal(&authed, b.api().authn(), &headers)?;
        let repo = find_repo(b.api(), &id).await?;
        let (asset, release) = find_asset(&*b, &repo, &asset_id).await?;
        can_edit(&*b, &p, &repo)?;
        ensure_repo_writable(&repo)?;
        // `prevent_destroy_if_release_immutable` (RA:458).
        if b.release_immutable(&release) {
            return Err(invalid(
                &*b,
                &[ModelError::new("base", "Cannot delete asset from an immutable release")],
                DOC_DELETE,
            ));
        }
        b.assets().delete(repo.id, asset.id).await.map_err(storage)?;
        release_blob(&*b, asset.blob_oid.as_deref()).await;
        Ok(StatusCode::NO_CONTENT.into_response())
    })
    .await
}
