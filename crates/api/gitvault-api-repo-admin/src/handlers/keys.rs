//! Deploy keys (app/api/repository_keys.rb). Every operation needs
//! administration (`list_repo_keys`, `get_repo_key`, `add_repo_key`,
//! `manage_repo_key`); a denial is a 404.

use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, RawQuery, State};
use axum::http::HeaderMap;
use axum::response::Response;
use serde_json::Value;

use gitvault_api::shared::request::Authed;
use gitvault_core::auth::Action;
use gitvault_repo_admin::deploy_key::{self, DeployKey, DeployKeyStore, KeyError, NewDeployKey};

use super::{doc, run, R};
use crate::access::{control, find_repo, int_id, viewer, who, Deny};
use crate::error::Fail;
use crate::input::{lenient_object, string_attr};
use crate::serial::{array, deploy_key_hash, empty, ok, paginate, status_json, with_link};
use crate::RepoAdminBackend;

/// `find_repo_and_key!` (repository_keys.rb:85).
async fn find_key<B: RepoAdminBackend>(b: &B, repo: &gitvault_repos::Repository, key_id: &str) -> R<DeployKey> {
    let id = int_id(key_id).ok_or_else(Fail::not_found)?;
    b.keys().get(repo.id, id).await?.ok_or_else(Fail::not_found)
}

/// GET /repositories/{id}/keys (repository_keys.rb:9).
pub async fn list<B: RepoAdminBackend>(
    State(b): State<Arc<B>>,
    Path(id): Path<String>,
    RawQuery(q): RawQuery,
    authed: Authed,
    headers: HeaderMap,
) -> Response {
    run(&*b, doc::LIST_KEYS, async {
        let p = who(&*b, &authed, &headers)?;
        let repo = find_repo(&*b, &id).await?;
        control(&*b, &p, Action::AdminRepo, &repo, Deny::default())?;
        let keys = b.keys().list(repo.id).await?;
        let (page, link) = paginate(&*b, keys, &format!("/repositories/{}/keys", repo.id.get()), q.as_deref());
        let body = array(page.iter().map(|k| deploy_key_hash(&*b, &repo, k)).collect());
        Ok(with_link(ok(&body), link))
    })
    .await
}

/// GET /repositories/{id}/keys/{key_id} (repository_keys.rb:22).
pub async fn get<B: RepoAdminBackend>(
    State(b): State<Arc<B>>,
    Path((id, key_id)): Path<(String, String)>,
    authed: Authed,
    headers: HeaderMap,
) -> Response {
    run(&*b, doc::GET_KEY, async {
        let p = who(&*b, &authed, &headers)?;
        let repo = find_repo(&*b, &id).await?;
        let key = find_key(&*b, &repo, &key_id).await?;
        control(&*b, &p, Action::AdminRepo, &repo, Deny::default())?;
        Ok(ok(&deploy_key_hash(&*b, &repo, &key)))
    })
    .await
}

/// POST /repositories/{id}/keys (repository_keys.rb:33). The body is not
/// schema-validated (`skip_validation: true`); `read_only` must be `true`
/// itself.
pub async fn create<B: RepoAdminBackend>(
    State(b): State<Arc<B>>,
    Path(id): Path<String>,
    authed: Authed,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    run(&*b, doc::CREATE_KEY, async {
        let p = who(&*b, &authed, &headers)?;
        let repo = find_repo(&*b, &id).await?;
        control(&*b, &p, Action::AdminRepo, &repo, Deny::default())?;
        let data = lenient_object(&body)?;
        let req = NewDeployKey {
            key: string_attr(&data, "key"),
            title: string_attr(&data, "title"),
            read_only: data.get("read_only") == Some(&Value::Bool(true)),
            creator_id: viewer(&p),
        };
        let created = deploy_key::create(
            b.keys(),
            b.key_screen(),
            b.events(),
            &b.settings().keys,
            repo.id,
            req,
            b.now(),
        )
        .await;
        match created {
            Ok(k) => Ok(status_json(201, &deploy_key_hash(&*b, &repo, &k))),
            Err(KeyError::Invalid(errs)) => Err(Fail::validation("PublicKey", &errs)),
            Err(KeyError::Storage(e)) => Err(e.into()),
        }
    })
    .await
}

/// DELETE /repositories/{id}/keys/{key_id} (repository_keys.rb:67).
pub async fn delete<B: RepoAdminBackend>(
    State(b): State<Arc<B>>,
    Path((id, key_id)): Path<(String, String)>,
    authed: Authed,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    run(&*b, doc::DELETE_KEY, async {
        let p = who(&*b, &authed, &headers)?;
        lenient_object(&body)?;
        let repo = find_repo(&*b, &id).await?;
        let key = find_key(&*b, &repo, &key_id).await?;
        control(&*b, &p, Action::AdminRepo, &repo, Deny::default())?;
        deploy_key::delete(b.keys(), b.events(), &key, viewer(&p)).await?;
        Ok(empty(204))
    })
    .await
}
