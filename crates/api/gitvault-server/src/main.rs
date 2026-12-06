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
    let app_cfg = AppConfig {
        api_base: cfg.api_base.clone(),
        docs_base: cfg.docs_base.clone(),
        web_base: cfg.web_base.clone(),
        avatars_base: cfg.avatars_base.clone(),
    };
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
