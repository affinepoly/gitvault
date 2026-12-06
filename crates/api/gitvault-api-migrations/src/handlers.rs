//! Handlers (`app/api/migrations.rb`, cited by line).

use std::collections::HashMap;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, RawQuery, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};

use gitvault_api::platform::pagination::{LinkCollection, Paginator};
use gitvault_api::shared::node_id::msgpack_uint;
use gitvault_api::shared::request::{principal, Authed};
use gitvault_api::Backend;
use gitvault_core::auth::Principal;
use gitvault_core::error::StorageError;
use gitvault_migrations::migration::{validate_repositories, FileState, RepositoryResolver};
use gitvault_migrations::ports::{ArchiveStorage, MigrationJobs, MigrationRepos, MigrationStore};
use gitvault_migrations::urls::xmlschema;
use gitvault_migrations::{Migration, MigrationEvent, NewMigration, Owner, OwnerKind, StartError, StartSettings};
use gitvault_repos::model::Repository;

use crate::body;
use crate::json::{empty, json, raw_text, Fail, Obj};
use crate::{MigrationsBackend, FORBIDDEN_MESSAGE, PORTER_MAINTENANCE_MESSAGE, SOURCE_IMPORTS_DEPRECATED};

type R<T = Response> = Result<T, Fail>;

fn storage(_: StorageError) -> Fail {
    Fail::status(500)
}

async fn run<B: MigrationsBackend>(b: &B, f: impl std::future::Future<Output = R>) -> Response {
    match f.await {
        Ok(r) => r,
        Err(e) => e.render(b.api().config()),
    }
}

fn forbidden() -> Fail {
    Fail::new(403, FORBIDDEN_MESSAGE)
}

/// `require_authentication!` (`migrations.rb:7`).
fn authenticated<B: MigrationsBackend>(b: &B, authed: &Authed, headers: &HeaderMap) -> R<Principal> {
    let p = principal(authed, b.api().authn(), headers)?;
    if matches!(p, Principal::Anonymous) {
        return Err(Fail::status(401));
    }
    Ok(p)
}

/// `find_org!`.
async fn find_org<B: MigrationsBackend>(b: &B, id: &str) -> R<Owner> {
    let id: u64 = id.parse().map_err(|_| Fail::not_found())?;
    match b.organization(id).await.map_err(storage)? {
        Some(o) if o.kind == OwnerKind::Organization => Ok(o),
        _ => Err(Fail::not_found()),
    }
}

/// `find_owner!` (`migrations.rb:367-374`): the installation's target is
/// refused later by `allow_integrations: false`, so an installation is a 403.
async fn find_owner<B: MigrationsBackend>(b: &B, p: &Principal) -> R<Owner> {
    match p {
        Principal::Actor { id, .. } => b.user(*id).await.map_err(storage)?.ok_or_else(Fail::not_found),
        Principal::Installation { .. } => Err(forbidden()),
        Principal::Anonymous => Err(Fail::status(401)),
    }
}

/// `control_access :migration_export, resource: owner, allow_integrations: false`.
fn export_access<B: MigrationsBackend>(b: &B, p: &Principal, owner: &Owner) -> R<()> {
    if matches!(p, Principal::Installation { .. }) || !b.may_export(p, owner) {
        return Err(forbidden());
    }
    Ok(())
}

/// The scope of a request: the org routes find the organization, the user
/// routes the current user; both then check `:migration_export`.
async fn org_scope<B: MigrationsBackend>(b: &B, a: &Authed, h: &HeaderMap, org_id: &str) -> R<(Principal, Owner)> {
    let p = authenticated(b, a, h)?;
    let owner = find_org(b, org_id).await?;
    export_access(b, &p, &owner)?;
    Ok((p, owner))
}

async fn user_scope<B: MigrationsBackend>(b: &B, a: &Authed, h: &HeaderMap) -> R<(Principal, Owner)> {
    let p = authenticated(b, a, h)?;
    let owner = find_owner(b, &p).await?;
    export_access(b, &p, &owner)?;
    Ok((p, owner))
}

/// `find_migration!`.
async fn find_migration<B: MigrationsBackend>(b: &B, owner: &Owner, id: &str) -> R<Migration> {
    let id: u64 = id.parse().map_err(|_| Fail::not_found())?;
    b.store().get(owner.id, id).await.map_err(storage)?.ok_or_else(Fail::not_found)
}

// ------------------------------------------------------------- serializer

/// `global_id_for(migration)`: `LM_` with template `[:um, user_id, id]`
/// (index 0) or `[:om, org_id, id]` (index 1)
/// (`app/platform/objects/legacy_migration.rb:22-36`).
pub fn migration_node_id(m: &Migration) -> String {
    use base64::Engine as _;
    let mut buf = vec![0x93, if m.owner.kind == OwnerKind::Organization { 0x01 } else { 0x00 }];
    msgpack_uint(&mut buf, m.owner.id);
    msgpack_uint(&mut buf, m.id);
    format!("LM_{}", base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(buf))
}

async fn repositories<B: MigrationsBackend>(b: &B, m: &Migration) -> R<Vec<Repository>> {
    let mut out = Vec::new();
    for id in &m.repository_ids {
        if let Some(r) = b.repos().get(*id).await.map_err(storage)? {
            out.push(r);
        }
    }
    Ok(out)
}

/// `migration_hash` (`migrations_dependency.rb:28-72`).
async fn migration_hash<B: MigrationsBackend>(b: &B, m: &Migration, exclude: &[String]) -> R<Obj> {
    let api = &b.api().config().api_base;
    let path = m.public_path();
    let o = m.options;
    let repos: Vec<Box<serde_json::value::RawValue>> = if exclude.iter().any(|e| e == "repositories") {
        Vec::new()
    } else {
        repositories(b, m).await?.iter().map(|r| raw_text(b.repository_json(r))).collect()
    };
    let mut h = Obj::default()
        .set("id", &m.id)
        .set("node_id", &migration_node_id(m))
        .set_raw("owner", raw_text(b.owner_json(&m.owner)))
        .set("guid", &m.guid)
        .set("state", m.state.name())
        .set("lock_repositories", &o.lock_repositories)
        .set("exclude_metadata", &o.exclude_metadata)
        .set("exclude_git_data", &o.exclude_git_data)
        .set("exclude_attachments", &o.exclude_attachments)
        .set("exclude_releases", &o.exclude_releases)
        .set("exclude_owner_projects", &o.exclude_owner_projects)
        .set("org_metadata_only", &o.org_metadata_only)
        .set("repositories", &repos)
        .set("url", &format!("{api}{path}"));
    if m.has_archive_url() {
        h = h.set("archive_url", &format!("{api}{path}/archive"));
    }
    Ok(h.set("created_at", &xmlschema(m.created_at)).set("updated_at", &xmlschema(m.updated_at)))
}

// ------------------------------------------------------------------ start

struct Resolved(HashMap<String, Repository>, HashMap<String, Repository>);

impl RepositoryResolver for Resolved {
    fn find_for_owner(&self, _owner_id: u64, name: &str) -> Option<Repository> {
        self.0.get(name).cloned()
    }
    fn find_by_name_with_owner(&self, nwo: &str) -> Option<Repository> {
        self.1.get(nwo).cloned()
    }
}

fn start_errors(errors: &[StartError]) -> Vec<Obj> {
    errors
        .iter()
        .map(|e| match e {
            StartError::InvalidValue { index } => {
                let o = Obj::default().set("resource", "Migration").set("field", "repositories");
                match index {
                    Some(i) => o.set("index", i),
                    None => o,
                }
                .set("code", "invalid_value")
            }
            StartError::MissingField => {
                Obj::default().set("resource", "Migration").set("field", "repositories").set("code", "missing_field")
            }
            StartError::BlobStorageUnconfigured => Obj::default()
                .set("resource", "Migration")
                .set("code", "unprocessable")
                .set("message", StartError::BLOB_STORAGE_MESSAGE),
        })
        .collect()
}

/// `POST .../migrations` (`migrations.rb:17-55`, `57-91`).
async fn start<B: MigrationsBackend>(b: &B, p: Principal, owner: Owner, raw_body: &[u8], org: bool) -> R {
    let data = body::start(body::parse(raw_body)?, org)?;
    let mut by_name = HashMap::new();
    let mut by_nwo = HashMap::new();
    if !(data.options.org_metadata_only && !data.repositories.is_empty()) {
        for name in &data.repositories {
            if let Some(r) = b.repos().find_for_owner(owner.id, name).await.map_err(storage)? {
                by_name.insert(name.clone(), r);
            } else if let Some(r) = b.repos().find_by_name_with_owner(name).await.map_err(storage)? {
                by_nwo.insert(name.clone(), r);
            }
        }
    }
    let settings = StartSettings { enterprise: b.settings().enterprise, blob_storage_configured: b.settings().blob_storage_configured };
    let (repos, errors) = validate_repositories(
        &Resolved(by_name, by_nwo),
        &data.repositories,
        &owner,
        data.options.org_metadata_only,
        settings,
    );
    if !errors.is_empty() {
        return Err(Fail::validation(&start_errors(&errors)));
    }
    let m = b
        .store()
        .insert(NewMigration {
            guid: b.new_guid(),
            owner,
            creator_id: p.actor_id().unwrap_or_default(),
            options: data.options,
            repository_ids: repos.iter().map(|r| r.id).collect(),
            now: b.now(),
        })
        .await
        .map_err(storage)?;
    b.jobs().enqueue_export(&m).await.map_err(storage)?;
    Ok(json(StatusCode::CREATED, &migration_hash(b, &m, &data.exclude).await?))
}

pub async fn org_start<B: MigrationsBackend>(State(b): State<Arc<B>>, Path(org_id): Path<String>, a: Authed, h: HeaderMap, raw_body: Bytes) -> Response {
    run(&*b, async {
        let (p, owner) = org_scope(&*b, &a, &h, &org_id).await?;
        start(&*b, p, owner, &raw_body, true).await
    })
    .await
}

pub async fn user_start<B: MigrationsBackend>(State(b): State<Arc<B>>, a: Authed, h: HeaderMap, raw_body: Bytes) -> Response {
    run(&*b, async {
        let (p, owner) = user_scope(&*b, &a, &h).await?;
        start(&*b, p, owner, &raw_body, false).await
    })
    .await
}

// ------------------------------------------------------------- list / get

/// `GET .../migrations` (`migrations.rb:93-116`): newest first, paginated.
async fn list<B: MigrationsBackend>(b: &B, owner: &Owner, path: String, q: Option<&str>) -> R {
    let pairs = body::query_pairs(q);
    let get = |k: &str| pairs.iter().find(|(qk, _)| qk == k).map(|(_, v)| v.as_str());
    let exclude = body::query_exclude(&pairs);
    let all = b.store().list_for_owner(owner.id).await.map_err(storage)?;
    let mut pager = Paginator::new(get("page"), get("per_page"));
    pager.collection_size = Some(all.len() as u64);
    let mut page = Vec::new();
    for m in all.iter().skip(pager.offset() as usize).take(pager.per_page as usize) {
        page.push(migration_hash(b, m, &exclude).await?);
    }
    let mut res = json(StatusCode::OK, &page);
    let mut links = LinkCollection::new(format!("{}{}", b.api().config().api_base, path), q);
    pager.add_links(&mut links, false);
    if let Some(v) = links.to_header() {
        res.headers_mut().insert(header::LINK, v);
    }
    Ok(res)
}

pub async fn org_list<B: MigrationsBackend>(State(b): State<Arc<B>>, Path(org_id): Path<String>, RawQuery(q): RawQuery, a: Authed, h: HeaderMap) -> Response {
    run(&*b, async {
        let (_, owner) = org_scope(&*b, &a, &h, &org_id).await?;
        list(&*b, &owner, format!("/organizations/{org_id}/migrations"), q.as_deref()).await
    })
    .await
}

pub async fn user_list<B: MigrationsBackend>(State(b): State<Arc<B>>, RawQuery(q): RawQuery, a: Authed, h: HeaderMap) -> Response {
    run(&*b, async {
        let (_, owner) = user_scope(&*b, &a, &h).await?;
        list(&*b, &owner, "/user/migrations".into(), q.as_deref()).await
    })
    .await
}

async fn show<B: MigrationsBackend>(b: &B, owner: &Owner, id: &str, q: Option<&str>) -> R {
    let m = find_migration(b, owner, id).await?;
    let exclude = body::query_exclude(&body::query_pairs(q));
    Ok(json(StatusCode::OK, &migration_hash(b, &m, &exclude).await?))
}

pub async fn org_get<B: MigrationsBackend>(State(b): State<Arc<B>>, Path((org_id, mid)): Path<(String, String)>, RawQuery(q): RawQuery, a: Authed, h: HeaderMap) -> Response {
    run(&*b, async {
        let (_, owner) = org_scope(&*b, &a, &h, &org_id).await?;
        show(&*b, &owner, &mid, q.as_deref()).await
    })
    .await
}

pub async fn user_get<B: MigrationsBackend>(State(b): State<Arc<B>>, Path(mid): Path<String>, RawQuery(q): RawQuery, a: Authed, h: HeaderMap) -> Response {
    run(&*b, async {
        let (_, owner) = user_scope(&*b, &a, &h).await?;
        show(&*b, &owner, &mid, q.as_deref()).await
    })
    .await
}

/// `GET .../repositories` (`migrations.rb:130-150`).
async fn repos_of<B: MigrationsBackend>(b: &B, owner: &Owner, id: &str) -> R {
    let m = find_migration(b, owner, id).await?;
    let list: Vec<_> = repositories(b, &m).await?.iter().map(|r| raw_text(b.repository_json(r))).collect();
    Ok(json(StatusCode::OK, &list))
}

pub async fn org_repos<B: MigrationsBackend>(State(b): State<Arc<B>>, Path((org_id, mid)): Path<(String, String)>, a: Authed, h: HeaderMap) -> Response {
    run(&*b, async {
        let (_, owner) = org_scope(&*b, &a, &h, &org_id).await?;
        repos_of(&*b, &owner, &mid).await
    })
    .await
}

pub async fn user_repos<B: MigrationsBackend>(State(b): State<Arc<B>>, Path(mid): Path<String>, a: Authed, h: HeaderMap) -> Response {
    run(&*b, async {
        let (_, owner) = user_scope(&*b, &a, &h).await?;
        repos_of(&*b, &owner, &mid).await
    })
    .await
}

// ---------------------------------------------------------------- archive

/// `GET .../archive` (`migrations.rb:152-174`): count the download, 302.
async fn download<B: MigrationsBackend>(b: &B, p: &Principal, owner: &Owner, id: &str) -> R {
    let m = find_migration(b, owner, id).await?;
    let file = m.file.clone().ok_or_else(Fail::not_found)?;
    b.archives().record_download(&file).await.map_err(storage)?;
    let url = b.archives().download_url(&file, p.actor_id().unwrap_or_default()).await.map_err(storage)?;
    let mut res = StatusCode::FOUND.into_response();
    res.headers_mut().insert(header::LOCATION, HeaderValue::from_str(&url).map_err(|_| Fail::status(500))?);
    Ok(res)
}

pub async fn org_archive<B: MigrationsBackend>(State(b): State<Arc<B>>, Path((org_id, mid)): Path<(String, String)>, a: Authed, h: HeaderMap) -> Response {
    run(&*b, async {
        let (p, owner) = org_scope(&*b, &a, &h, &org_id).await?;
        download(&*b, &p, &owner, &mid).await
    })
    .await
}

pub async fn user_archive<B: MigrationsBackend>(State(b): State<Arc<B>>, Path(mid): Path<String>, a: Authed, h: HeaderMap) -> Response {
    run(&*b, async {
        let (p, owner) = user_scope(&*b, &a, &h).await?;
        download(&*b, &p, &owner, &mid).await
    })
    .await
}

/// Internal `PATCH .../archive` (`migrations.rb:176-207`): an uploader marks
/// the archive uploaded.
pub async fn org_archive_update<B: MigrationsBackend>(State(b): State<Arc<B>>, Path((org_id, mid)): Path<(String, String)>, a: Authed, h: HeaderMap, raw_body: Bytes) -> Response {
    run(&*b, async {
        let p = authenticated(&*b, &a, &h)?;
        let org = find_org(&*b, &org_id).await?;
        if matches!(p, Principal::Installation { .. }) || !b.may_write_migration(&p, &org) {
            return Err(forbidden());
        }
        let mut m = find_migration(&*b, &org, &mid).await?;
        let mut file = m.file.clone().ok_or_else(Fail::not_found)?;
        if m.state.blocks_archive_upload() {
            let msg = format!("Archives cannot be uploaded while the migration is in the {} state", m.state.name());
            return Err(Fail::validation(&[msg]));
        }
        let data = body::parse(&raw_body)?.unwrap_or(serde_json::Value::Null);
        if data.get("state").and_then(|s| s.as_str()) == Some("uploaded") {
            file.state = FileState::Uploaded;
            m.file = Some(file);
            m.fire(MigrationEvent::UploadArchive, b.now()).map_err(|_| Fail::status(500))?;
            b.store().update(&m).await.map_err(storage)?;
            return Ok(json(StatusCode::CREATED, &migration_hash(&*b, &m, &[]).await?));
        }
        Err(Fail {
            documentation_url: Some("Currently, only migration file state can be changed.".into()),
            ..Fail::validation(&Vec::<String>::new())
        })
    })
    .await
}

/// `DELETE .../archive` (`migrations.rb:209-243`): enqueue the file's
/// destruction, 204.
async fn delete_archive<B: MigrationsBackend>(b: &B, owner: &Owner, id: &str) -> R {
    let m = find_migration(b, owner, id).await?;
    if m.file.is_none() {
        return Err(Fail::not_found());
    }
    b.jobs().enqueue_destroy_file(&m).await.map_err(storage)?;
    Ok(empty(StatusCode::NO_CONTENT))
}

pub async fn org_archive_delete<B: MigrationsBackend>(State(b): State<Arc<B>>, Path((org_id, mid)): Path<(String, String)>, a: Authed, h: HeaderMap) -> Response {
    run(&*b, async {
        // `skip_validation: true`: any body is accepted.
        let (_, owner) = org_scope(&*b, &a, &h, &org_id).await?;
        delete_archive(&*b, &owner, &mid).await
    })
    .await
}

pub async fn user_archive_delete<B: MigrationsBackend>(State(b): State<Arc<B>>, Path(mid): Path<String>, a: Authed, h: HeaderMap, raw_body: Bytes) -> Response {
    run(&*b, async {
        authenticated(&*b, &a, &h)?;
        body::empty_object(body::parse(&raw_body)?)?;
        let (_, owner) = user_scope(&*b, &a, &h).await?;
        delete_archive(&*b, &owner, &mid).await
    })
    .await
}

// ----------------------------------------------------------------- unlock

async fn migration_repo<B: MigrationsBackend>(b: &B, m: &Migration, name: &str) -> R<Repository> {
    let lower = name.to_lowercase();
    repositories(b, m).await?.into_iter().find(|r| r.name.to_lowercase() == lower).ok_or_else(Fail::not_found)
}

/// `DELETE /organizations/.../repos/{repo}/lock` (`migrations.rb:245-265`).
pub async fn org_unlock<B: MigrationsBackend>(State(b): State<Arc<B>>, Path((org_id, mid, repo)): Path<(String, String, String)>, a: Authed, h: HeaderMap) -> Response {
    run(&*b, async {
        let p = authenticated(&*b, &a, &h)?;
        let org = find_org(&*b, &org_id).await?;
        if Migration::is_gei_migration_id(&mid) {
            return Err(Fail::new(
                400,
                "You cannot unlock a repository locked by a GitVault Enterprise Importer (GEI) migration using this API. Please contact GitVault Support.",
            ));
        }
        let m = find_migration(&*b, &org, &mid).await?;
        let r = migration_repo(&*b, &m, &repo).await?;
        export_access(&*b, &p, &org)?;
        if b.repos().locked_on_migration(r.id).await.map_err(storage)? {
            b.repos().unlock_excluding_descendants(r.id).await.map_err(storage)?;
        }
        Ok(empty(StatusCode::NO_CONTENT))
    })
    .await
}

/// `DELETE /user/migrations/.../repos/{repo}/lock` (`migrations.rb:267-283`):
/// 404 when the repository is not locked.
pub async fn user_unlock<B: MigrationsBackend>(State(b): State<Arc<B>>, Path((mid, repo)): Path<(String, String)>, a: Authed, h: HeaderMap, raw_body: Bytes) -> Response {
    run(&*b, async {
        let p = authenticated(&*b, &a, &h)?;
        body::empty_object(body::parse(&raw_body)?)?;
        let owner = find_owner(&*b, &p).await?;
        let m = find_migration(&*b, &owner, &mid).await?;
        let r = migration_repo(&*b, &m, &repo).await?;
        if matches!(p, Principal::Installation { .. }) || !b.may_unlock_repo(&p, &r) {
            // The `before` filter set the forbidden message, so private and
            // public repositories both get the 403.
            return Err(forbidden());
        }
        if b.repos().locked_on_migration(r.id).await.map_err(storage)? {
            b.repos().unlock_excluding_descendants(r.id).await.map_err(storage)?;
            Ok(empty(StatusCode::NO_CONTENT))
        } else {
            Err(Fail::not_found())
        }
    })
    .await
}

// ---------------------------------------------------------- source imports

/// Every `porter.rb` route: 404 without Porter, 503 in maintenance, else
/// the deprecation 404 (`porter.rb:9-20`).
pub async fn source_import<B: MigrationsBackend>(State(b): State<Arc<B>>) -> Response {
    let s = b.settings();
    let fail = if !s.porter_available {
        Fail::not_found()
    } else if s.porter_maintenance_mode {
        Fail::new(503, PORTER_MAINTENANCE_MESSAGE)
    } else {
        Fail::new(404, SOURCE_IMPORTS_DEPRECATED)
    };
    fail.render(b.api().config())
}
