//! Handlers for `app/api/repository_pages.rb` (cited as `RP:<line>`).

use std::future::Future;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, RawQuery, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde_json::{Map, Value};

use gitvault_api::platform::pagination::{LinkCollection, Paginator};
use gitvault_api::response::json_response;
use gitvault_api::shared::request::{allowed, find_repo, principal, Authed};
use gitvault_api::Backend;
use gitvault_core::auth::{Action, Credential, Decision, Principal};
use gitvault_core::error::StorageError;
use gitvault_core::ports::RepoInfo;
use gitvault_pages::build::PageBuild;
use gitvault_pages::cname::{self, CnameFacts, CnamePlan, WriteCnameInput};
use gitvault_pages::deployment::{self, check_artifact_url, ArtifactIdError, PageDeployment, DEFAULT_ENVIRONMENT};
use gitvault_pages::domain_name::parent_domain_of;
use gitvault_pages::health::HealthOutcome;
use gitvault_pages::policy::{self, HttpsToggleFacts, PagesError, RepoPagesFacts, UpdateKeys};
use gitvault_pages::ports::*;
use gitvault_pages::protected_domain::covering_domain;
use gitvault_pages::site::{self, BuildType, Page, VALID_SOURCES};
use gitvault_pages::url;

use crate::body;
use crate::serial::{self, Fail, HttpsView, Json, PageView};
use crate::PagesBackend;

type R<T = Response> = Result<T, Fail>;
type St<B> = State<Arc<B>>;

async fn run<B: PagesBackend>(b: &B, f: impl Future<Output = R>) -> Response {
    match f.await {
        Ok(r) => r,
        Err(e) => e.render(b.api().config()),
    }
}

fn storage(_: StorageError) -> Fail {
    Fail::server()
}

fn ok(status: StatusCode, body: &impl serde::Serialize) -> Response {
    json_response(status, body)
}

// ------------------------------------------------------------------- steps

/// The repository from the path. `find_repo!` (RP:168) refuses archived
/// repositories with 409 unless `even_if_archived`.
async fn repo<B: PagesBackend>(b: &B, id: &str, even_if_archived: bool) -> R<RepoInfo> {
    let repo = find_repo(b.api(), id).await?;
    if !even_if_archived && repo.archived {
        return Err(PagesError::Archived.into());
    }
    Ok(repo)
}

/// `control_access` with `repo_pages_reader` / `_writer` / `_admin`. A
/// caller who cannot use the ability gets a 404; a narrowing credential
/// whose user could gets a 403 with the credential's message.
fn authorize<B: PagesBackend>(b: &B, p: &Principal, repo: &RepoInfo, ability: PagesAbility) -> R<()> {
    let d = |p: &Principal, a: PagesAbility| b.pages_decision(p, a, repo.id) == Decision::Allow;
    let can = |p: &Principal| d(p, PagesAbility::Read) && d(p, ability);
    if can(p) {
        return Ok(());
    }
    match p {
        Principal::Actor { id, credential: Credential::Grant(g) } if can(&Principal::actor(*id)) => {
            Err(Fail::new(403, g.0.kind().forbidden_message()))
        }
        Principal::Installation { grant, .. } if d(p, PagesAbility::Read) => {
            Err(Fail::new(403, grant.0.kind().forbidden_message()))
        }
        _ => Err(Fail::not_found()),
    }
}

async fn facts<B: PagesBackend>(b: &B, repo: &RepoInfo) -> R<RepoPagesFacts> {
    b.facts().facts(repo.id).await.map_err(storage)?.ok_or_else(Fail::not_found)
}

async fn page_opt<B: PagesBackend>(b: &B, repo: &RepoInfo) -> R<Option<Page>> {
    b.store().page_for_repo(repo.id).await.map_err(storage)
}

/// `record_or_404(repo.page)`.
async fn page<B: PagesBackend>(b: &B, repo: &RepoInfo) -> R<Page> {
    page_opt(b, repo).await?.ok_or_else(Fail::not_found)
}

fn bte<B: PagesBackend>(b: &B) -> bool {
    b.settings().build_types_enabled()
}

fn pages_branch<B: PagesBackend>(b: &B, f: &RepoPagesFacts, page: Option<&Page>) -> Option<String> {
    site::pages_branch(page, bte(b), f.primary, &f.default_branch)
}

/// `repo.has_gh_pages?` (`repository/pages_dependency.rb:157`).
async fn has_gh_pages<B: PagesBackend>(b: &B, repo: &RepoInfo, f: &RepoPagesFacts, page: Option<&Page>) -> R<bool> {
    match pages_branch(b, f, page) {
        Some(br) => b.files().branch_exists(repo.id, &br).await.map_err(storage),
        None => Ok(false),
    }
}

/// What `Page::CName#validate` looks up (`c_name.rb:117,221`).
async fn cname_facts<B: PagesBackend>(
    b: &B,
    repo: &RepoInfo,
    f: &RepoPagesFacts,
    page_id: u64,
    cname: &str,
) -> R<CnameFacts> {
    let mut out = CnameFacts {
        owner_login: f.url.owner_login.clone(),
        owner_is_org: f.owner_is_org,
        owner_spammy: f.owner_spammy,
        repo_name: repo.name.clone(),
        ..Default::default()
    };
    if cname.trim().is_empty() {
        return Ok(out);
    }
    let alt = match cname.strip_prefix("www.") {
        Some(rest) => rest.to_owned(),
        None => format!("www.{cname}"),
    };
    let candidates = [cname.to_owned(), alt];
    if let Some(owner) = b.store().cname_owner(&candidates, page_id).await.map_err(storage)? {
        out.taken = Some(owner == f.owner_id);
    }
    let names = b.names();
    let parent = parent_domain_of(names, Some(cname));
    let www_parent = if cname.to_lowercase().starts_with("www.") { parent_domain_of(names, parent.as_deref()) } else { None };
    let scope: Vec<String> = [Some(cname.to_owned()), parent, www_parent].into_iter().flatten().collect();
    let protecting = b.domains().protecting(&scope).await.map_err(storage)?;
    out.protected_by_owner = protecting.iter().any(|d| d.owner.id == f.owner_id);
    out.protected_by_anyone = !protecting.is_empty();
    Ok(out)
}

/// `Page#cname_error` for a raw value.
async fn cname_error<B: PagesBackend>(b: &B, repo: &RepoInfo, f: &RepoPagesFacts, page: &Page, raw: &str) -> R<Option<String>> {
    let n = cname::normalize_cname(raw).unwrap_or_default();
    let cf = cname_facts(b, repo, f, page.id, &n).await?;
    Ok(cname::validate(b.settings(), &n, &cf).err().map(|e| e.0))
}

/// `Page#cname_from_blob` (`page.rb:1423`).
async fn cname_from_blob<B: PagesBackend>(b: &B, repo: &RepoInfo, f: &RepoPagesFacts, page: &Page) -> R<Option<String>> {
    if page.ignore_blob_cname(bte(b)) {
        return Ok(page.cname.clone());
    }
    let Some(br) = pages_branch(b, f, Some(page)) else { return Ok(None) };
    let data = b.files().read_file(repo.id, &br, &page.cname_path()).await.map_err(storage)?;
    Ok(data.and_then(|d| cname::normalize_cname(&String::from_utf8_lossy(&d))))
}

async fn certificate<B: PagesBackend>(
    b: &B,
    f: &RepoPagesFacts,
    page: &Page,
) -> R<Option<gitvault_pages::certificate::Certificate>> {
    match url::certificate_domain(b.settings(), page, &f.url) {
        Some(d) => b.certificates().by_domain(&d).await.map_err(storage),
        None => Ok(None),
    }
}

/// The `before_validation` and save callbacks of `Page` (`page.rb:54-62`):
/// `set_cname`, `set_404`, `set_https_redirect`, `set_hsts_max_age`, the
/// source callbacks, then the model validations.
async fn save<B: PagesBackend>(b: &B, repo: &RepoInfo, f: &RepoPagesFacts, page: &mut Page) -> R<()> {
    let s = b.settings();
    let is_new = page.id == 0;
    let branch = pages_branch(b, f, Some(page));
    let ref_exists = match &branch {
        Some(br) => b.files().branch_exists(repo.id, br).await.map_err(storage)?,
        None => false,
    };
    // set_cname (page.rb:1340)
    let c = if !s.custom_cnames {
        None
    } else if !ref_exists {
        page.cname.clone()
    } else {
        cname_from_blob(b, repo, f, page).await?
    };
    let valid = match &c {
        Some(c) => cname_error(b, repo, f, page, c).await?.is_none(),
        None => false,
    };
    if valid {
        let names = b.names();
        page.parent_domain = parent_domain_of(names, c.as_deref());
        page.www_parent_domain = if c.as_deref().is_some_and(|c| c.to_lowercase().starts_with("www.")) {
            parent_domain_of(names, page.parent_domain.as_deref())
        } else {
            None
        };
        page.cname = c;
    } else {
        page.cname = None;
        page.parent_domain = None;
        page.www_parent_domain = None;
    }
    // set_404 (page.rb:1369)
    if let (true, Some(br)) = (ref_exists, &branch) {
        page.four_oh_four = b.files().read_file(repo.id, br, "404.html").await.map_err(storage)?.is_some();
    }
    // set_https_redirect, set_hsts_max_age
    let cert = certificate(b, f, page).await?;
    url::apply_https_callbacks(s, page, &f.url, cert.as_ref(), b.now());
    page.before_save(is_new, bte(b), f.primary, &f.default_branch);

    let errors = page.validation_errors(f.flags.soft_deletion);
    if !errors.is_empty() {
        return Err(Fail::status(422).with_errors(serial::page_validation_errors(&errors)));
    }
    if is_new {
        *page = b.store().insert_page(page.clone()).await.map_err(storage)?;
    } else {
        b.store().update_page(page).await.map_err(storage)?;
    }
    Ok(())
}

/// The context `page_hash` needs.
async fn render_page<B: PagesBackend>(b: &B, repo: &RepoInfo, f: &RepoPagesFacts, page: &Page, status: StatusCode) -> R {
    let s = b.settings();
    let cert = if f.flags.health_check { certificate(b, f, page).await? } else { None };
    let protected = match page.cname.as_deref() {
        Some(c) if cname_error(b, repo, f, page, c).await?.is_none() => {
            let direct = b.domains().find(f.owner_id, c).await.map_err(storage)?;
            let parent = match &page.parent_domain {
                Some(pd) => b.domains().find(f.owner_id, pd).await.map_err(storage)?,
                None => None,
            };
            covering_domain(direct.as_ref(), parent.as_ref()).cloned()
        }
        _ => None,
    };
    let view = PageView {
        source_branch: page.source_branch(f.primary, &f.default_branch),
        html_url: url::url(s, page, &f.url, true),
        enterprise: s.enterprise,
        protected_domain: protected.as_ref(),
        https: f.flags.health_check.then_some(HttpsView { certificate: cert.as_ref() }),
    };
    Ok(ok(status, &serial::page_hash(b.api().config(), repo, page, &view)))
}

fn str_field<'a>(m: &'a Map<String, Value>, k: &str) -> Option<&'a str> {
    m.get(k).and_then(Value::as_str)
}

// ------------------------------------------------------------------- sites

/// repos/get-pages (RP:179).
pub async fn get_site<B: PagesBackend>(State(b): St<B>, a: Authed, h: HeaderMap, Path(id): Path<String>) -> Response {
    run(&*b, async {
        let p = principal(&a, b.api().authn(), &h)?;
        let repo = repo(&*b, &id, true).await?;
        authorize(&*b, &p, &repo, PagesAbility::Read)?;
        let f = facts(&*b, &repo).await?;
        let page = page(&*b, &repo).await?;
        render_page(&*b, &repo, &f, &page, StatusCode::OK).await
    })
    .await
}

/// repos/create-pages-site (RP:195).
pub async fn create_site<B: PagesBackend>(
    State(b): St<B>,
    a: Authed,
    h: HeaderMap,
    Path(id): Path<String>,
    raw: Bytes,
) -> Response {
    run(&*b, async {
        let s = b.settings();
        let p = principal(&a, b.api().authn(), &h)?;
        let repo = repo(&*b, &id, false).await?;
        authorize(&*b, &p, &repo, PagesAbility::Admin)?;
        let f = facts(&*b, &repo).await?;
        let existing = page_opt(&*b, &repo).await?;
        policy::check_create(s, &f, existing.as_ref())?;
        let data = body::create_site(&raw)?;
        let build_type = if s.accepts_build_type() { str_field(&data, "build_type").and_then(BuildType::parse) } else { None };

        let mut page = Page::new(repo.id);
        page.public = policy::initial_visibility(s, &f);
        if build_type == Some(BuildType::Workflow) {
            page.build_type = BuildType::Workflow;
            page.source_ref_name = Some(f.default_branch.clone());
            page.source_subdir = Some("/".into());
            save(&*b, &repo, &f, &mut page).await.map_err(unable_to_save)?;
        } else {
            let src = data.get("source").and_then(Value::as_object);
            let (r, subdir) = site::validate_source_fields(
                src.and_then(|s| str_field(s, "branch")),
                src.and_then(|s| str_field(s, "path")),
                true,
                f.primary,
                &f.default_branch,
            )?;
            let r = r.unwrap_or_default();
            if !b.files().branch_exists(repo.id, &r).await.map_err(storage)? {
                return Err(PagesError::BranchMissing(r).into());
            }
            save(&*b, &repo, &f, &mut page).await.map_err(unable_to_save)?;
            page.set_source(None, build_type, Some(&r), Some(&subdir));
            save(&*b, &repo, &f, &mut page).await.map_err(unable_to_save)?;
        }
        // repo.rebuild_pages(current_user): no build for workflow sites.
        if !page.workflow_build_enabled(bte(&*b)) && has_gh_pages(&*b, &repo, &f, Some(&page)).await? {
            b.builder().rebuild(repo.id, page.id, p.actor_id(), false).await.map_err(storage)?;
        }
        let page = b.store().page_for_repo(repo.id).await.map_err(storage)?.unwrap_or(page);
        render_page(&*b, &repo, &f, &page, StatusCode::CREATED).await
    })
    .await
}

/// `deliver_error!(422, message: "Unable to save", errors: page.errors)`.
fn unable_to_save(f: Fail) -> Fail {
    if f.status == 422 && f.errors.is_some() {
        Fail { message: "Unable to save".into(), ..f }
    } else {
        f
    }
}

/// repos/delete-pages-site (RP:270).
pub async fn delete_site<B: PagesBackend>(
    State(b): St<B>,
    a: Authed,
    h: HeaderMap,
    Path(id): Path<String>,
    raw: Bytes,
) -> Response {
    run(&*b, async {
        let p = principal(&a, b.api().authn(), &h)?;
        let repo = repo(&*b, &id, false).await?;
        authorize(&*b, &p, &repo, PagesAbility::Admin)?;
        let page = page(&*b, &repo).await?;
        body::no_schema(&raw)?;
        let f = facts(&*b, &repo).await?;
        let gh_pages = b.files().branch_exists(repo.id, "gh-pages").await.map_err(storage)?;
        policy::check_delete(&f, gh_pages)?;
        if !b.store().delete_page(page.id).await.map_err(storage)? {
            return Err(Fail::new(422, "Unable to deactivate GitVault pages for this repository."));
        }
        Ok(StatusCode::NO_CONTENT.into_response())
    })
    .await
}

/// repos/update-information-about-pages-site (RP:291).
pub async fn update_site<B: PagesBackend>(
    State(b): St<B>,
    a: Authed,
    h: HeaderMap,
    Path(id): Path<String>,
    raw: Bytes,
) -> Response {
    run(&*b, async {
        let s = b.settings();
        let p = principal(&a, b.api().authn(), &h)?;
        let repo = repo(&*b, &id, false).await?;
        authorize(&*b, &p, &repo, PagesAbility::Admin)?;
        let mut page = page(&*b, &repo).await?;
        let data = body::update_site(&raw)?;
        let f = facts(&*b, &repo).await?;

        let keys = UpdateKeys {
            cname: data.contains_key("cname"),
            build_type: data.contains_key("build_type"),
            source: data.contains_key("source"),
            public: data.get("public").and_then(Value::as_bool),
            https_enforced: data.contains_key("https_enforced"),
        };
        let source = data.get("source").filter(|v| !v.is_null());
        if let Some(Value::String(src)) = source {
            if !VALID_SOURCES.contains(&src.as_str()) {
                return Err(PagesError::InvalidSource.into());
            }
        }
        let mut source_fields = None;
        if let Some(Value::Object(src)) = source {
            source_fields = Some(site::validate_source_fields(
                str_field(src, "branch"),
                str_field(src, "path"),
                false,
                f.primary,
                &f.default_branch,
            )?);
        }
        policy::check_update_visibility(s, &f, &page, &keys)?;
        let requested_cname = str_field(&data, "cname").unwrap_or("").to_owned();
        if keys.cname && !s.custom_cnames {
            return Err(PagesError::CustomDomainsUnavailable.into());
        }
        if keys.cname {
            if let Some(e) = cname_error(&*b, &repo, &f, &page, &requested_cname).await? {
                return Err(PagesError::InvalidCname(e).into());
            }
        }
        policy::check_org_visibility(&f, keys.public)?;

        if keys.https_enforced {
            let now = b.now();
            let cert = certificate(&*b, &f, &page).await?;
            let available = url::https_available(s, &page, &f.url, cert.as_ref(), now);
            let hf = HttpsToggleFacts {
                certificate_present: cert.is_some(),
                certificate_usable: cert.as_ref().is_some_and(|c| c.usable(now)),
                certificate_is_new: cert
                    .as_ref()
                    .is_some_and(|c| c.state == gitvault_pages::certificate::CertificateState::New),
                https_available: available,
                eligible_for_certificate: gitvault_pages::certificate::eligible_for_certificate(
                    s.custom_domain_https,
                    page.cname.as_deref(),
                    page.subdomain.as_deref(),
                    &s.acme_denylist,
                    // The DNS answer is the health checker's; without one, not eligible.
                    |_| false,
                ),
                toggleable: url::https_redirect_toggleable(s, &page, &f.url, cert.as_ref(), now),
            };
            policy::check_https_toggle(s, &f, &hf)?;
            page.https_redirect = data.get("https_enforced").and_then(Value::as_bool).unwrap_or(false);
            b.store().update_page(&page).await.map_err(storage)?;
        }

        let build_type = if s.accepts_build_type() { str_field(&data, "build_type").and_then(BuildType::parse) } else { None };
        match source {
            Some(Value::String(src)) => {
                let (r, d) = match src.as_str() {
                    "master" => ("master", "/"),
                    "master /docs" => ("master", "/docs"),
                    _ => ("gh-pages", "/"),
                };
                page.set_source(None, build_type, Some(r), Some(d));
            }
            Some(Value::Object(_)) => match &source_fields {
                Some((Some(r), d)) => page.set_source(None, build_type, Some(r), Some(d)),
                _ => page.set_source(None, build_type, None, None),
            },
            _ => page.set_source(None, build_type, None, None),
        }
        save(&*b, &repo, &f, &mut page).await?;

        if keys.cname {
            write_cname(&*b, &p, &repo, &f, &mut page, &requested_cname).await?;
        }

        let admin = allowed(b.api(), &p, Action::AdminRepo, repo.id);
        if let Some(v) = policy::visibility_change(s, &f, &page, keys.public, admin)? {
            page.public = v;
            b.store().update_page(&page).await.map_err(storage)?;
        }
        save(&*b, &repo, &f, &mut page).await?;
        Ok(StatusCode::NO_CONTENT.into_response())
    })
    .await
}

/// `Page#write_cname` (`page.rb:805`).
async fn write_cname<B: PagesBackend>(
    b: &B,
    p: &Principal,
    repo: &RepoInfo,
    f: &RepoPagesFacts,
    page: &mut Page,
    requested: &str,
) -> R<()> {
    let ignore = page.ignore_blob_cname(bte(b));
    let branch = pages_branch(b, f, Some(page));
    let ref_exists = match &branch {
        Some(br) => b.files().branch_exists(repo.id, br).await.map_err(storage)?,
        None => false,
    };
    let from_blob = cname_from_blob(b, repo, f, page).await?;
    let file_exists = if ignore {
        page.cname.as_deref().is_some_and(|c| !c.trim().is_empty())
    } else {
        match &branch {
            Some(br) => b.files().read_file(repo.id, br, &page.cname_path()).await.map_err(storage)?.is_some(),
            None => false,
        }
    };
    let plan = cname::plan_write_cname(&WriteCnameInput {
        requested,
        from_blob,
        file_exists,
        column: page.cname.as_deref(),
        no_pages_ref: !ref_exists && page.build_type != BuildType::Workflow,
        disabled_by_plan: page.disabled_by_plan(f.flags.soft_deletion),
        ignore_blob_cname: ignore,
    });
    match plan {
        CnamePlan::Skip => Ok(()),
        CnamePlan::Column(c) => {
            page.cname = c;
            b.store().update_page(page).await.map_err(storage)
        }
        CnamePlan::Commit { op, cname: new } => {
            if let Some(n) = &new {
                if let Some(e) = cname_error(b, repo, f, page, n).await? {
                    return Err(PagesError::InvalidCname(e).into());
                }
            }
            let Some(br) = branch else { return Ok(()) };
            let path = page.cname_path();
            match b.cname_committer().commit(p, repo.id, &br, &path, new.as_deref(), op.message()).await {
                Ok(()) => {}
                Err(CnameCommitError::Protected) => return Err(PagesError::CnameBranchProtected.into()),
                Err(CnameCommitError::Failed(_)) => return Err(Fail::server()),
            }
            // repository.rebuild_pages(committer, skip_build: true) saves the page.
            b.builder().rebuild(repo.id, page.id, p.actor_id(), true).await.map_err(storage)?;
            save(b, repo, f, page).await
        }
    }
}

// ------------------------------------------------------------------ builds

/// repos/request-pages-build (RP:415).
pub async fn request_build<B: PagesBackend>(
    State(b): St<B>,
    a: Authed,
    h: HeaderMap,
    Path(id): Path<String>,
    raw: Bytes,
) -> Response {
    run(&*b, async {
        body::no_schema(&raw)?;
        let p = principal(&a, b.api().authn(), &h)?;
        let repo = repo(&*b, &id, false).await?;
        authorize(&*b, &p, &repo, PagesAbility::Write)?;
        let f = facts(&*b, &repo).await?;
        let existing = page_opt(&*b, &repo).await?;
        if !has_gh_pages(&*b, &repo, &f, existing.as_ref()).await? {
            return Err(PagesError::NoPagesSite(b.settings().developer_help_url.clone()).into());
        }
        if existing.as_ref().is_some_and(|pg| pg.disabled_by_plan(f.flags.soft_deletion)) {
            return Err(PagesError::DisabledByPlan.into());
        }
        // `rebuild_pages`: a site is only created (and a disabled one only
        // rebuilt) for someone who may create it, `can_create_page?`
        // (repository admins); otherwise nothing is queued and the answer
        // is the same.
        let admin = b.pages_decision(&p, PagesAbility::Admin, repo.id) == Decision::Allow;
        let blocked = match &existing {
            None => !admin,
            Some(pg) => pg.deleted_at.is_some() && !admin,
        };
        if blocked {
            let url = serial::repo_url(b.api().config(), &repo, "/pages/builds/latest");
            return Ok(ok(StatusCode::CREATED, &serial::Obj::default().put("status", "queued").put("url", url)));
        }
        let page = match existing {
            Some(pg) => pg,
            None => {
                let mut pg = Page::new(repo.id);
                pg.public = policy::initial_visibility(b.settings(), &f);
                save(&*b, &repo, &f, &mut pg).await?;
                pg
            }
        };
        if f.plan_supports_pages && !page.workflow_build_enabled(bte(&*b)) {
            b.builder().rebuild(repo.id, page.id, p.actor_id(), false).await.map_err(storage)?;
        }
        let url = serial::repo_url(b.api().config(), &repo, "/pages/builds/latest");
        let body = serial::Obj::default().put("status", "queued").put("url", url);
        Ok(ok(StatusCode::CREATED, &body))
    })
    .await
}

fn query_pairs(raw: Option<&str>) -> Vec<(String, String)> {
    raw.unwrap_or("")
        .split('&')
        .filter(|s| !s.is_empty())
        .map(|kv| match kv.split_once('=') {
            Some((k, v)) => (k.to_owned(), v.to_owned()),
            None => (kv.to_owned(), String::new()),
        })
        .collect()
}

fn build_json<B: PagesBackend>(b: &B, repo: &RepoInfo, build: &PageBuild) -> serial::Obj {
    let pusher = build.pusher_id.map_or(Value::Null, |id| b.user_json(id));
    serial::build_hash(b.api().config(), repo, build, pusher)
}

/// repos/list-pages-builds (RP:435).
pub async fn list_builds<B: PagesBackend>(
    State(b): St<B>,
    a: Authed,
    h: HeaderMap,
    Path(id): Path<String>,
    RawQuery(q): RawQuery,
) -> Response {
    run(&*b, async {
        let p = principal(&a, b.api().authn(), &h)?;
        let repo = repo(&*b, &id, false).await?;
        authorize(&*b, &p, &repo, PagesAbility::Read)?;
        let page = page(&*b, &repo).await?;
        let pairs = query_pairs(q.as_deref());
        let get = |k: &str| pairs.iter().find(|(qk, _)| qk == k).map(|(_, v)| v.as_str());
        let mut pager = Paginator::new(get("page"), get("per_page"));
        let (builds, total) = b.store().list_builds(page.id, pager.offset(), pager.per_page).await.map_err(storage)?;
        pager.collection_size = Some(total);
        let list: Vec<Json> = builds.iter().map(|x| Json::O(build_json(&*b, &repo, x))).collect();
        let mut res = ok(StatusCode::OK, &list);
        let path = format!("/repositories/{}/pages/builds", repo.id.get());
        let mut links = LinkCollection::new(format!("{}{}", b.api().config().api_base, path), q.as_deref());
        pager.add_links(&mut links, false);
        if let Some(v) = links.to_header() {
            res.headers_mut().insert(header::LINK, v);
        }
        Ok(res)
    })
    .await
}

/// repos/get-latest-pages-build (RP:459).
pub async fn latest_build<B: PagesBackend>(State(b): St<B>, a: Authed, h: HeaderMap, Path(id): Path<String>) -> Response {
    run(&*b, async {
        let p = principal(&a, b.api().authn(), &h)?;
        let repo = repo(&*b, &id, false).await?;
        authorize(&*b, &p, &repo, PagesAbility::Read)?;
        let page = page(&*b, &repo).await?;
        let (builds, _) = b.store().list_builds(page.id, 0, 1).await.map_err(storage)?;
        let build = builds.into_iter().next().ok_or_else(Fail::not_found)?;
        Ok(ok(StatusCode::OK, &build_json(&*b, &repo, &build)))
    })
    .await
}

/// repos/get-pages-build (RP:472).
pub async fn get_build<B: PagesBackend>(
    State(b): St<B>,
    a: Authed,
    h: HeaderMap,
    Path((id, build_id)): Path<(String, String)>,
) -> Response {
    run(&*b, async {
        let p = principal(&a, b.api().authn(), &h)?;
        let repo = repo(&*b, &id, false).await?;
        authorize(&*b, &p, &repo, PagesAbility::Read)?;
        let page = page(&*b, &repo).await?;
        // int_id_param!: anything but a positive integer is a 404.
        let bid = build_id.parse::<u64>().ok().filter(|n| *n > 0).ok_or_else(Fail::not_found)?;
        let build = b.store().get_build(page.id, bid).await.map_err(storage)?.ok_or_else(Fail::not_found)?;
        Ok(ok(StatusCode::OK, &build_json(&*b, &repo, &build)))
    })
    .await
}

// ------------------------------------------------------------------ health

/// repos/get-pages-health-check (RP:485).
pub async fn health<B: PagesBackend>(State(b): St<B>, a: Authed, h: HeaderMap, Path(id): Path<String>) -> Response {
    run(&*b, async {
        let p = principal(&a, b.api().authn(), &h)?;
        let repo = repo(&*b, &id, true).await?;
        authorize(&*b, &p, &repo, PagesAbility::Admin)?;
        let f = facts(&*b, &repo).await?;
        if !f.flags.health_check {
            return Err(Fail::not_found());
        }
        let page = page(&*b, &repo).await?;
        if !b.settings().custom_cnames {
            return Err(PagesError::CustomDomainsUnavailable.into());
        }
        let Some(c) = page.cname.as_deref().filter(|c| !c.trim().is_empty()) else {
            return Err(PagesError::NoCname.into());
        };
        match b.health().check(page.id, c).await.map_err(storage)? {
            HealthOutcome::Ready(r) => Ok(ok(StatusCode::OK, &serial::health_hash(&r))),
            HealthOutcome::Queued => Ok(StatusCode::ACCEPTED.into_response()),
        }
    })
    .await
}

// ------------------------------------------------------------- deployments

/// The first steps of every deployment route: `find_repo!`, then a 404
/// unless `pages_build_actions_enabled?`, then `control_access`.
async fn deployment_scope<B: PagesBackend>(
    b: &B,
    a: &Authed,
    h: &HeaderMap,
    id: &str,
    even_if_archived: bool,
    ability: PagesAbility,
) -> R<(Principal, RepoInfo, Option<Page>)> {
    let p = principal(a, b.api().authn(), h)?;
    let repo = repo(b, id, even_if_archived).await?;
    let page = page_opt(b, &repo).await?;
    if !b.settings().build_actions_enabled(page.is_some()) {
        return Err(Fail::not_found());
    }
    authorize(b, &p, &repo, ability)?;
    Ok((p, repo, page))
}

const MISSING_ENVIRONMENT: &str = "Missing environment. Ensure your workflow's deployment job has an environment. Example:\njobs:\n  deploy:\n    environment:\n      name: gitvault-pages\n";

/// `valid_deployment_branch?` (RP:1072).
async fn valid_deployment_branch<B: PagesBackend>(
    b: &B,
    repo: &RepoInfo,
    source_branch: &str,
    claims: &OidcClaims,
) -> R<bool> {
    match b.actions().environment_has_gates(repo.id, claims.environment_node_id.as_deref()).await {
        Err(EnvironmentError::Missing) => Err(Fail::new(400, MISSING_ENVIRONMENT)),
        Err(EnvironmentError::NotEnvironment) => Err(Fail::new(500, "Invalid environment node id")),
        Ok(true) => Ok(true),
        Ok(false) => Ok(claims.ref_name == format!("refs/heads/{source_branch}")),
    }
}

/// The artifact checks shared by both deployment variants (RP:533-539).
async fn check_artifact<B: PagesBackend>(b: &B, repo: &RepoInfo, data: &Map<String, Value>) -> R<()> {
    let s = b.settings();
    let present = |k: &str| match data.get(k) {
        None | Some(Value::Null) => false,
        Some(Value::String(v)) => !v.trim().is_empty(),
        Some(_) => true,
    };
    if s.actions_results_core && present("artifact_id") {
        let id = match &data["artifact_id"] {
            Value::String(v) => v.clone(),
            other => other.to_string(),
        };
        let err = if s.enterprise {
            Some(ArtifactIdError::Unsupported)
        } else {
            match b.actions().artifact(repo.id, &id).await {
                None => Some(ArtifactIdError::NotFound),
                Some(false) => Some(ArtifactIdError::WrongType),
                Some(true) => None,
            }
        };
        if let Some(e) = err {
            return Err(Fail::new(400, e.message()));
        }
        return Ok(());
    }
    if present("artifact_url") {
        let raw = str_field(data, "artifact_url");
        let url = check_artifact_url(raw, s.enterprise, &s.host_name).map_err(|e| Fail::new(400, e.message()))?;
        match b.deployer().validate_url(&url, repo.id).await {
            Ok(true) => return Ok(()),
            _ => return Err(Fail::new(400, "Invalid artifact url")),
        }
    }
    Err(Fail::new(
        400,
        "Missing both fields `artifact_id` and `artifact_url`. At least one is required to create a deployment.",
    ))
}

async fn create_or_find_deployment<B: PagesBackend>(b: &B, page: &Page, ref_name: &str) -> R<PageDeployment> {
    if let Some(d) = b.store().deployment_for_ref(page.id, ref_name).await.map_err(storage)? {
        return Ok(d);
    }
    let d = PageDeployment {
        id: 0,
        page_id: page.id,
        ref_name: ref_name.to_owned(),
        token: String::new(),
        revision: None,
        check_run_id: None,
        updated_at: b.now(),
    };
    b.store().insert_deployment(d).await.map_err(storage)
}

/// repos/create-pages-deployment and the unreleased legacy route (RP:807-836).
pub async fn create_deployment<B: PagesBackend>(
    State(b): St<B>,
    a: Authed,
    h: HeaderMap,
    Path(id): Path<String>,
    raw: Bytes,
) -> Response {
    run(&*b, async {
        let (p, repo, page) = deployment_scope(&*b, &a, &h, &id, false, PagesAbility::Write).await?;
        let _ = p;
        let f = facts(&*b, &repo).await?;
        create_deployment_common(&*b, &repo, &f, page, &raw).await
    })
    .await
}

/// `create_deployment_common` (RP:666) and, with deployment id tracking,
/// `create_deployment_common_deployment_id` (RP:519).
async fn create_deployment_common<B: PagesBackend>(
    b: &B,
    repo: &RepoInfo,
    f: &RepoPagesFacts,
    page: Option<Page>,
    raw: &[u8],
) -> R {
    let s = b.settings();
    let tracking = f.flags.deployment_id_tracking;
    let page = page.ok_or_else(Fail::not_found)?;
    if page.disabled_by_plan(f.flags.soft_deletion) {
        return Err(if tracking { PagesError::DisabledByPlan.into() } else { Fail::status(422) });
    }
    let data = body::create_deployment(raw)?;
    let preview = data.get("preview").and_then(Value::as_bool).unwrap_or(false) && f.flags.preview_deployments;
    check_artifact(b, repo, &data).await?;

    let pages_build_version = str_field(&data, "pages_build_version").unwrap_or("").to_owned();
    if !b.files().commit_exists(repo.id, &pages_build_version).await.map_err(storage)? {
        return Err(Fail::not_found());
    }
    let source_branch = page.source_branch(f.primary, &f.default_branch);
    let mut ref_name = source_branch.clone();
    let mut deployment_id = pages_build_version.clone();
    let mut deployment = None;
    if s.build_actions_enabled(true) {
        let claims = match b.actions().validate_oidc(str_field(&data, "oidc_token"), repo.id).await {
            Ok(c) => c,
            Err(e) => {
                return Err(Fail::new(
                    400,
                    format!("Invalid actions OIDC token due to {e}, validate around {}.", b.now()),
                ))
            }
        };
        if preview || page.workflow_build_enabled(bte(b)) {
            ref_name = claims.ref_name.clone();
        }
        if let Some(r) = ref_name.strip_prefix("refs/heads/") {
            ref_name = r.to_owned();
        }
        if preview {
            if !tracking {
                deployment_id = claims.sha.clone();
            }
            if claims.event_name == "pull_request_target" {
                if let Some((merge_ref, head_sha)) = b.actions().pull_request_target(repo.id, &claims.run_id).await {
                    ref_name = merge_ref;
                    if !tracking {
                        deployment_id = head_sha;
                    }
                }
            }
        }
        if page.build_type != BuildType::Workflow && !valid_deployment_branch(b, repo, &source_branch, &claims).await? {
            return Err(Fail::new(
                400,
                format!(
                    "Invalid deployment branch and no branch protection rules set in the environment. Deployments are only allowed from {source_branch}"
                ),
            ));
        }
        let mut d = create_or_find_deployment(b, &page, &ref_name).await?;
        d.check_run_id = claims.run_id.parse().ok();
        b.store().update_deployment(&d).await.map_err(storage)?;
        deployment = Some(d);
    } else if tracking {
        deployment = Some(create_or_find_deployment(b, &page, &ref_name).await?);
    }

    let numeric_id = if tracking { deployment.as_ref().map(|d| d.id) } else { None };
    if let Some(n) = numeric_id {
        deployment_id = n.to_string();
    }
    let ongoing = match b.deployer().request_deployment(&deployment_id, repo.id, &ref_name).await {
        Ok(o) => o,
        Err(_) if tracking => return Err(Fail::new(500, "Could not find deployment")),
        Err(_) => return Err(Fail::server()),
    };
    if ongoing != deployment_id {
        return Err(Fail::new(
            400,
            format!(
                "Deployment request failed for {deployment_id} due to in progress deployment. Please cancel {ongoing} first or wait for it to complete."
            ),
        ));
    }
    let artifact_id = if s.actions_results_core {
        data.get("artifact_id").filter(|v| !v.is_null()).map(|v| match v {
            Value::String(x) => x.clone(),
            other => other.to_string(),
        })
    } else {
        None
    };
    let queue = if repo.owner_login == "paper-spa" && !s.enterprise { "pages-deployer-review-lab" } else { "pages-deployer" };
    let payload = DeployPayload {
        page_id: page.id,
        artifact_url: str_field(&data, "artifact_url").map(str::to_owned),
        artifact_id,
        environment: str_field(&data, "environment").unwrap_or(DEFAULT_ENVIRONMENT).to_owned(),
        pages_build_version: if tracking { pages_build_version.clone() } else { deployment_id.clone() },
        deployment_id: numeric_id,
        repo_id: repo.id.get(),
        owner_id: f.owner_id,
        ref_name: ref_name.clone(),
        preview,
        queue: queue.into(),
    };
    b.deployer().enqueue(payload).await.map_err(|_| Fail::server())?;
    if b.deployer().update_status(&deployment_id, repo.id, deployment::DEPLOYMENT_QUEUED).await.is_err() {
        return Err(if tracking { Fail::new(500, "Could not update the status of the environment") } else { Fail::server() });
    }

    let page_url = url::url(s, &page, &f.url, true);
    let preview_url = match (&deployment, preview) {
        (Some(d), true) => deployment::preview_url(url::scheme(s, &page, true), &f.url.owner_login, &d.token, page.id),
        _ => String::new(),
    };
    let id_value = match numeric_id {
        Some(n) => Value::from(n),
        None => Value::String(deployment_id.clone()),
    };
    Ok(ok(StatusCode::OK, &serial::deployment_hash(b.api().config(), repo, id_value, &page_url, &preview_url)))
}

/// repos/get-pages-deployment and the unreleased status route (RP:839-890).
pub async fn get_deployment<B: PagesBackend>(
    State(b): St<B>,
    a: Authed,
    h: HeaderMap,
    Path((id, deployment_id)): Path<(String, String)>,
) -> Response {
    run(&*b, async {
        let (_, repo, page) = deployment_scope(&*b, &a, &h, &id, true, PagesAbility::Read).await?;
        let page = page.ok_or_else(Fail::not_found)?;
        let f = facts(&*b, &repo).await?;
        let found = if f.flags.deployment_id_tracking {
            match deployment_id.parse::<u64>() {
                Ok(n) => b.store().deployment_by_id(page.id, n).await.map_err(storage)?.filter(|d| d.revision.is_some()),
                Err(_) => None,
            }
        } else {
            b.store().deployment_by_revision(page.id, &deployment_id).await.map_err(storage)?
        };
        if found.is_some() {
            return Ok(ok(StatusCode::OK, &serial::deployment_status_hash("succeed")));
        }
        let status = b.deployer().get_status(&deployment_id, repo.id, f.owner_id).await.map_err(|_| Fail::server())?;
        let code = if status == "not_found" { StatusCode::NOT_FOUND } else { StatusCode::OK };
        Ok(ok(code, &serial::deployment_status_hash(&status)))
    })
    .await
}

/// `Page#fail_build` (`page.rb:1177`): the latest build fails.
async fn fail_build<B: PagesBackend>(b: &B, page: &Page) -> R<()> {
    let (builds, _) = b.store().list_builds(page.id, 0, 1).await.map_err(storage)?;
    if let Some(mut build) = builds.into_iter().next() {
        let elapsed = (b.now() - build.updated_at).max(0) * 1000;
        build.fail(PageBuild::CANCELLED_MESSAGE, elapsed, b.now());
        b.store().update_build(&build).await.map_err(storage)?;
    }
    Ok(())
}

/// repos/cancel-pages-deployment and the unreleased cancel route (RP:893-977).
pub async fn cancel_deployment<B: PagesBackend>(
    State(b): St<B>,
    a: Authed,
    h: HeaderMap,
    Path((id, deployment_id)): Path<(String, String)>,
) -> Response {
    run(&*b, async {
        let (_, repo, page) = deployment_scope(&*b, &a, &h, &id, false, PagesAbility::Write).await?;
        let page = page.ok_or_else(Fail::not_found)?;
        let f = facts(&*b, &repo).await?;
        let source_branch = page.source_branch(f.primary, &f.default_branch);
        let deployer = b.deployer();
        if f.flags.deployment_id_tracking {
            let tip = b.files().branch_tip(repo.id, &source_branch).await.map_err(storage)?.unwrap_or_default();
            if !b.files().commit_exists(repo.id, &tip).await.map_err(storage)? {
                return Err(Fail::not_found());
            }
            if deployer.update_status(&deployment_id, repo.id, deployment::DEPLOYMENT_CANCELLED).await.is_err() {
                return Err(Fail::new(404, "Invalid deployment id"));
            }
        } else {
            if !b.files().commit_exists(repo.id, &deployment_id).await.map_err(storage)? {
                return Err(Fail::not_found());
            }
            deployer
                .update_status(&deployment_id, repo.id, deployment::DEPLOYMENT_CANCELLED)
                .await
                .map_err(|_| Fail::server())?;
        }
        let current = b.store().deployment_for_ref(page.id, &source_branch).await.map_err(storage)?;
        if current.and_then(|d| d.revision).as_deref() == Some(deployment_id.as_str()) {
            deployer.clear_status(&deployment_id, repo.id).await.map_err(|_| Fail::server())?;
            return Err(Fail::new(400, format!("Unable to cancel deployment {deployment_id} as it's finished.")));
        }
        fail_build(&*b, &page).await?;
        Ok(StatusCode::NO_CONTENT.into_response())
    })
    .await
}
