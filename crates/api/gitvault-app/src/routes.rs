//! [`app`]: every router over [`Full`], and the dispatchers for paths more
//! than one crate serves. The avatar routes ([`crate::avatars`]) and web
//! sign-in ([`crate::mount::signin`]) are merged outside the API middleware.
//!
//! Each path has one owner in this router; where legacy defines several
//! routes under one splat (Sinatra tries them in definition order, the
//! splat lazily), a dispatcher here reproduces that order:
//!
//! - `/repositories/{id}/branches/{*rest}` ([`branch_splat`]): the
//!   protection endpoints first (`dispatch_branch_suffix`), then, for GET,
//!   get-branch with the whole `rest` (`repository_branches.rb:232-1218`).
//! - `/repositories/{id}/commits/{*rest}` ([`commit_splat`]): GET
//!   `.../check-runs` and `.../check-suites` (`check_runs.rb:46`,
//!   `check_suites.rb:79`), `.../comments` (`repository_commit_comments.rb:54`),
//!   else get-commit (`repository_commits.rb:178`, which itself answers 404
//!   for the `branches-where-head` and `pulls` suffixes it does not serve);
//!   POST is create-commit-comment (`repository_commit_comments.rb:96`).
//!   `commits/{ref}/status(es)` never gets here: the URL rewrite turns it
//!   into `status(es)/{ref}` (`gitvault_api::rewrite`).
//! - `/repositories/{id}/collaborators/{username}`: GET is accounts'
//!   check-collaborator, PUT is repo-admin's add-collaborator; the method
//!   routers merge (one parameter name, legacy's). Accounts also serves
//!   GET `/repositories/{id}/collaborators` (list-collaborators),
//!   `.../collaborators/{username}/permission` and `/repositories/{id}/teams`
//!   (list-teams).

use std::collections::HashMap;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, Query, RawQuery, State};
use axum::http::{HeaderMap, Method};
use axum::response::Response;
use axum::routing::get;
use axum::Router;
use tower::Layer;

use gitvault_api::app::{app_with, core_routes, AppOptions, StateKeys};
use gitvault_api::response::ApiError;
use gitvault_api::shared::request::Authed;

use crate::avatars;
use crate::headers;
use crate::mount;
use crate::state::Full;

/// The application: `gitvault_api`'s middleware stack around every mounted
/// crate.
pub fn app(full: Arc<Full>) -> Router {
    build(full, write_exempt)
}

/// [`app`] with every write accepted whatever `allow_ephemeral_writes`
/// says, for seeding the in-memory stores through the endpoints, in
/// process, before the server binds (`gitvault-server`'s development
/// seed). Authentication and authorization still apply. Never serve it.
pub fn seeding_app(full: Arc<Full>) -> Router {
    build(full, |_, _| true)
}

fn build(full: Arc<Full>, write_exempt: fn(&Method, &str) -> bool) -> Router {
    let keys = Arc::new(StateKeys(full.core.clone()));
    let opts = AppOptions { keys, skip_auth, extra_serves_get_commit: true, write_exempt, extra_serves_core: true };
    let tls = headers::Tls::for_api_base(&full.api_config().api_base);
    let avatars_host = Arc::new(avatars::configured_host(&full));
    // Avatars sit outside the API middleware (see `avatars`). The host form
    // rewrites the path, so it wraps the router (a `Router::layer` would
    // run after routing).
    // Web sign-in also sits outside the API middleware: it authenticates
    // with the session cookie (`mount::signin`), and so does SSO sign-in
    // (`mount::sso_web`).
    let signin = mount::signin::SignInMount::routes(&full);
    let sso = mount::sso_web::WebSsoMount::routes(&full);
    // Built Pages sites, development only (`mount::repo::pages_engine`).
    let pages_dev = mount::repo::pages_engine::PagesDevRoute::routes(full.clone());
    let inner = app_with(full.core.clone(), routes(full.clone()), opts)
        .merge(avatars::routes(full.clone()))
        .merge(signin)
        .merge(sso)
        .merge(pages_dev);
    let by_host = axum::middleware::map_request_with_state(avatars_host, avatars::host_to_path).layer(inner);
    let runner = mount::repo::actions::RunnerEndpoints::new(full.clone());
    let git = mount::git::GitHost::new(full);
    Router::new()
        .fallback_service(by_host)
        // The self-hosted runner's endpoints authenticate runners
        // themselves (`gitvault_actions_service`).
        .layer(axum::middleware::from_fn_with_state(runner, mount::repo::actions::RunnerEndpoints::dispatch))
        // Git and LFS clients never reach the API middleware.
        .layer(axum::middleware::from_fn_with_state(git, mount::git::GitHost::dispatch))
        .layer(axum::middleware::map_response_with_state(tls, headers::add))
        // Outermost: a write is not cancelled by the client going away.
        .layer(axum::middleware::from_fn(crate::completion::RunToCompletion::layer))
}

/// Every route, with state applied; [`app`] adds the middleware.
pub fn routes(full: Arc<Full>) -> Router {
    let splats: Router<Arc<Full>> = Router::new()
        .route(
            "/repositories/{id}/branches/{*rest}",
            get(branch_splat).put(branch_splat).post(branch_splat).patch(branch_splat).delete(branch_splat),
        )
        .route("/repositories/{id}/commits/{*rest}", get(commit_splat).post(commit_splat));
    let crates = splats
        .merge(mount::protection::routes())
        .merge(mount::collab::routes())
        .merge(mount::repo::routes())
        .merge(mount::people::routes());
    core_routes(full.clone(), true, true)
        .merge(crates.with_state(full.clone()))
        // SAML SSO on organization resources (`mount::sso_enforce`).
        .layer(axum::middleware::from_fn_with_state(full.clone(), mount::sso_enforce::SsoEnforcement::layer))
        // The request's user for the event-recording stores (`crate::actor`).
        .layer(axum::middleware::from_fn(crate::actor::RequestActor::scope))
        // The in-process outbox relay (`mount::collab::outbox`).
        .layer(axum::middleware::from_fn_with_state(full, mount::collab::outbox::relay_after_request))
}

/// Paths whose handlers authenticate themselves.
fn skip_auth(path: &str) -> bool {
    mount::collab::skip_auth(path) || mount::repo::skip_auth(path) || mount::people::skip_auth(path)
}

/// Mutating-verb paths that change no state.
fn write_exempt(method: &Method, path: &str) -> bool {
    mount::collab::write_exempt(method, path)
        || mount::repo::write_exempt(method, path)
        || mount::people::write_exempt(method, path)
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
    if let Some(res) =
        gitvault_api_protection::dispatch_branch_suffix(&*full, &method, &authed, &headers, &id, &rest, &body).await
    {
        return res;
    }
    if method == Method::GET || method == Method::HEAD {
        return gitvault_api::branches::get_branch_named(full, &id, &rest, authed, headers).await;
    }
    ApiError::not_found().render(full.api_config())
}

/// The ref before `suffix`, when `rest` is `<non-empty ref><suffix>`.
fn before<'a>(rest: &'a str, suffix: &str) -> Option<&'a str> {
    rest.strip_suffix(suffix).filter(|r| !r.is_empty())
}

/// `/repositories/{id}/commits/{*rest}`: see the module docs.
#[allow(clippy::too_many_arguments)]
async fn commit_splat(
    State(full): State<Arc<Full>>,
    method: Method,
    Path((id, rest)): Path<(String, String)>,
    Query(query): Query<HashMap<String, String>>,
    RawQuery(raw): RawQuery,
    authed: Authed,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if method == Method::POST {
        return mount::collab::commit_comments_create(full, authed, headers, id, rest, body).await;
    }
    if before(&rest, "/check-runs").is_some() || before(&rest, "/check-suites").is_some() {
        return mount::repo::commit_checks(full, id, rest, query, raw, authed, headers).await;
    }
    if let Some(rev) = before(&rest, "/comments") {
        let rev = rev.to_owned();
        return mount::collab::commit_comments_list(full, authed, headers, id, rev, raw).await;
    }
    gitvault_api::git_objects::get_commit(State(full), Path((id, rest)), Query(query), authed, headers).await
}
