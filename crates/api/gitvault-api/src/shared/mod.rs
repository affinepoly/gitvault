//! Helpers shared by the endpoint modules: time formats, node ids, commit
//! bodies and the request steps (principal, repository lookup, access).
//!
//! These replace copies that used to live in `refs.rs`, `extract_ref.rs`,
//! `branches/common.rs`, `git_objects`, `auth` and `repos`. Outputs are
//! unchanged.

pub mod commit;
pub mod node_id;
pub mod request;
pub mod routes;
pub mod time;

/// `GitVault.url` for an API base: the web base the deployment configured
/// for it ([`WebBase::register`]), else the API base without a leading
/// `api.` host label (`https://api.example.com` -> `https://example.com`).
pub fn web_base_from_api(api: &str) -> String {
    WebBase::for_api(api)
}

/// The configured web bases (`GITVAULT_WEB_BASE`), by API base.
///
/// # Note
/// `html_url` producers receive only the [`crate::ApiConfig`], whose API
/// base cannot always be turned into the web base (a development server
/// serves the API under `http://host/api` and the web pages at
/// `http://host`). The application state registers its pair when it is
/// built, and [`web_base_from_api`] reads it.
pub struct WebBase;

static WEB_BASES: std::sync::RwLock<Vec<(String, String)>> = std::sync::RwLock::new(Vec::new());

impl WebBase {
    /// Records the web base configured for an API base.
    ///
    /// # Parameters:
    /// - `api`: the API base, as `ApiConfig::api_base` carries it.
    /// - `web`: the web base, `GITVAULT_WEB_BASE`.
    pub fn register(api: &str, web: &str) {
        let mut g = WEB_BASES.write().unwrap_or_else(std::sync::PoisonError::into_inner);
        let web = web.trim_end_matches('/').to_owned();
        match g.iter_mut().find(|(a, _)| a == api) {
            Some(entry) => entry.1 = web,
            None => g.push((api.to_owned(), web)),
        }
    }

    /// The web base for an API base.
    ///
    /// # Parameters:
    /// - `api`: the API base.
    ///
    /// # Returns
    /// The registered web base, else `api` without a leading `api.` host
    /// label.
    pub fn for_api(api: &str) -> String {
        let g = WEB_BASES.read().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((_, web)) = g.iter().find(|(a, _)| a == api) {
            return web.clone();
        }
        match api.split_once("://") {
            Some((scheme, rest)) => format!("{scheme}://{}", rest.strip_prefix("api.").unwrap_or(rest)),
            None => api.to_owned(),
        }
    }
}
