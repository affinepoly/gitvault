//! Actions caches: a repository's caches and their usage
//! (`app/api/actions_cache.rb`, "C"), and an organization's usage
//! (`app/api/organization_actions_cache.rb`, "O"). Serializers:
//! `actions_cache_dependency.rb`, `organization_actions_cache_dependency.rb`.

use std::sync::Arc;

use axum::extract::State;
use axum::response::Response;
use serde::Serialize;

use gitvault_actions::ports::{CacheStore, Upstream};
use gitvault_actions::storage::CacheEntry;
use gitvault_api::response::ApiError;
use gitvault_core::auth::account;

use crate::access::{empty, enter, json, nwo, paginate, time, with_link, Req, READ_ACTIONS, WRITE_ACTIONS};
use crate::reply::{Fail, Reply};
use crate::scope::{OrgNeed, OrgScope};
use crate::ActionsBackend;

/// `ORG_ACTIONS_CACHE_FORBIDDEN_MESSAGE` (actions_ci_cd_errors.rb:9).
const ORG_CACHE_FORBIDDEN: &str = "Must have admin read rights to Organization.";

/// `:read_org_actions_cache` (O:8-14).
const READ_ORG_CACHE: OrgNeed = OrgNeed { scope: &account::READ_ORG_ACTIONS_ADMINISTRATION, forbid_message: ORG_CACHE_FORBIDDEN };

/// `cache_hash`.
#[derive(Serialize, Clone)]
pub struct CacheBody {
    id: u64,
    r#ref: String,
    key: String,
    version: String,
    last_accessed_at: Option<String>,
    created_at: Option<String>,
    size_in_bytes: u64,
}

impl CacheBody {
    /// The body of an entry.
    ///
    /// # Parameters:
    /// - `c`: the entry.
    ///
    /// # Returns
    /// The body.
    pub fn of(c: &CacheEntry) -> Self {
        Self {
            id: c.id,
            r#ref: c.scope.clone(),
            key: c.key.clone(),
            version: c.version.clone(),
            last_accessed_at: c.last_accessed_at.map(time),
            created_at: c.created_at.map(time),
            size_in_bytes: c.size,
        }
    }
}

/// `caches_hash`.
#[derive(Serialize)]
struct CachesBody {
    total_count: usize,
    actions_caches: Vec<CacheBody>,
}

/// The cache endpoints.
pub struct CachesApi;

impl CachesApi {
    /// `handle_twirp_errors`: a missing cache is a 404, anything else a 500.
    fn upstream(u: Upstream) -> ApiError {
        match u.status {
            404 => ApiError::not_found(),
            _ => ApiError::status(500),
        }
    }

    /// actions/get-actions-cache-list (C:8-37): `key` is a prefix, `ref`
    /// exact; sorted by `sort` (`created_at`, `last_accessed_at`,
    /// `size_in_bytes`) and `direction`, 30 per page.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn list<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Reply::run(b.config(), async {
            let (_, repo) = enter(&*b, &r, READ_ACTIONS).await?;
            let mut all: Vec<CacheEntry> = b.caches().caches(repo.id.get()).await.map_err(Self::upstream)?;
            all.retain(|c| r.q("key").is_none_or(|k| c.key.starts_with(k)) && r.q("ref").is_none_or(|s| c.scope == s));
            match r.q("sort").unwrap_or("last_accessed_at") {
                "created_at" => all.sort_by_key(|c| (c.created_at, c.id)),
                "size_in_bytes" => all.sort_by_key(|c| (c.size, c.id)),
                _ => all.sort_by_key(|c| (c.last_accessed_at, c.id)),
            }
            if r.q("direction").unwrap_or("desc") != "asc" {
                all.reverse();
            }
            let url = format!("{}/repositories/{}/actions/caches", b.config().api_base, repo.id.get());
            let (page, link) = paginate(&all, &r, url, 30, 100);
            let body = CachesBody { total_count: all.len(), actions_caches: page.iter().map(CacheBody::of).collect() };
            Ok(with_link(json(200, &body), link))
        })
        .await
    }

    /// actions/delete-actions-cache-by-key (C:39-53): every cache with the
    /// key (and `ref`); the deleted caches are the body.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn delete_by_key<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Reply::run(b.config(), async {
            let (_, repo) = enter(&*b, &r, WRITE_ACTIONS).await?;
            let key = r.q("key").ok_or_else(|| ApiError::validation("Invalid request.\n\n\"key\" wasn't supplied."))?;
            let gone = b.caches().delete_caches(repo.id.get(), key.to_owned(), r.q("ref").map(str::to_owned)).await.map_err(Self::upstream)?;
            if gone.is_empty() {
                return Err(Fail::from(ApiError::not_found()));
            }
            Ok(json(200, &CachesBody { total_count: gone.len(), actions_caches: gone.iter().map(CacheBody::of).collect() }))
        })
        .await
    }

    /// actions/delete-actions-cache-by-id (C:55-66).
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn delete_by_id<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Reply::run(b.config(), async {
            let (_, repo) = enter(&*b, &r, WRITE_ACTIONS).await?;
            let id = r.p("cache_id").parse::<u64>().unwrap_or(0);
            if !b.caches().delete_cache(repo.id.get(), id).await.map_err(Self::upstream)? {
                return Err(Fail::from(ApiError::not_found()));
            }
            Ok(empty(204))
        })
        .await
    }

    /// actions/get-actions-cache-usage (C:68-79; `cache_usage_hash`).
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn usage<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Reply::run(b.config(), async {
            let (_, repo) = enter(&*b, &r, READ_ACTIONS).await?;
            let all = b.caches().caches(repo.id.get()).await.map_err(Self::upstream)?;
            #[derive(Serialize)]
            struct Body {
                full_name: String,
                active_caches_size_in_bytes: u64,
                active_caches_count: usize,
            }
            Ok(json(
                200,
                &Body { full_name: nwo(&repo), active_caches_size_in_bytes: all.iter().map(|c| c.size).sum(), active_caches_count: all.len() },
            ))
        })
        .await
    }

    /// actions/get-actions-cache-usage-for-org (O:16-24): every repository
    /// of the organization.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn org_usage<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Reply::run(b.config(), async {
            let s = OrgScope::enter(&*b, &r, READ_ORG_CACHE).await?;
            let (mut size, mut count) = (0u64, 0usize);
            for repo in s.repositories(&*b) {
                let all = b.caches().caches(repo.id).await.map_err(Self::upstream)?;
                size += all.iter().map(|c| c.size).sum::<u64>();
                count += all.len();
            }
            #[derive(Serialize)]
            struct Body {
                total_active_caches_size_in_bytes: u64,
                total_active_caches_count: usize,
            }
            Ok(json(200, &Body { total_active_caches_size_in_bytes: size, total_active_caches_count: count }))
        })
        .await
    }

    /// actions/get-actions-cache-usage-by-repo-for-org (O:6-14): the
    /// repositories with caches, largest first, 30 per page.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn org_usage_by_repo<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Reply::run(b.config(), async {
            let s = OrgScope::enter(&*b, &r, READ_ORG_CACHE).await?;
            #[derive(Serialize, Clone)]
            struct Usage {
                full_name: String,
                active_caches_size_in_bytes: u64,
                active_caches_count: usize,
            }
            let mut usages = Vec::new();
            for repo in s.repositories(&*b) {
                let all = b.caches().caches(repo.id).await.map_err(Self::upstream)?;
                if !all.is_empty() {
                    usages.push(Usage {
                        full_name: repo.full_name.clone(),
                        active_caches_size_in_bytes: all.iter().map(|c| c.size).sum(),
                        active_caches_count: all.len(),
                    });
                }
            }
            usages.sort_by_key(|a| std::cmp::Reverse(a.active_caches_size_in_bytes));
            let url = format!("{}/organizations/{}/actions/cache/usage-by-repository", b.config().api_base, s.org.id.0);
            let (page, link) = paginate(&usages, &r, url, 30, 100);
            #[derive(Serialize)]
            struct Body {
                total_count: usize,
                repository_cache_usages: Vec<Usage>,
            }
            Ok(with_link(json(200, &Body { total_count: usages.len(), repository_cache_usages: page }), link))
        })
        .await
    }
}
