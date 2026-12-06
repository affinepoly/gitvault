//! [`app`]: every router over [`Full`], and the dispatchers for paths more
//! than one crate serves.
//!
//! Each path has one owner in this router; where legacy defines several
//! routes under one splat (Sinatra tries them in order), a dispatcher here
//! reproduces that order:
//!
//! - `/repositories/{id}/branches/{*rest}` ([`branch_splat`]): the
//!   protection endpoints first (`dispatch_branch_suffix`), then, for GET,
//!   get-branch with the whole `rest` (`repository_branches.rb:232-1218`).

use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, Method};
use axum::response::Response;
use axum::routing::get;
use axum::Router;

use gitvault_api::app::{app_with, core_routes, AppOptions, StateKeys};
use gitvault_api::response::ApiError;
use gitvault_api::shared::request::Authed;

use crate::mount;
use crate::state::Full;

/// The application: `gitvault_api`'s middleware stack around every mounted
/// crate.
pub fn app(full: Arc<Full>) -> Router {
    let keys = Arc::new(StateKeys(full.core.clone()));
    let opts = AppOptions {
        keys,
        skip_auth,
        extra_serves_get_commit: true,
        write_exempt,
        extra_serves_core: true,
    };
    app_with(full.core.clone(), routes(full), opts)
}

/// Every route, with state applied; [`app`] adds the middleware.
pub fn routes(full: Arc<Full>) -> Router {
    let splats: Router<Arc<Full>> = Router::new().route(
        "/repositories/{id}/branches/{*rest}",
        get(branch_splat)
            .put(branch_splat)
            .post(branch_splat)
            .patch(branch_splat)
            .delete(branch_splat),
    );
    core_routes(full.clone(), true, true)
        .merge(splats.merge(mount::protection::routes()).with_state(full))
}

/// Paths whose handlers authenticate themselves.
fn skip_auth(_path: &str) -> bool {
    false
}

/// Mutating-verb paths that change no state.
fn write_exempt(_method: &Method, _path: &str) -> bool {
    false
}

/// `/repositories/{id}/branches/{*rest}`: see the module docs.
async fn branch_splat(
    State(full): State<Arc<Full>>,
    method: Method,
    Path((id, rest)): Path<(String, String)>,
    authed: Authed,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if let Some(res) = gitvault_api_protection::dispatch_branch_suffix(
        &*full, &method, &authed, &headers, &id, &rest, &body,
    )
    .await
    {
        return res;
    }
    if method == Method::GET || method == Method::HEAD {
        return gitvault_api::branches::get_branch_named(full, &id, &rest, authed, headers).await;
    }
    ApiError::not_found().render(full.api_config())
}
