//! `gitvault-server`: serves `gitvault_app::app` (every mounted endpoint
//! crate) over HTTP.
//!
//! Repositories are read and written through the git CLI under
//! `GITVAULT_GIT_ROOT` (`<root>/<repo_id>.git`). Every other store is the
//! in-memory adapter, so accounts, repository rows, tokens, grants,
//! protections and releases start empty and are lost on exit. See
//! `config.rs` for the settings.

mod config;
mod dev_seed;

use std::sync::Arc;

use gitvault_api::app::{AppConfig, AppState};
use gitvault_app::{AnyHooks, Full};
use gitvault_git::hooks::ScriptHooks;
use gitvault_git::{FlatLocator, GitCli};

use config::Config;

#[tokio::main]
async fn main() {
    let cfg = match Config::from_env() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("gitvault-server: invalid configuration: {e}");
            std::process::exit(2);
        }
    };
    let locator = FlatLocator::new(&cfg.git_root);
    let git = GitCli::new(locator.clone());
    let app_cfg = app_config(&cfg);
    let hooks = match &cfg.hooks_dir {
        Some(dir) => AnyHooks::Scripts(ScriptHooks::new(dir, locator.clone(), cfg.hook_timeout)),
        None => AnyHooks::default(),
    };
    let core = AppState::new(git, hooks, app_cfg).with_ephemeral_writes(cfg.allow_ephemeral_writes);
    let full = Arc::new(Full::new(core));
    seed_if_configured(&cfg, &full, &locator).await;
    let result = serve(&cfg, full).await;
    if let Err(e) = result {
        eprintln!("gitvault-server: {e}");
        std::process::exit(1);
    }
}

fn app_config(cfg: &Config) -> AppConfig {
    AppConfig {
        api_base: cfg.api_base.clone(),
        docs_base: cfg.docs_base.clone(),
        web_base: cfg.web_base.clone(),
        avatars_base: cfg.avatars_base.clone(),
    }
}

/// Runs the development seed when `GITVAULT_DEV_SEED_TOKEN_FILE` is set; a
/// failure stops the server before it binds.
async fn seed_if_configured(cfg: &Config, full: &Arc<Full>, locator: &FlatLocator) {
    let Some(file) = &cfg.dev_seed_token_file else { return };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    if let Err(e) = dev_seed::seed(full, locator, file, now).await {
        eprintln!("gitvault-server: development seed failed: {e}");
        std::process::exit(2);
    }
    eprintln!(
        "gitvault-server: DEVELOPMENT SEED: user {:?}, repository {}/{} (id {}) with issues, a pull request and a release, organization {:?}; token written to {}",
        dev_seed::DEV_USER_LOGIN,
        dev_seed::DEV_USER_LOGIN,
        dev_seed::DEV_REPO_NAME,
        dev_seed::DEV_REPO_ID,
        dev_seed::DEV_ORG_LOGIN,
        file.display()
    );
}

async fn serve(cfg: &Config, state: Arc<Full>) -> std::io::Result<()> {
    let listener = tokio::net::TcpListener::bind(cfg.bind).await?;
    // Config holds no secrets, so the summary is safe to print.
    eprintln!(
        "gitvault-server: listening on {} (api {}, git root {}, hooks {}, writes {})",
        listener.local_addr()?,
        cfg.api_base,
        cfg.git_root.display(),
        cfg.hooks_dir.as_ref().map_or("none".into(), |d| d.display().to_string()),
        if cfg.allow_ephemeral_writes { "ENABLED (in memory, lost on exit)" } else { "refused (503)" },
    );
    let router = gitvault_app::app(state);
    axum::serve(listener, router.into_make_service_with_connect_info::<std::net::SocketAddr>())
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use gitvault_repos::model::Account;
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    /// For each API base, the `avatar_url` the API renders with the derived
    /// avatars base is served by the same application: the path form on IP
    /// and localhost bases, the `avatars.` host otherwise.
    #[tokio::test]
    async fn rendered_avatar_urls_are_served() {
        let root = tempfile::tempdir().unwrap();
        let root_s = root.path().to_string_lossy().into_owned();
        for (api_base, expected) in [
            ("http://127.0.0.1:8137", "http://127.0.0.1:8137/avatars/u/7?v=4"),
            ("http://localhost:3000", "http://localhost:3000/avatars/u/7?v=4"),
            ("http://[::1]:8080", "http://[::1]:8080/avatars/u/7?v=4"),
            ("https://api.gitvault.example", "https://avatars.gitvault.example/u/7?v=4"),
        ] {
            let cfg = Config::from_lookup(|k| match k {
                "GITVAULT_API_BASE" => Some(api_base.to_owned()),
                "GITVAULT_GIT_ROOT" => Some(root_s.clone()),
                _ => None,
            })
            .unwrap();
            let locator = FlatLocator::new(&cfg.git_root);
            let core = AppState::new(GitCli::new(locator), AnyHooks::default(), app_config(&cfg));
            core.accounts.insert(Account::user(7, "eve"));
            let app = gitvault_app::app(Arc::new(Full::new(core)));
            let get = |uri: String, host: String| {
                let app = app.clone();
                async move {
                    let req = Request::get(uri).header("host", host).body(Body::empty()).unwrap();
                    let res = app.oneshot(req).await.unwrap();
                    let (status, ctype) = (res.status(), res.headers().get("content-type").cloned());
                    (status, ctype, res.into_body().collect().await.unwrap().to_bytes())
                }
            };
            let (status, _, body) = get("/users/eve".into(), "api".into()).await;
            assert_eq!(status, StatusCode::OK, "{api_base}");
            let user: serde_json::Value = serde_json::from_slice(&body).unwrap();
            let url = user["avatar_url"].as_str().unwrap();
            assert_eq!(url, expected, "{api_base}");
            let (_, rest) = url.split_once("://").unwrap();
            let (host, path) = rest.split_at(rest.find('/').unwrap());
            let (status, ctype, _) = get(path.into(), host.into()).await;
            assert_eq!(status, StatusCode::OK, "{url}");
            assert_eq!(ctype.unwrap(), "image/png", "{url}");
        }
    }
}
