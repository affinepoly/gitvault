//! The ref endpoints, ported from `app/api/git_refs.rb`.
//!
//! Each handler keeps the legacy order of checks, because the order decides
//! which status code a request gets when several things are wrong. For example,
//! create validates the request body before looking up the repository, so a bad
//! `sha` is a 422 even for a repository the caller cannot see.

use std::collections::HashMap;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use serde_json::Value;

use gitvault_core::auth::{Action, Authenticator, Authorizer, Decision, Principal};
use gitvault_core::error::{GitError, Rejection, ServiceError};
use gitvault_core::ids::RepoId;
use gitvault_core::ports::{RefEntry, RefReader, RepoDirectory, RepoInfo};
use gitvault_core::protection::AUTHORIZATION_DOCS_PLACEHOLDER;
use gitvault_core::refs::{ObjectType, Oid, RefName, UpdateRef};
use gitvault_core::service::{write_name_guard, UpdateRefService};

use crate::response::{json_response, ref_body, with_poll_interval, ApiError, RefBody};
use crate::Backend;

type Result<T> = std::result::Result<T, ApiError>;

const ZERO_OID: &str = "0000000000000000000000000000000000000000";
const MERGE_QUEUE_PREFIX: &str = "refs/gh/queue/";
const DEFAULT_PER_PAGE: usize = 30;
const MAX_PER_PAGE: usize = 100;

// ---------------------------------------------------------------- handlers

/// git/get-all-refs: `GET /repositories/{id}/git/refs/{*name}`.
/// An exact match returns one object; otherwise every ref with the name as a
/// string prefix, as an array; none is a 404.
pub async fn get_all<B: Backend>(
    State(b): State<Arc<B>>,
    Path((id, splat)): Path<(String, String)>,
    headers: HeaderMap,
) -> Response {
    let cfg = b.config().clone();
    respond(&cfg, async {
        let (_, repo) = authorize_repo(&*b, &headers, &id, Action::ReadRefs).await?;
        let all = ensure_repo_content(&*b, &repo).await?;
        let name = name_from_splat(&splat);
        if let Some(exact) = all.iter().find(|r| r.name.as_str() == name) {
            return Ok(with_poll_interval(json_response(
                StatusCode::OK,
                &ref_body(&cfg, &repo, exact),
            )));
        }
        let subset = bodies(
            &cfg,
            &repo,
            all.iter().filter(|r| r.name.as_str().starts_with(&name)),
        );
        if subset.is_empty() {
            return Err(ApiError::not_found());
        }
        Ok(with_poll_interval(json_response(StatusCode::OK, &subset)))
    })
    .await
}

/// git/get-ref: `GET /repositories/{id}/git/ref/{*name}`. Exact match only.
pub async fn get_one<B: Backend>(
    State(b): State<Arc<B>>,
    Path((id, splat)): Path<(String, String)>,
    headers: HeaderMap,
) -> Response {
    let cfg = b.config().clone();
    respond(&cfg, async {
        let (_, repo) = authorize_repo(&*b, &headers, &id, Action::ReadRefs).await?;
        let all = ensure_repo_content(&*b, &repo).await?;
        let name = name_from_splat(&splat);
        let entry = all
            .iter()
            .find(|r| r.name.as_str() == name)
            .ok_or_else(ApiError::not_found)?;
        Ok(with_poll_interval(json_response(
            StatusCode::OK,
            &ref_body(&cfg, &repo, entry),
        )))
    })
    .await
}

/// git/list-matching-refs: `GET /repositories/{id}/git/matching-refs/{*name}`.
/// Always an array, possibly empty.
pub async fn matching<B: Backend>(
    State(b): State<Arc<B>>,
    Path((id, splat)): Path<(String, String)>,
    headers: HeaderMap,
) -> Response {
    matching_impl(b, id, name_from_splat(&splat), headers).await
}

/// `matching-refs/` with an empty name: the legacy name is `refs/`.
pub async fn matching_all<B: Backend>(
    State(b): State<Arc<B>>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Response {
    matching_impl(b, id, "refs/".to_owned(), headers).await
}

async fn matching_impl<B: Backend>(
    b: Arc<B>,
    id: String,
    name: String,
    headers: HeaderMap,
) -> Response {
    let cfg = b.config().clone();
    respond(&cfg, async {
        let (_, repo) = authorize_repo(&*b, &headers, &id, Action::ReadRefs).await?;
        let all = ensure_repo_content(&*b, &repo).await?;
        let subset = bodies(
            &cfg,
            &repo,
            all.iter().filter(|r| r.name.as_str().starts_with(&name)),
        );
        Ok(with_poll_interval(json_response(StatusCode::OK, &subset)))
    })
    .await
}

/// Deprecated list: `GET /repositories/{id}/git/refs`, paginated with `page`
/// and `per_page` (default 30, at most 100).
pub async fn list_all<B: Backend>(
    State(b): State<Arc<B>>,
    Path(id): Path<String>,
    Query(query): Query<HashMap<String, String>>,
    headers: HeaderMap,
) -> Response {
    let cfg = b.config().clone();
    respond(&cfg, async {
        let (_, repo) = authorize_repo(&*b, &headers, &id, Action::ReadRefs)
            .await
            .map_err(|e| with_doc(e, "/rest/reference/git#get-all-references"))?;
        let all = ensure_repo_content(&*b, &repo)
            .await
            .map_err(|e| with_doc(e, "/rest/reference/git#get-all-references"))?;

        let per_page = query
            .get("per_page")
            .and_then(|v| v.parse::<usize>().ok())
            .filter(|&n| n > 0)
            .map_or(DEFAULT_PER_PAGE, |n| n.min(MAX_PER_PAGE));
        let page = query
            .get("page")
            .and_then(|v| v.parse::<usize>().ok())
            .filter(|&n| n > 0)
            .unwrap_or(1);
        let last_page = all.len().div_ceil(per_page).max(1);
        let start = (page - 1).saturating_mul(per_page);
        let items = bodies(&cfg, &repo, all.iter().skip(start).take(per_page));

        let mut res = with_poll_interval(json_response(StatusCode::OK, &items));
        if let Some(link) = link_header(&cfg.api_base, &id, page, per_page, last_page) {
            res.headers_mut().insert(header::LINK, link);
        }
        Ok(res)
    })
    .await
}

/// git/create-ref: `POST /repositories/{id}/git/refs` with `{"ref", "sha"}`.
pub async fn create<B: Backend>(
    State(b): State<Arc<B>>,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = b.config().clone();
    respond(&cfg, async {
        // Authentication runs before any handler code in the legacy app.
        let principal = authenticate(&*b, &headers)?;
        // receive_with_schema("git-ref", "create-legacy"), then sha_param!.
        let data = parse_json(&body)?;
        let name = required_string(&data, "ref")?;
        required_string(&data, "sha")?;
        let oid = sha_param(&data)?;
        // control_access, ensure_repo_content!, ensure_repo_writable!
        let repo = repo_for(&*b, &principal, &id, Action::WriteRef).await?;
        let all = ensure_repo_content(&*b, &repo).await?;
        ensure_repo_writable(&repo)?;
        // validate_ref_name(name, action: "create")
        let ref_name = reject_invalid_refs(&name)?;
        reject_internal_refs(&name, &repo)?;

        let object_type = b
            .refs()
            .object_type(repo.id, &oid)
            .await
            .map_err(|e| ApiError::from_service(&e.into()))?
            .ok_or_else(|| ApiError::validation("Object does not exist"))?;

        // Legacy `Ref#create`: ExistsError first, then its name guards
        // (including 'HEAD'), all before `update` runs the protection rules.
        if all.iter().any(|r| r.name.as_str() == name) {
            return Err(ApiError::validation("Reference already exists"));
        }
        write_name_guard(&name).map_err(ApiError::validation)?;
        if name == "refs/heads/HEAD" {
            return Err(ApiError::validation(
                "Sorry, branches named 'HEAD' are not allowed.",
            ));
        }

        let cmd = update_ref(repo.id, ref_name.clone(), zero_oid(), oid.clone())?;
        match service(&*b).update_ref(&principal, cmd).await {
            Ok(_) => {}
            Err(ServiceError::Git(GitError::RefMoved { .. })) => {
                return Err(ApiError::validation("Reference already exists"));
            }
            Err(ServiceError::Rejected(Rejection::HookFailed { output })) => {
                return Err(ApiError::validation(format!(
                    "Could not create ref because a Git pre-receive hook failed.\n\n{output}"
                )));
            }
            Err(ServiceError::Rejected(Rejection::InvalidName(m))) => {
                return Err(ApiError::validation(m))
            }
            // Legacy create has no ProtectedBranchUpdateError or
            // RepositoryRuleViolationError rescue: the bare
            // `rescue` turns it into "Reference update failed" below.
            // A failure after the git write (Storage) means the ref may exist:
            // report it as retryable, never as "failed" (fundamental 01).
            Err(e @ ServiceError::Storage(_)) => return Err(ApiError::from_service(&e)),
            // Legacy: any other error is 422 "Reference update failed".
            Err(_) => return Err(ApiError::validation("Reference update failed")),
        }
        let entry = RefEntry {
            name: ref_name,
            oid,
            object_type,
        };
        Ok(json_response(
            StatusCode::CREATED,
            &ref_body(&cfg, &repo, &entry),
        ))
    })
    .await
}

/// git/update-ref: `PATCH|POST|PUT /repositories/{id}/git/refs/{*name}` with
/// `{"sha", "force"?}`.
pub async fn update<B: Backend>(
    State(b): State<Arc<B>>,
    Path((id, splat)): Path<(String, String)>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = b.config().clone();
    respond(&cfg, async {
        let principal = authenticate(&*b, &headers)?;
        let name = name_from_splat(&splat);
        // receive_with_schema("git-ref", "update-legacy"), then sha_param!.
        let data = parse_json(&body)?;
        required_string(&data, "sha")?;
        let force = match data.get("force") {
            None | Some(Value::Null) => false,
            Some(Value::Bool(f)) => *f,
            Some(_) => return Err(invalid_request("\"force\" must be a boolean.")),
        };
        let oid = sha_param(&data)?;
        let repo = repo_for(&*b, &principal, &id, Action::WriteRef).await?;
        let all = ensure_repo_content(&*b, &repo).await?;
        ensure_repo_writable(&repo)?;
        // validate_ref_name(name, action: "update"): internal refs only.
        reject_internal_refs(&name, &repo)?;

        let current = all
            .iter()
            .find(|r| r.name.as_str() == name)
            .ok_or_else(|| ApiError::validation("Reference does not exist"))?;
        let object_type = b
            .refs()
            .object_type(repo.id, &oid)
            .await
            .map_err(|e| ApiError::from_service(&e.into()))?
            .ok_or_else(|| ApiError::validation("Object does not exist"))?;
        if name.starts_with("refs/heads/") && object_type != ObjectType::Commit {
            return Err(ApiError::validation("Object is not a commit"));
        }
        let entry = RefEntry {
            name: current.name.clone(),
            oid: oid.clone(),
            object_type,
        };
        if current.oid == oid {
            // Nothing to move. The legacy update succeeds without a change.
            return Ok(json_response(
                StatusCode::OK,
                &ref_body(&cfg, &repo, &entry),
            ));
        }
        if !force {
            let ff = b
                .refs()
                .is_ancestor(repo.id, &current.oid, &oid)
                .await
                .map_err(|e| ApiError::from_service(&e.into()))?;
            if !ff {
                return Err(ApiError::validation("Update is not a fast forward"));
            }
        }

        let cmd = update_ref(repo.id, current.name.clone(), current.oid.clone(), oid)?;
        match service(&*b).update_ref(&principal, cmd).await {
            Ok(_) => Ok(json_response(
                StatusCode::OK,
                &ref_body(&cfg, &repo, &entry),
            )),
            // Legacy Git::Ref::ComparisonMismatch.
            Err(ServiceError::Git(GitError::RefMoved { .. })) => {
                Err(ApiError::validation("Reference cannot be updated"))
            }
            Err(ServiceError::Rejected(r)) => Err(write_rejection(&cfg, r)),
            Err(e) => Err(ApiError::from_service(&e)),
        }
    })
    .await
}

/// git/delete-ref: `DELETE /repositories/{id}/git/refs/{*name}`. 204 on success.
pub async fn delete<B: Backend>(
    State(b): State<Arc<B>>,
    Path((id, splat)): Path<(String, String)>,
    headers: HeaderMap,
) -> Response {
    let cfg = b.config().clone();
    respond(&cfg, async {
        let principal = authenticate(&*b, &headers)?;
        // The legacy body is read with validation skipped, so it is ignored here.
        let repo = repo_for(&*b, &principal, &id, Action::WriteRef).await?;
        let all = ensure_repo_content(&*b, &repo).await?;
        ensure_repo_writable(&repo)?;
        let name = name_from_splat(&splat);
        reject_internal_refs(&name, &repo)?;

        let current = all
            .iter()
            .find(|r| r.name.as_str() == name)
            .ok_or_else(|| ApiError::validation("Reference does not exist"))?;
        if name == format!("refs/heads/{}", repo.default_branch) {
            return Err(ApiError::validation("Cannot delete the default branch"));
        }

        let cmd = update_ref(
            repo.id,
            current.name.clone(),
            current.oid.clone(),
            zero_oid(),
        )?;
        match service(&*b).update_ref(&principal, cmd).await {
            Ok(_) => Ok(StatusCode::NO_CONTENT.into_response()),
            // Legacy Git::Ref::ComparisonMismatch on delete.
            Err(ServiceError::Git(GitError::RefMoved { .. })) => {
                Err(ApiError::new(404, "Reference does not exist"))
            }
            Err(ServiceError::Rejected(r)) => Err(write_rejection(&cfg, r)),
            // Legacy ThreepcBusyError: 429. The legacy message comes from the
            // replication layer and is not reproduced.
            Err(ServiceError::Git(GitError::Locked)) => Err(ApiError::new(
                429,
                "Reference is being updated by another request.",
            )),
            Err(e) => Err(ApiError::from_service(&e)),
        }
    })
    .await
}

// ---------------------------------------------------------------- shared steps

/// Legacy rescues shared by update-ref and delete-ref.
fn write_rejection(cfg: &crate::ApiConfig, r: Rejection) -> ApiError {
    match r {
        Rejection::ProtectedBranch { message } => {
            let url = format!(
                "{}/repositories/configuring-branches-and-merges-in-your-repository/managing-protected-branches/about-protected-branches",
                cfg.docs_base
            );
            ApiError {
                documentation_path: Some("/articles/about-protected-branches"),
                ..ApiError::validation(message.replace(AUTHORIZATION_DOCS_PLACEHOLDER, &url))
            }
        }
        // Legacy `rescue Git::Ref::RepositoryRuleViolationError => e`:
        // 422 with `e.detailed_message` and the default documentation url.
        Rejection::RulesetViolation { message } => ApiError::validation(message),
        Rejection::HookFailed { output } => {
            ApiError::validation(format!("Custom Hook Failed:\n\n{output}"))
        }
        Rejection::InvalidName(m) => ApiError::validation(m),
        // Legacy denies through `control_access` (`workflow_file_edits_rejected`)
        // with the authorizer's forbidden message.
        Rejection::WorkflowUpdate { kind, .. } => ApiError::new(403, kind.forbidden_message()),
    }
}

async fn respond(
    cfg: &crate::ApiConfig,
    work: impl std::future::Future<Output = Result<Response>>,
) -> Response {
    match work.await {
        Ok(res) => res,
        Err(e) => e.render(cfg),
    }
}

fn with_doc(mut e: ApiError, path: &'static str) -> ApiError {
    e.documentation_path = Some(path);
    e
}

#[allow(clippy::type_complexity)]
fn service<B: Backend>(
    b: &B,
) -> UpdateRefService<
    '_,
    B::Refs,
    B::Tx,
    B::Reconcile,
    B::Authz,
    B::Protections,
    B::Hooks,
    B::Rulesets,
> {
    UpdateRefService {
        refs: b.refs(),
        tx: b.tx(),
        reconcile: b.reconcile(),
        authz: b.authz(),
        protections: b.protections(),
        hooks: b.hooks(),
        rulesets: b.rulesets(),
        status_checks: &gitvault_core::memory::FailClosedStatusChecks,
    }
}

/// `Authorization: token <t>` or `Authorization: Bearer <t>`.
fn authenticate<B: Backend>(b: &B, headers: &HeaderMap) -> Result<Principal> {
    let bad = || ApiError::new(401, "Bad credentials");
    let credential = match headers.get(header::AUTHORIZATION) {
        None => None,
        Some(v) => {
            let v = v.to_str().map_err(|_| bad())?;
            let (scheme, token) = v.split_once(' ').ok_or_else(bad)?;
            if !scheme.eq_ignore_ascii_case("token") && !scheme.eq_ignore_ascii_case("bearer") {
                return Err(bad());
            }
            Some(token.trim().to_owned())
        }
    };
    b.authn()
        .authenticate(credential.as_deref())
        .map_err(|e| ApiError::from_auth(&e))
}

/// Finds the repository and checks access. A repository the caller cannot read
/// is a 404, the same as one that does not exist (fundamental 07, decision 9).
async fn repo_for<B: Backend>(
    b: &B,
    principal: &Principal,
    id: &str,
    action: Action,
) -> Result<RepoInfo> {
    let repo_id = id
        .parse::<u64>()
        .ok()
        .and_then(RepoId::new)
        .ok_or_else(ApiError::not_found)?;
    let repo = b
        .directory()
        .get(repo_id)
        .await
        .ok_or_else(ApiError::not_found)?;
    if b.authz().decide(principal, Action::ReadRefs, repo_id) == Decision::Deny {
        return Err(ApiError::not_found());
    }
    if action != Action::ReadRefs && b.authz().decide(principal, action, repo_id) == Decision::Deny
    {
        return Err(ApiError::not_found());
    }
    Ok(repo)
}

async fn authorize_repo<B: Backend>(
    b: &B,
    headers: &HeaderMap,
    id: &str,
    action: Action,
) -> Result<(Principal, RepoInfo)> {
    let principal = authenticate(b, headers)?;
    let repo = repo_for(b, &principal, id, action).await?;
    Ok((principal, repo))
}

/// `ensure_repo_content!`: an empty repository is a 409. Returns every ref, so
/// the handler does not list them twice.
async fn ensure_repo_content<B: Backend>(b: &B, repo: &RepoInfo) -> Result<Vec<RefEntry>> {
    let all = b
        .refs()
        .list_refs(repo.id, "")
        .await
        .map_err(|e| ApiError::from_service(&e.into()))?;
    if all.is_empty() {
        return Err(ApiError::new(409, "Git Repository is empty."));
    }
    Ok(all)
}

/// `ensure_repo_writable!` (archived, then locked). Migration locks and size
/// quotas are not modelled yet.
fn ensure_repo_writable(repo: &RepoInfo) -> Result<()> {
    if repo.archived {
        return Err(ApiError::new(
            403,
            "Repository was archived so is read-only.",
        ));
    }
    if repo.locked {
        return Err(ApiError::new(403, "Repository has been locked."));
    }
    Ok(())
}

/// `reject_invalid_refs!` (create only), in the legacy order.
fn reject_invalid_refs(name: &str) -> Result<RefName> {
    let ref_name = RefName::new(name)
        .map_err(|_| ApiError::validation(format!("{name} is not a valid ref name.")))?;
    let Some(rest) = name.strip_prefix("refs/") else {
        return Err(ApiError::validation(
            "Reference name must start with 'refs/'.",
        ));
    };
    // `\Arefs/[^/]+/[^/]`: a second component followed by a non-empty third.
    let three = matches!(rest.split_once('/'), Some((second, third)) if !second.is_empty() && !third.is_empty() && !third.starts_with('/'));
    if !three {
        return Err(ApiError::validation(
            "Reference name must contain at least three slash-separated components.",
        ));
    }
    Ok(ref_name)
}

/// `reject_internal_refs!` (every write).
fn reject_internal_refs(name: &str, repo: &RepoInfo) -> Result<()> {
    let under = |prefix: &str| name == prefix || name.starts_with(&format!("{prefix}/"));
    if under("refs/pull") {
        return Err(ApiError::validation("refs/pull/* is read-only."));
    }
    if repo.merge_queue_enabled && under(MERGE_QUEUE_PREFIX.trim_end_matches('/')) {
        return Err(ApiError::validation(format!(
            "{MERGE_QUEUE_PREFIX}* is read-only."
        )));
    }
    if under("refs/__gh__") {
        return Err(ApiError::validation(
            "refs/__gh__/* is reserved for internal use.",
        ));
    }
    Ok(())
}

/// `build_name_from_params`: `"refs/" + splat`.
fn name_from_splat(splat: &str) -> String {
    format!("refs/{splat}")
}

fn bodies<'a>(
    cfg: &crate::ApiConfig,
    repo: &RepoInfo,
    refs: impl Iterator<Item = &'a RefEntry>,
) -> Vec<RefBody> {
    refs.map(|r| ref_body(cfg, repo, r)).collect()
}

fn parse_json(body: &Bytes) -> Result<Value> {
    let value: Value =
        serde_json::from_slice(body).map_err(|_| ApiError::new(400, "Problems parsing JSON"))?;
    if !value.is_object() {
        return Err(invalid_request("Request body must be a JSON object."));
    }
    Ok(value)
}

fn invalid_request(detail: &str) -> ApiError {
    ApiError::validation(format!("Invalid request.\n\n{detail}"))
}

fn required_string(data: &Value, key: &str) -> Result<String> {
    match data.get(key) {
        Some(Value::String(s)) => Ok(s.clone()),
        None | Some(Value::Null) => Err(invalid_request(&format!("\"{key}\" wasn't supplied."))),
        Some(_) => Err(invalid_request(&format!("\"{key}\" must be a string."))),
    }
}

/// `sha_param!`: exactly 40 lowercase hex characters (SHA-1 repositories).
fn sha_param(data: &Value) -> Result<Oid> {
    let message = "The sha parameter must be exactly 40 characters and contain only [0-9a-f].";
    let raw = data.get("sha").and_then(Value::as_str).unwrap_or_default();
    if raw.len() != 40 {
        return Err(ApiError::validation(message));
    }
    Oid::new(raw).ok_or_else(|| ApiError::validation(message))
}

fn zero_oid() -> Oid {
    Oid::new(ZERO_OID).expect("zero oid is valid")
}

fn update_ref(repo: RepoId, name: RefName, old: Oid, new: Oid) -> Result<UpdateRef> {
    UpdateRef::new(repo, name, old, new).map_err(|_| ApiError::status(422))
}

/// RFC 8288 `Link` header for the deprecated list, in the legacy style.
fn link_header(
    api_base: &str,
    id: &str,
    page: usize,
    per_page: usize,
    last: usize,
) -> Option<HeaderValue> {
    let url =
        |p: usize| format!("<{api_base}/repositories/{id}/git/refs?page={p}&per_page={per_page}>");
    let mut parts = Vec::new();
    if page > 1 {
        parts.push(format!("{}; rel=\"prev\"", url(page - 1)));
    }
    if page < last {
        parts.push(format!("{}; rel=\"next\"", url(page + 1)));
        parts.push(format!("{}; rel=\"last\"", url(last)));
    }
    if page > 1 {
        parts.push(format!("{}; rel=\"first\"", url(1)));
    }
    if parts.is_empty() {
        return None;
    }
    HeaderValue::from_str(&parts.join(", ")).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn create_name_rules_follow_legacy_order() {
        assert_eq!(
            reject_invalid_refs("refs/heads/a b").unwrap_err().message,
            "refs/heads/a b is not a valid ref name."
        );
        assert_eq!(
            reject_invalid_refs("heads/main").unwrap_err().message,
            "Reference name must start with 'refs/'."
        );
        assert_eq!(
            reject_invalid_refs("refs/heads").unwrap_err().message,
            "Reference name must contain at least three slash-separated components."
        );
        assert!(reject_invalid_refs("refs/heads/main").is_ok());
    }

    #[test]
    fn internal_refs_are_rejected_by_component() {
        let mut repo = RepoInfo {
            id: RepoId::new(1).unwrap(),
            owner_login: "o".into(),
            name: "r".into(),
            default_branch: "main".into(),
            archived: false,
            locked: false,
            merge_queue_enabled: false,
        };
        assert_eq!(
            reject_internal_refs("refs/pull/1/head", &repo)
                .unwrap_err()
                .message,
            "refs/pull/* is read-only."
        );
        assert!(reject_internal_refs("refs/pullx/1", &repo).is_ok());
        assert!(reject_internal_refs("refs/gh/queue/main", &repo).is_ok());
        repo.merge_queue_enabled = true;
        assert_eq!(
            reject_internal_refs("refs/gh/queue/main", &repo)
                .unwrap_err()
                .message,
            "refs/gh/queue/* is read-only."
        );
        assert_eq!(
            reject_internal_refs("refs/__gh__/x", &repo)
                .unwrap_err()
                .message,
            "refs/__gh__/* is reserved for internal use."
        );
    }

    #[test]
    fn link_header_has_next_and_last_on_first_page() {
        let v = link_header("https://api.example", "1", 1, 30, 3).unwrap();
        let s = v.to_str().unwrap();
        assert!(s.contains("page=2&per_page=30>; rel=\"next\""));
        assert!(s.contains("page=3&per_page=30>; rel=\"last\""));
        assert!(!s.contains("prev"));
        assert!(link_header("https://api.example", "1", 1, 30, 1).is_none());
    }
}
