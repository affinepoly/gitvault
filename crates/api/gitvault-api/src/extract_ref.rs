//! Internal endpoint `GET /repositories/{id}/git/extract-ref/{*rest}`, ported
//! from `app/api/git_refs.rb:155-172`. Splits `ref/with/slashes/then/path` into
//! the ref (or commit SHA) and the path, using `gitvault_core::extract`.

use std::collections::HashMap;
use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::Response;
use serde::Serialize;

use gitvault_core::auth::{Action, AuthError, Authenticator, Authorizer, Decision, Principal};
use gitvault_core::extract::{extract, ExtractError, RefLookup};
use gitvault_core::ids::RepoId;
use gitvault_core::ports::{RefEntry, RefReader, RepoDirectory, RepoInfo};
use gitvault_core::refs::{ObjectType, Oid};

use crate::response::{json_response, ApiError};
use crate::Backend;

type Result<T> = std::result::Result<T, ApiError>;

#[derive(Serialize)]
struct ExtractBody {
    name_with_owner: String,
    #[serde(rename = "ref")]
    ref_: String,
    path: Option<String>,
}

pub async fn extract_ref<B: Backend>(
    State(b): State<Arc<B>>,
    Path((id, splat)): Path<(String, String)>,
    headers: HeaderMap,
) -> Response {
    let cfg = b.config().clone();
    match run(&*b, &id, &splat, &headers).await {
        Ok(res) => res,
        Err(e) => e.render(&cfg),
    }
}

async fn run<B: Backend>(b: &B, id: &str, splat: &str, headers: &HeaderMap) -> Result<Response> {
    // control_access :extract_ref is a read; ensure_repo_content! is a 409.
    let principal = authenticate(b, headers)?;
    let repo = repo_for(b, &principal, id).await?;
    let all = b.refs().list_refs(repo.id, "").await.map_err(|e| ApiError::from_service(&e.into()))?;
    if all.is_empty() {
        return Err(ApiError::new(409, "Git Repository is empty."));
    }

    // The lookup is synchronous, so fetch the one object type it may need:
    // the first chunk when it is a full SHA.
    let first = splat.split('/').next().unwrap_or("");
    let mut object_types = HashMap::new();
    if let Some(oid) = Oid::new(first) {
        let t = b.refs().object_type(repo.id, &oid).await.map_err(|e| ApiError::from_service(&e.into()))?;
        if let Some(t) = t {
            object_types.insert(oid.as_str().to_owned(), t);
        }
    }
    let lookup = Snapshot { refs: &all, object_types, default_branch: &repo.default_branch };

    // InvalidPath is not rescued by the legacy API, so it surfaces as a 500.
    let found = extract(splat, &lookup).map_err(|ExtractError::InvalidPath| ApiError::status(500))?;
    let Some(ref_) = found.ref_or_sha else {
        return Err(ApiError::new(404, "No ref found"));
    };
    let body = ExtractBody { name_with_owner: format!("{}/{}", repo.owner_login, repo.name), ref_, path: found.path };
    Ok(json_response(StatusCode::OK, &body))
}

/// The repository as of one ref listing.
struct Snapshot<'a> {
    refs: &'a [RefEntry],
    object_types: HashMap<String, ObjectType>,
    default_branch: &'a str,
}

impl Snapshot<'_> {
    fn entry(&self, name: &str) -> Option<&RefEntry> {
        self.refs.iter().find(|r| r.name.as_str() == name)
    }
    /// git rev-parse's ref lookup order, for the namespaces modelled here.
    fn rev_parse_ref(&self, name: &str) -> Option<&RefEntry> {
        [name.to_owned(), format!("refs/{name}"), format!("refs/tags/{name}"), format!("refs/heads/{name}")]
            .iter()
            .find_map(|n| self.entry(n))
    }
}

impl RefLookup for Snapshot<'_> {
    fn resolve_symref(&self, name: &str) -> Option<String> {
        // HEAD@{n} needs a reflog, which is not modelled.
        if name != "HEAD" {
            return None;
        }
        self.entry(&format!("refs/heads/{}", self.default_branch)).map(|e| e.oid.as_str().to_owned())
    }

    fn commit_sha(&self, name: &str) -> Option<String> {
        // Short-SHA abbreviation and `name@{...}` are not modelled.
        if let Some(t) = self.object_types.get(&name.to_ascii_lowercase()) {
            return (*t == ObjectType::Commit).then(|| name.to_ascii_lowercase());
        }
        let e = if name == "HEAD" {
            self.entry(&format!("refs/heads/{}", self.default_branch))
        } else {
            self.rev_parse_ref(name)
        }?;
        (e.object_type == ObjectType::Commit).then(|| e.oid.as_str().to_ascii_lowercase())
    }

    fn ref_exists(&self, qualified: &str) -> bool {
        self.entry(qualified).is_some()
    }
}

// Minimal copies of the private helpers in refs.rs.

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
    b.authn().authenticate(credential.as_deref()).map_err(|AuthError::BadCredentials| bad())
}

async fn repo_for<B: Backend>(b: &B, principal: &Principal, id: &str) -> Result<RepoInfo> {
    let repo_id = id.parse::<u64>().ok().and_then(RepoId::new).ok_or_else(ApiError::not_found)?;
    let repo = b.directory().get(repo_id).await.ok_or_else(ApiError::not_found)?;
    if b.authz().decide(principal, Action::ReadRefs, repo_id) == Decision::Deny {
        return Err(ApiError::not_found());
    }
    Ok(repo)
}
