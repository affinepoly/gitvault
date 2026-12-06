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

/// `GitVault.url` derived from the API base: a leading `api.` host label is
/// removed (`https://api.example.com` -> `https://example.com`).
pub fn web_base_from_api(api: &str) -> String {
    match api.split_once("://") {
        Some((scheme, rest)) => format!("{scheme}://{}", rest.strip_prefix("api.").unwrap_or(rest)),
        None => api.to_owned(),
    }
}
