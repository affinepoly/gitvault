//! Repository Actions settings (`app/api/repository_actions_permissions.rb`)
//! and cache usage (`app/api/actions_cache.rb`).

use std::sync::Arc;

use axum::extract::State;
use axum::response::Response;
use serde::Serialize;

use gitvault_actions::policy::AllowedActions;
use gitvault_actions::storage::{effective_retention, max_allowed_retention, validate_retention, RetentionContext, RETENTION_DOTCOM_PUBLIC_REPO_MAX};
use gitvault_core::ports::RepoInfo;

use crate::access::{empty, enter, error_with_errors, json, nwo, respond, storage, Req, READ_ACTIONS, READ_SETTINGS, WRITE_SETTINGS};
use crate::body;
use crate::ports::{ActionsStore, RepoActionsSettings};
use crate::ActionsBackend;

/// actions/get-gitvault-actions-permissions-repository
/// (repository_actions_permissions.rb:26-58). `actions_repository_permissions_hash`
/// compacts nils, so a disabled repository has only `enabled` and
/// `sha_pinning_required`.
pub async fn get_permissions<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
    respond(b.config(), async {
        let (_, repo) = enter(&*b, &r, READ_SETTINGS).await?;
        let s = b.store().settings(repo.id.get()).await.map_err(storage)?;
        #[derive(Serialize)]
        struct Body {
            enabled: bool,
            #[serde(skip_serializing_if = "Option::is_none")]
            allowed_actions: Option<&'static str>,
            #[serde(skip_serializing_if = "Option::is_none")]
            selected_actions_url: Option<String>,
            sha_pinning_required: bool,
        }
        let selected = s.enabled && s.allowed_actions == AllowedActions::Selected;
        Ok(json(
            200,
            &Body {
                enabled: s.enabled,
                allowed_actions: s.enabled.then(|| s.allowed_actions.as_str()),
                selected_actions_url: selected
                    .then(|| format!("{}/repositories/{}/actions/permissions/selected-actions", b.config().api_base, repo.id.get())),
                sha_pinning_required: s.sha_pinning_required,
            },
        ))
    })
    .await
}

fn retention_ctx<B: ActionsBackend>(b: &B, repo: &RepoInfo, s: &RepoActionsSettings) -> RetentionContext {
    RetentionContext { is_repository: true, repository_public: b.repo_public(repo.id), enterprise: false, owner_limit: s.owner_retention_limit }
}

/// actions/get-artifact-and-log-retention-settings-repository
/// (repository_actions_permissions.rb:475-493).
pub async fn get_retention<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
    respond(b.config(), async {
        let (_, repo) = enter(&*b, &r, READ_SETTINGS).await?;
        let s = b.store().settings(repo.id.get()).await.map_err(storage)?;
        let ctx = retention_ctx(&*b, &repo, &s);
        #[derive(Serialize)]
        struct Body {
            days: u32,
            maximum_allowed_days: u32,
        }
        Ok(json(200, &Body { days: effective_retention(s.retention_days, ctx), maximum_allowed_days: max_allowed_retention(ctx) }))
    })
    .await
}

/// actions/set-artifact-and-log-retention-settings-repository
/// (repository_actions_permissions.rb:496-523).
pub async fn put_retention<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
    let cfg = b.config().clone();
    respond(b.config(), async {
        let (_, repo) = enter(&*b, &r, WRITE_SETTINGS).await?;
        let days = body::req_u32(&body::object(&r.body)?, "days")?;
        let mut s = b.store().settings(repo.id.get()).await.map_err(storage)?;
        let ctx = retention_ctx(&*b, &repo, &s);
        if b.repo_public(repo.id) && days > RETENTION_DOTCOM_PUBLIC_REPO_MAX {
            let m = format!(
                "Public repositories are limited to {RETENTION_DOTCOM_PUBLIC_REPO_MAX} days for artifact and log retention settings"
            );
            return Ok(error_with_errors(&cfg, 409, "Conflict", &m));
        }
        if s.in_organization && days > max_allowed_retention(ctx) {
            let m = format!("Artifact and log retention settings are limited by the organization to {} days", max_allowed_retention(ctx));
            return Ok(error_with_errors(&cfg, 409, "Conflict", &m));
        }
        if let Err(e) = validate_retention(days, ctx) {
            return Ok(error_with_errors(&cfg, 422, "Validation Failed", &e.message()));
        }
        s.retention_days = Some(days);
        b.store().save_settings(repo.id.get(), s).await.map_err(storage)?;
        Ok(empty(204))
    })
    .await
}

/// actions/get-actions-cache-usage (actions_cache.rb:83-94; `cache_usage_hash`,
/// actions_cache_dependency.rb:5-12).
pub async fn cache_usage<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
    respond(b.config(), async {
        let (_, repo) = enter(&*b, &r, READ_ACTIONS).await?;
        let u = b.store().cache_usage(repo.id.get()).await.map_err(storage)?;
        #[derive(Serialize)]
        struct Body {
            full_name: String,
            active_caches_size_in_bytes: u64,
            active_caches_count: u64,
        }
        Ok(json(
            200,
            &Body { full_name: nwo(&repo), active_caches_size_in_bytes: u.active_caches_size_in_bytes, active_caches_count: u.active_caches_count },
        ))
    })
    .await
}
