//! Autolink references (app/api/repository_autolinks.rb). Every operation
//! needs administration (`*_repo_autolinks`); a denial is a 404.

use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::response::Response;
use serde_json::Value;

use gitvault_api::shared::request::Authed;
use gitvault_core::auth::Action;
use gitvault_repo_admin::autolink::{self, AutolinkError, AutolinkStore, NewAutolink};

use super::{doc, run};
use crate::access::{control, find_repo, int_id, who, Deny};
use crate::error::Fail;
use crate::input::{OaTy, OpenApiBody};
use crate::serial::{array, autolink_hash, empty, ok, status_json};
use crate::RepoAdminBackend;

/// The `repos/create-autolink` request body.
const CREATE: OpenApiBody = OpenApiBody {
    properties: &[("key_prefix", OaTy::Str), ("url_template", OaTy::Str), ("is_alphanumeric", OaTy::Bool)],
    required: &["key_prefix", "url_template"],
};

/// GET /repositories/{id}/autolinks (repository_autolinks.rb:8). Not paginated.
pub async fn list<B: RepoAdminBackend>(
    State(b): State<Arc<B>>,
    Path(id): Path<String>,
    authed: Authed,
    headers: HeaderMap,
) -> Response {
    run(&*b, doc::LIST_AUTOLINKS, async {
        let p = who(&*b, &authed, &headers)?;
        let repo = find_repo(&*b, &id).await?;
        control(&*b, &p, Action::AdminRepo, &repo, Deny::default())?;
        let links = b.autolinks().list(repo.id).await?;
        Ok(ok(&array(links.iter().map(autolink_hash).collect())))
    })
    .await
}

/// GET /repositories/{id}/autolinks/{autolink_id} (repository_autolinks.rb:17).
pub async fn get<B: RepoAdminBackend>(
    State(b): State<Arc<B>>,
    Path((id, autolink_id)): Path<(String, String)>,
    authed: Authed,
    headers: HeaderMap,
) -> Response {
    run(&*b, doc::GET_AUTOLINK, async {
        let p = who(&*b, &authed, &headers)?;
        let repo = find_repo(&*b, &id).await?;
        control(&*b, &p, Action::AdminRepo, &repo, Deny::default())?;
        let id = int_id(&autolink_id).ok_or_else(Fail::not_found)?;
        // `deliver(nil)` is a 404.
        let link = b.autolinks().get(repo.id, id).await?.ok_or_else(Fail::not_found)?;
        Ok(ok(&autolink_hash(&link)))
    })
    .await
}

/// POST /repositories/{id}/autolinks (repository_autolinks.rb:25).
pub async fn create<B: RepoAdminBackend>(
    State(b): State<Arc<B>>,
    Path(id): Path<String>,
    authed: Authed,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    run(&*b, doc::CREATE_AUTOLINK, async {
        let p = who(&*b, &authed, &headers)?;
        let repo = find_repo(&*b, &id).await?;
        control(&*b, &p, Action::AdminRepo, &repo, Deny::default())?;
        let data = CREATE.receive(&body)?;
        let text = |k: &str| data.get(k).and_then(Value::as_str).unwrap_or_default().to_owned();
        let new = NewAutolink {
            key_prefix: text("key_prefix"),
            url_template: text("url_template"),
            // `CreateKeyLinkAttributes` defaults to alphanumeric.
            is_alphanumeric: data.get("is_alphanumeric").and_then(Value::as_bool).unwrap_or(true),
        };
        match autolink::create(b.autolinks(), b.events(), repo.id, new).await {
            Ok(l) => Ok(status_json(201, &autolink_hash(&l))),
            Err(AutolinkError::Invalid(errs)) => Err(Fail::validation("KeyLink", &errs)),
            Err(AutolinkError::NotFound) => Err(Fail::not_found()),
            Err(AutolinkError::Storage(e)) => Err(e.into()),
        }
    })
    .await
}

/// DELETE /repositories/{id}/autolinks/{autolink_id} (repository_autolinks.rb:47).
pub async fn delete<B: RepoAdminBackend>(
    State(b): State<Arc<B>>,
    Path((id, autolink_id)): Path<(String, String)>,
    authed: Authed,
    headers: HeaderMap,
) -> Response {
    run(&*b, doc::DELETE_AUTOLINK, async {
        let p = who(&*b, &authed, &headers)?;
        let repo = find_repo(&*b, &id).await?;
        control(&*b, &p, Action::AdminRepo, &repo, Deny::default())?;
        let id = int_id(&autolink_id).ok_or_else(Fail::not_found)?;
        match autolink::destroy(b.autolinks(), b.events(), repo.id, id).await {
            Ok(()) => Ok(empty(204)),
            Err(AutolinkError::Storage(e)) => Err(e.into()),
            Err(_) => Err(Fail::not_found()),
        }
    })
    .await
}
