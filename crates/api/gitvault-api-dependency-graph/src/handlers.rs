//! Handlers. Citations: `repository_dependency_graph.rb` (G),
//! `repository_dependency_graph_sbom.rb` (S), `repository_dependency_graph_diff.rb` (D),
//! `app/helpers/dependency_review_helper.rb` (H).

use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, RawQuery, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use base64::Engine;
use serde::Serialize;

use gitvault_api::platform::pagination::{LinkCollection, Paginator};
use gitvault_api::response::{json_response, ApiError};
use gitvault_api::shared::request::{allowed, control_access, find_repo, principal, Authed};
use gitvault_api::shared::time::xmlschema;
use gitvault_api::Backend;
use gitvault_core::auth::{Action, Credential, Principal};
use gitvault_core::ports::RepoInfo;
use gitvault_dependency_graph::manifest_path::recognized_path;
use gitvault_dependency_graph::ports::*;
use gitvault_dependency_graph::review::{range_ids, review};
use gitvault_dependency_graph::snapshot::parse_submission;
use gitvault_dependency_graph::time::httpdate;

use crate::{DependencyGraphBackend, RepoGit};

type R<T = Response> = Result<T, ApiError>;

async fn run<B: DependencyGraphBackend>(b: &B, f: impl std::future::Future<Output = R>) -> Response {
    match f.await {
        Ok(r) => r,
        Err(e) => e.render(b.api().config()),
    }
}

fn raw_json(status: StatusCode, body: String) -> Response {
    let mut res = (status, body).into_response();
    res.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static("application/json; charset=utf-8"));
    res
}

fn repo_ref<B: DependencyGraphBackend>(b: &B, repo: &RepoInfo) -> RepoRef {
    let facts = b.repo_facts(repo.id);
    RepoRef {
        id: repo.id.get(),
        nwo: format!("{}/{}", repo.owner_login, repo.name),
        owner_id: facts.owner_id,
        public: facts.public,
    }
}

/// `control_access` for an ability beyond read: a credential that is what
/// is missing is a 403 with its message (`set_forbidden_message`), anything
/// else the 404 that hides the repository (`authorization.rb:422`).
fn write_access<B: Backend>(api: &B, p: &Principal, repo: &RepoInfo, action: Action) -> R<()> {
    if allowed(api, p, Action::ReadRefs, repo.id) && allowed(api, p, action, repo.id) {
        return Ok(());
    }
    let user_allowed = |uid: u64| {
        let u = Principal::actor(uid);
        allowed(api, &u, Action::ReadRefs, repo.id) && allowed(api, &u, action, repo.id)
    };
    Err(match p {
        Principal::Actor { id, credential: Credential::Grant(g) } if user_allowed(*id) => {
            ApiError::new(403, g.0.kind().forbidden_message())
        }
        Principal::Installation { grant, .. } if allowed(api, p, Action::ReadRefs, repo.id) => {
            ApiError::new(403, grant.0.kind().forbidden_message())
        }
        _ => ApiError::not_found(),
    })
}

/// `dependency_snapshots_enabled?` (G:22).
fn snapshots_enabled<B: DependencyGraphBackend>(b: &B, repo: &RepoInfo) -> bool {
    let s = b.settings();
    b.repo_facts(repo.id).dependency_graph_enabled && (!s.enterprise || s.snapshots_enabled_on_enterprise)
}

/// `BaseTwirpClientHandler.client_handler` coalescing
/// (`lib/dependency_graph/base_twirp_client_handler.rb:18-55`) then
/// `deliver_snapshot_error` (G:136-156).
fn snapshot_error(e: ServiceError) -> ApiError {
    let (status, message) = match e {
        ServiceError::NotFound => (404, "Resource was not found".to_owned()),
        ServiceError::BadRequest(m) => (400, m),
        ServiceError::Malformed(m) => (422, m),
        _ => (500, String::new()),
    };
    if status >= 500 {
        return ApiError::new(500, "An error occurred while processing your request. Please try again later.");
    }
    ApiError::new(status, message)
}

#[derive(Serialize)]
struct CreatedBody {
    id: u64,
    created_at: Option<String>,
    result: String,
    message: String,
}

/// `POST /repositories/:repository_id/dependency-graph/snapshots` (G:27).
pub async fn create_snapshot<B: DependencyGraphBackend>(
    State(b): State<Arc<B>>,
    authed: Authed,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: Bytes,
) -> Response {
    run(&*b, async {
        let api = b.api();
        let p = principal(&authed, api.authn(), &headers)?;
        let repo = find_repo(api, &id).await?;
        // :create_snapshot is repo_contents_writer (config/access_control/snapshots_access.rb:11).
        write_access(api, &p, &repo, Action::WriteRef)?;
        if !snapshots_enabled(&*b, &repo) {
            return Err(ApiError {
                documentation_path: Some(
                    "/code-security/supply-chain-security/understanding-your-software-supply-chain/configuring-the-dependency-graph",
                ),
                ..ApiError::new(
                    404,
                    "The Dependency graph is disabled for this repository. Please enable it before submitting snapshots.",
                )
            });
        }
        let payload = if b.settings().no_monolith_parsing {
            SubmissionPayload::Raw(body.to_vec())
        } else {
            let s = parse_submission(&body).map_err(|e| ApiError::new(e.status(), e.message()))?;
            SubmissionPayload::Parsed { submission: Box::new(s), body: body.to_vec() }
        };
        let out = b.snapshots().create(&repo_ref(&*b, &repo), payload).await.map_err(snapshot_error)?;
        Ok(json_response(
            StatusCode::CREATED,
            &CreatedBody { id: out.id, created_at: out.created_at.map(xmlschema), result: out.result, message: out.message },
        ))
    })
    .await
}

/// Ruby `String#to_i` for an id parameter (`int_id_param!` without halt).
fn ruby_to_i(s: &str) -> u64 {
    let digits: String = s.trim_start().chars().take_while(char::is_ascii_digit).collect();
    digits.parse().unwrap_or(0)
}

/// `GET /repositories/:repository_id/dependency-graph/snapshots/:snapshot_id` (G:70).
pub async fn get_snapshot<B: DependencyGraphBackend>(
    State(b): State<Arc<B>>,
    authed: Authed,
    headers: HeaderMap,
    Path((id, snapshot_id)): Path<(String, String)>,
) -> Response {
    run(&*b, async {
        let api = b.api();
        let p = principal(&authed, api.authn(), &headers)?;
        let repo = find_repo(api, &id).await?;
        if !snapshots_enabled(&*b, &repo) {
            return Err(ApiError::not_found());
        }
        // :get_snapshot: public repositories, or repo_contents_reader.
        control_access(api, &p, &repo, Action::ReadRefs)?;
        let rec = b.snapshots().get(&repo_ref(&*b, &repo), ruby_to_i(&snapshot_id)).await.map_err(snapshot_error)?;
        // repository_snapshot_hash (app/api/serializer/repository_dependency_graph_snapshot.rb:14).
        if rec.payload.trim().is_empty() {
            return Ok(raw_json(StatusCode::OK, "{}".into()));
        }
        serde_json::from_str::<serde::de::IgnoredAny>(&rec.payload).map_err(|_| ApiError::status(500))?;
        Ok(raw_json(
            StatusCode::OK,
            format!(r#"{{"snapshot_id":{},"repository_id":{},"snapshot":{}}}"#, rec.snapshot_id, rec.repository_id, rec.payload),
        ))
    })
    .await
}

/// The deprecation notice on the synchronous SBOM route (S:137-144), as
/// `set_deprecation_headers!` renders it (`app/api/app/deprecation_helpers.rb:17`).
fn deprecation_headers(res: &mut Response, api_base: &str, repo: &RepoInfo) {
    const DEPRECATION: i64 = 1_778_544_000; // 2026-05-12
    const SUNSET: i64 = 1_794_528_000; // 2026-11-13
    let h = res.headers_mut();
    if let Ok(v) = HeaderValue::from_str(&httpdate(DEPRECATION)) {
        h.insert("deprecation", v);
    }
    if let Ok(v) = HeaderValue::from_str(&httpdate(SUNSET)) {
        h.insert("sunset", v);
    }
    let link = format!(
        "<https://gitvault.blog/changelog/2026-05-12-synchronous-sbom-api-deprecated>; rel=\"deprecation\"; type=\"text/html\", \
         <{api_base}/repos/{}/{}/dependency-graph/sbom/generate-report>; rel=\"alternate\"",
        repo.owner_login, repo.name
    );
    if let Ok(v) = HeaderValue::from_str(&link) {
        h.insert(header::LINK, v);
    }
}

/// `GET /repositories/:repository_id/dependency-graph/sbom` (S:136).
pub async fn export_sbom<B: DependencyGraphBackend>(
    State(b): State<Arc<B>>,
    authed: Authed,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    run(&*b, async {
        let api = b.api();
        let p = principal(&authed, api.authn(), &headers)?;
        // check_access (S:232): before any access control.
        let repo = find_repo(api, &id).await?;
        let facts = b.repo_facts(repo.id);
        if !facts.dependency_graph_enabled {
            return Err(ApiError::not_found());
        }
        control_access(api, &p, &repo, Action::ReadRefs)?;
        let req = SbomRequest { repo: repo_ref(&*b, &repo), license: facts.license.clone(), default_oid: facts.default_oid.clone() };
        let file = b.sbom().sbom(&req).await.map_err(|e| ApiError::new(500, e.message()))?;
        if file.contents.is_empty() {
            return Err(ApiError::new(500, "Failed to generate SBOM."));
        }
        serde_json::from_str::<serde::de::IgnoredAny>(&file.contents).map_err(|_| ApiError::status(500))?;
        let mut res = raw_json(StatusCode::OK, format!(r#"{{"sbom":{}}}"#, file.contents));
        if !b.settings().enterprise && b.settings().deprecation_headers {
            deprecation_headers(&mut res, &api.config().api_base, &repo);
        }
        Ok(res)
    })
    .await
}

fn query_param(raw: Option<&str>, key: &str) -> Option<String> {
    raw?.split('&').filter_map(|kv| kv.split_once('=').or(Some((kv, "")))).rfind(|(k, _)| *k == key).map(|(_, v)| {
        gitvault_dependency_graph::purl::cgi_unescape(v)
    })
}

fn ruby_i(s: Option<&str>) -> i64 {
    let s = s.unwrap_or("").trim_start();
    let (neg, rest) = match s.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, s.strip_prefix('+').unwrap_or(s)),
    };
    let n: i64 = rest.chars().take_while(char::is_ascii_digit).collect::<String>().parse().unwrap_or(0);
    if neg {
        -n
    } else {
        n
    }
}

/// `GET /repositories/:repository_id/dependency-graph/compare/:basehead` (D:9).
pub async fn compare<B: DependencyGraphBackend>(
    State(b): State<Arc<B>>,
    authed: Authed,
    headers: HeaderMap,
    Path((id, basehead)): Path<(String, String)>,
    RawQuery(raw): RawQuery,
) -> Response {
    run(&*b, async {
        let api = b.api();
        let p = principal(&authed, api.authn(), &headers)?;
        // The router only sends `base...head` here (lib/github/routers/api.rb:1346).
        let Some((base, head)) = basehead.split_once("...") else { return Err(ApiError::not_found()) };
        if matches!(p, Principal::Anonymous) {
            return Err(ApiError::not_found());
        }
        let repo = find_repo(api, &id).await?;
        control_access(api, &p, &repo, Action::ReadRefs)?;
        let facts = b.repo_facts(repo.id);
        if !facts.dependency_review_enabled {
            return Err(ApiError::new(403, "Forbidden"));
        }
        let include_snapshots = query_param(raw.as_deref(), "includes_dependency_snapshots").as_deref() == Some("true");

        // resolve_diff_range (H:285): the merge base, when found, is the base.
        let Some(cmp) = b.git().compare(repo.id, base, head).await else { return Err(ApiError::status(400)) };
        let base_sha = cmp.merge_base.clone().filter(|m| !m.is_empty()).unwrap_or(cmp.base_sha);
        let head_sha = cmp.head_sha;
        if base_sha.is_empty() || head_sha.is_empty() {
            return Err(ApiError::status(400));
        }

        // resolve_api_pagination_params (H:127).
        let page_q = query_param(raw.as_deref(), "page");
        let per_page_q = query_param(raw.as_deref(), "per_page");
        let (page, per_page) = if page_q.is_some() || per_page_q.is_some() {
            let page = ruby_i(page_q.as_deref()).max(1) as u64;
            let per_page = per_page_q.as_deref().map_or(1000, |s| ruby_i(Some(s)).max(0) as u64);
            (Some(page), Some(per_page))
        } else {
            (None, None)
        };

        let target_repository_id =
            b.git().open_pull_head_repo(repo.id, &head_sha).await.filter(|&r| r != repo.id.get());
        let base_ref = if base.is_empty() { None } else { b.git().qualified_ref(repo.id, base).await };
        let head_ref = if head.is_empty() { None } else { b.git().qualified_ref(repo.id, head).await };

        // get_changed_manifests / manifest_changes (H:77, H:139).
        let deltas = b.git().deltas(repo.id, &base_sha, &head_sha).await;
        let mut base_files = Vec::new();
        let mut target_files = Vec::new();
        for d in deltas.iter().filter(|d| recognized_path(&d.new_path)) {
            if d.status != 'A' {
                base_files.push(ManifestBlob { path: d.old_path.clone(), blob_id: d.old_oid.clone() });
            }
            if d.status != 'D' {
                target_files.push(ManifestBlob { path: d.new_path.clone(), blob_id: d.new_oid.clone() });
            }
        }
        // generate_diff (H:94): nothing to compare is an empty list.
        if base_files.is_empty() && target_files.is_empty() && !include_snapshots {
            return Ok(raw_json(StatusCode::OK, "[]".into()));
        }

        let req = DiffRequest {
            repo: repo_ref(&*b, &repo),
            base_sha,
            target_sha: head_sha,
            base_files,
            target_files,
            decompose_updates: true,
            include_dependency_snapshots: include_snapshots,
            page,
            per_page,
            target_repository_id,
            base_ref,
            head_ref,
        };
        let diff = match b.diffs().diff(&req).await {
            Ok(d) => d,
            // get_review_summary swallows not-found (H:239): no summary, no rows.
            Err(ServiceError::NotFound) => return Ok(raw_json(StatusCode::OK, "[]".into())),
            Err(ServiceError::BadRequest(m)) => return Err(ApiError::new(400, m)),
            Err(ServiceError::NotConfigured) => return Err(ApiError::new(500, "Dependency graph service is misconfigured.")),
            Err(ServiceError::Timeout) => {
                return Err(ApiError::new(503, "Dependency graph service timed out. Please try again later."))
            }
            Err(_) => {
                return Err(ApiError::new(
                    503,
                    "Dependency graph service is temporarily unavailable. Please try again later.",
                ))
            }
        };

        // include_innersource = automated_security_updates_configurable_by?(viewer).
        let include_innersource = allowed(api, &p, Action::AdminRepo, repo.id);
        let ids = range_ids(&diff, true);
        let vulns = if ids.is_empty() {
            Default::default()
        } else {
            b.vulnerabilities().for_range_ids(&ids, include_innersource).await
        };
        let rows = review(&diff, &vulns, true, &b.settings().web_base);
        let mut res = json_response(StatusCode::OK, &rows);

        if !diff.snapshot_warnings.is_empty() {
            let enc = base64::engine::general_purpose::STANDARD.encode(diff.snapshot_warnings.join("\n"));
            if let Ok(v) = HeaderValue::from_str(&enc) {
                res.headers_mut().insert("x-gitvault-dependency-graph-snapshot-warnings", v);
            }
        }
        if let Some(pm) = diff.page_metadata {
            let mut pager = Paginator::with_limits(page_q.as_deref(), per_page_q.as_deref(), pm.per_page.max(1), pm.per_page.max(1));
            pager.collection_size = Some(pm.per_page * pm.last);
            let url = format!("{}/repositories/{}/dependency-graph/compare/{basehead}", api.config().api_base, repo.id.get());
            let mut links = LinkCollection::new(url, raw.as_deref());
            pager.add_links(&mut links, false);
            if let Some(v) = links.to_header() {
                res.headers_mut().insert(header::LINK, v);
            }
        }
        Ok(res)
    })
    .await
}

