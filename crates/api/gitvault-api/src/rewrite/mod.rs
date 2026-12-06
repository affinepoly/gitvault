//! Public URLs to internal paths, before routing.
//!
//! Legacy endpoint handlers are written against internal numeric paths
//! (`/repositories/:repository_id/...`, `/organizations/:organization_id/...`,
//! `/user/:user_id/...`, `/app/:app_id`, `/organizations/:id/team/:team_id`).
//! `GitVault::Routers::Api#routable_path` (lib/github/routers/api.rb:2070)
//! rewrites `PATH_INFO` from the public form (`/repos/:owner/:repo`,
//! `/orgs/:org`, `/users/:username`, `/apps/:slug`, `/orgs/:org/teams/:slug`,
//! `/enterprises/:slug`, `/installations/:id/repos/...`) before the request
//! reaches a Sinatra app. [`rules`] ports those conversions; lookups go
//! through the [`NaturalKeys`] port.
//!
//! The internal paths stay reachable: legacy never rejects a request that
//! already uses them (an unconverted path is only logged,
//! `log_unconverted_path`, app/api/app.rb:1787), so neither does this layer.
//!
//! axum matches routes before any `Router::layer` middleware runs, so
//! [`wrap`] puts the rewrite in front of the whole router as a service. The
//! query string is kept as is. Handlers see the internal path, as legacy
//! handlers do, so pagination links use it (`url_without_query` uses
//! `request.path`, app/api/app/delivery_dependency.rb:411-424). The original
//! path and the lookup outcome go into the request extensions as
//! [`RewriteInfo`]; the renamed-repository redirect (`app::app`) reads them.

pub mod keys;
pub mod pattern;
pub mod rules;
#[cfg(test)]
mod tests;

use std::sync::Arc;

use axum::extract::{Request, State};
use axum::http::uri::PathAndQuery;
use axum::http::{header, HeaderValue, Uri};
use axum::middleware::{from_fn_with_state, Next};
use axum::response::Response;
use axum::Router;
use tower::Layer;

pub use keys::{KeyAccount, KeyTeam, NaturalKeys};
pub use rules::{routable_path, Rewrite};

use crate::ApiConfig;

/// What the rewrite did, for later middleware and handlers.
#[derive(Clone, Debug)]
pub struct RewriteInfo {
    /// `ORIGINAL_PATH_INFO`.
    pub original_path: String,
    pub rewrite: Rewrite,
}

struct RewriteState<K> {
    keys: Arc<K>,
    api: ApiConfig,
}

/// `router` behind the rewrite.
pub fn wrap<K: NaturalKeys>(router: Router, keys: Arc<K>, api: ApiConfig) -> Router {
    let svc = from_fn_with_state(Arc::new(RewriteState { keys, api }), middleware::<K>).layer(router);
    Router::new().fallback_service(svc)
}

async fn middleware<K: NaturalKeys>(State(st): State<Arc<RewriteState<K>>>, mut req: Request, next: Next) -> Response {
    let original = req.uri().path().to_owned();
    let rw = routable_path(&*st.keys, &original).await;
    if rw.path != original {
        if let Some(uri) = with_path(req.uri(), &rw.path) {
            *req.uri_mut() = uri;
        }
    }
    let deprecated = rw.deprecated.then(|| rw.path.clone());
    req.extensions_mut().insert(RewriteInfo { original_path: original, rewrite: rw });
    let mut res = next.run(req).await;
    if let Some(alternate) = deprecated {
        add_deprecation_headers(&mut res, &st.api, &alternate);
    }
    res
}

/// `uri` with its path replaced and its query kept.
fn with_path(uri: &Uri, path: &str) -> Option<Uri> {
    let pq = match uri.query() {
        Some(q) => format!("{path}?{q}"),
        None => path.to_owned(),
    };
    let mut parts = uri.clone().into_parts();
    parts.path_and_query = Some(PathAndQuery::try_from(pq).ok()?);
    Uri::from_parts(parts).ok()
}

/// `set_deprecation_headers!` for a route `deprecated_route!` marked
/// (app/api/app/deprecation_helpers.rb:17-55): `Deprecation`, `Sunset` and
/// the `deprecation` and `alternate` link relations, the alternate being the
/// rewritten path.
fn add_deprecation_headers(res: &mut Response, api: &ApiConfig, alternate_path: &str) {
    let h = res.headers_mut();
    h.insert("deprecation", HeaderValue::from_static(rules::TEAMS_DEPRECATION_DATE));
    h.insert("sunset", HeaderValue::from_static(rules::TEAMS_SUNSET_DATE));
    let links = format!(
        "<{}>; rel=\"deprecation\"; type=\"text/html\", <{}{}>; rel=\"alternate\"",
        rules::TEAMS_DEPRECATION_INFO,
        api.api_base,
        alternate_path
    );
    let value = match h.get(header::LINK).and_then(|v| v.to_str().ok()) {
        Some(existing) if !existing.is_empty() => format!("{existing}, {links}"),
        _ => links,
    };
    if let Ok(v) = HeaderValue::from_str(&value) {
        h.insert(header::LINK, v);
    }
}
