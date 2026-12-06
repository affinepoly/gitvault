//! `gitvault-server`: serves `gitvault_api::app::app` over HTTP.
//!
//! Repositories are read and written through the git CLI under
//! `GITVAULT_GIT_ROOT` (`<root>/<repo_id>.git`). Every other store is the
//! in-memory adapter, so accounts, repository rows, tokens, grants,
//! protections and releases start empty and are lost on exit. See
//! `config.rs` for the settings.

mod config;
mod dev_seed;

use std::sync::Arc;

use gitvault_api::app::{app, AppConfig, AppState};
use gitvault_core::ports::PreReceiveHooks;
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
    let result = match &cfg.hooks_dir {
        Some(dir) => {
            let state = AppState::new(git, ScriptHooks::new(dir, locator.clone(), cfg.hook_timeout), app_cfg)
                .with_ephemeral_writes(cfg.allow_ephemeral_writes);
            seed_if_configured(&cfg, &state, &locator);
            serve(&cfg, state).await
        }
        None => {
            let state = AppState::new(git, gitvault_core::memory::MemHooks::default(), app_cfg)
                .with_ephemeral_writes(cfg.allow_ephemeral_writes);
            seed_if_configured(&cfg, &state, &locator);
            serve(&cfg, state).await
        }
    };
    if let Err(e) = result {
        eprintln!("gitvault-server: {e}");
        std::process::exit(1);
    }
}

/// Runs the development seed when `GITVAULT_DEV_SEED_TOKEN_FILE` is set; a
/// failure stops the server before it binds.
fn seed_if_configured<G, H>(cfg: &Config, state: &AppState<G, H>, locator: &FlatLocator) {
    let Some(file) = &cfg.dev_seed_token_file else { return };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    if let Err(e) = dev_seed::seed(state, locator, file, now) {
        eprintln!("gitvault-server: development seed failed: {e}");
        std::process::exit(2);
    }
    eprintln!(
        "gitvault-server: DEVELOPMENT SEED: user {:?}, repository {}/{} (id {}); token written to {}",
        dev_seed::DEV_USER_LOGIN,
        dev_seed::DEV_USER_LOGIN,
        dev_seed::DEV_REPO_NAME,
        dev_seed::DEV_REPO_ID,
        file.display()
    );
}

async fn serve<H: PreReceiveHooks + Send + Sync + 'static>(
    cfg: &Config,
    state: AppState<GitCli<FlatLocator>, H>,
) -> std::io::Result<()> {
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
    let router = app(Arc::new(state));
    axum::serve(listener, router.into_make_service_with_connect_info::<std::net::SocketAddr>())
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await
}
