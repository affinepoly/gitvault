//! `gitvault-server`: serves `gitvault_app::app` (every mounted endpoint
//! crate) over HTTP.
//!
//! Repositories are read and written through the git CLI under
//! `GITVAULT_GIT_ROOT` (`<root>/<repo_id>.git`), and served to git clients
//! over smart HTTP on the same listener (`/{owner}/{repo}.git/...`) and,
//! with `GITVAULT_SSH_BIND`, over SSH. With
//! `GITVAULT_MYSQL_URL_FILE` (or `GITVAULT_MYSQL_URL`) every domain with a
//! MySQL adapter persists there (`gitvault_app::persistence`) and the rest
//! stays in memory; without it every store is the in-memory adapter and
//! starts empty. The server says at startup which domains are which.
//! Self-hosted Actions runners register at `GITVAULT_ACTIONS_SERVICE_URL`
//! and are served on the same listener; the Actions engine's sweep runs
//! every 15 seconds. See `config.rs` for the settings.

mod config;
mod dev_seed;
mod outbound;
mod pages;
mod startup;

use std::sync::Arc;

use gitvault_api::app::{AppConfig, AppState};
use gitvault_app::mount::git::GitConfig;
use gitvault_app::mount::repo::actions::ActionsConfig;
use gitvault_app::mount::signin::SignInSettings;
use gitvault_app::{AnyHooks, Full};
use gitvault_git_http::GitHttpSettings;
use gitvault_git_ssh::host_key::HostKey;
use gitvault_git_ssh::{SshServer, SshSettings};
use gitvault_git::hooks::ScriptHooks;
use gitvault_git::{FlatLocator, GitCli};

use config::Config;
use startup::{SeedPlan, Startup};

// Multi-threaded: the synchronous MySQL ports block in place on it.
#[tokio::main(flavor = "multi_thread")]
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
    let startup = Startup::new(&cfg);
    let persistence = match startup.persistence().await {
        Ok(p) => p,
        Err(e) => {
            eprintln!("gitvault-server: {e}");
            std::process::exit(2);
        }
    };
    if let Err(e) = startup.migrate(&persistence).await {
        eprintln!("gitvault-server: {e}");
        std::process::exit(2);
    }
    startup.log_backends(&persistence);
    let writes = startup.writes_allowed(&persistence);
    let stores = persistence.core_stores(&cfg.git_root);
    let core = AppState::with_stores(git, hooks, app_cfg, stores)
        .with_ephemeral_writes(writes)
        .with_ssh_base(cfg.git.ssh.as_ref().map(|s| s.url_base.clone()));
    let git_config = match GitHost::config(&cfg) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("gitvault-server: invalid configuration: {e}");
            std::process::exit(2);
        }
    };
    let loaded = match cfg.outbound.load() {
        Ok(o) => o,
        Err(e) => {
            eprintln!("gitvault-server: invalid configuration: {e}");
            std::process::exit(2);
        }
    };
    // Secrets at rest (hook config) use the deployment's key ring.
    let persistence = persistence.with_codec(loaded.codec.clone());
    let full = match signin_settings(&cfg, &loaded).and_then(|s| {
        Full::with_persistence(core, &persistence)
            .with_git(git_config)
            .with_delivery(loaded.delivery.clone())
            .with_pages(cfg.pages.clone())
            .with_code_scanning(cfg.code_scanning_root.clone())
            .with_signin(s)
            .map_err(|e| format!("mail: {e}"))?
            .with_sso(&loaded.sso)
            .map_err(|e| format!("GITVAULT_SSO_CA_FILE: {e}"))
            .map(|f| f.with_actions(ActionsHost::config(&cfg, &loaded)))
    }) {
        Ok(f) => Arc::new(f),
        Err(e) => {
            eprintln!("gitvault-server: invalid configuration: {e}");
            std::process::exit(2);
        }
    };
    match startup.seed_plan(&persistence).await {
        Ok(SeedPlan::Off) => {}
        Ok(SeedPlan::Seed) => seed_if_configured(&cfg, &full, &locator).await,
        Ok(SeedPlan::AlreadySeeded) => {
            eprintln!("gitvault-server: development seed skipped: the MySQL database already has accounts")
        }
        Err(e) => {
            eprintln!("gitvault-server: development seed refused: {e}");
            std::process::exit(2);
        }
    }
    // The issues index is in memory: rebuild it from what MySQL holds.
    if persistence.pool().is_some() {
        let n = full.reindex_search().await;
        eprintln!("gitvault-server: search index rebuilt for {n} repositories");
    }
    let ssh = match GitHost::start_ssh(&cfg, full.clone()).await {
        Ok(task) => task,
        Err(e) => {
            eprintln!("gitvault-server: SSH: {e}");
            std::process::exit(2);
        }
    };
    // Development only: deliver webhooks from this process.
    let delivery = if loaded.delivery.in_process {
        match full.delivery_worker("gitvault-server") {
            Ok(w) => Some(tokio::spawn(w.run(gitvault_jobs::Shutdown::new()))),
            Err(e) => {
                eprintln!("gitvault-server: invalid configuration: GITVAULT_WEBHOOKS_CA_FILE: {e}");
                std::process::exit(2);
            }
        }
    } else {
        None
    };
    // Development only: build Pages sites in this process.
    let pages = cfg.pages.in_process.then(|| tokio::spawn(full.pages_build_worker("gitvault-server").run(gitvault_jobs::Shutdown::new())));
    if cfg.pages.dev_serve {
        eprintln!("gitvault-server: serving built Pages sites at /_pages/{{host}}/ (development only)");
    }
    // The code scanning store is in memory, so uploads are processed here.
    let code_scanning = tokio::spawn(full.code_scanning_worker("gitvault-server").run(gitvault_jobs::Shutdown::new()));
    // Lapsed job offers, lost runners, wait timers and expired credentials.
    let sweeper = gitvault_actions_service::Sweeper::spawn(full.clone(), std::time::Duration::from_secs(15));
    let result = serve(&cfg, full, writes).await;
    code_scanning.abort();
    sweeper.abort();
    if let Some(task) = delivery {
        task.abort();
    }
    if let Some(task) = pages {
        task.abort();
    }
    if let Some(task) = ssh {
        task.abort();
    }
    if let Err(e) = result {
        eprintln!("gitvault-server: {e}");
        std::process::exit(1);
    }
}

/// The git transports' settings and the SSH listener.
struct GitHost;

impl GitHost {
    /// `mount::git` settings from the configuration.
    ///
    /// # Parameters:
    /// - `cfg`: the server configuration.
    ///
    /// # Errors
    /// When the LFS token secret file cannot be read or is unsafe.
    fn config(cfg: &Config) -> Result<GitConfig, String> {
        let g = &cfg.git;
        let http = GitHttpSettings {
            max_pack_bytes: g.max_pack_bytes,
            timeout: g.timeout,
            max_concurrent: g.max_concurrent,
            ..GitHttpSettings::default()
        };
        let lfs_token_secret = match &g.lfs_token_secret_file {
            Some(path) => Self::read_secret(path)?,
            None => Self::random_secret()?,
        };
        Ok(GitConfig {
            http,
            lfs_root: g.lfs_root.clone(),
            lfs_token_secret,
            lfs_max_object_bytes: g.lfs_max_object_bytes,
        })
    }

    fn read_secret(path: &std::path::Path) -> Result<Vec<u8>, String> {
        use std::os::unix::fs::PermissionsExt;
        let name = "GITVAULT_LFS_TOKEN_SECRET_FILE";
        let meta = std::fs::metadata(path).map_err(|e| format!("{name}: {e}"))?;
        if meta.permissions().mode() & 0o077 != 0 {
            return Err(format!("{name}: must not be readable by group or others (chmod 600)"));
        }
        let bytes = std::fs::read(path).map_err(|e| format!("{name}: {e}"))?;
        let trimmed = bytes.trim_ascii().to_vec();
        if trimmed.len() < 32 {
            return Err(format!("{name}: must hold at least 32 bytes"));
        }
        Ok(trimmed)
    }

    fn random_secret() -> Result<Vec<u8>, String> {
        let mut key = vec![0u8; 32];
        ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut key)
            .map_err(|_| "no system randomness for the LFS token key".to_owned())?;
        Ok(key)
    }

    /// Binds and runs the SSH server when `GITVAULT_SSH_BIND` is set.
    ///
    /// # Parameters:
    /// - `cfg`: the server configuration.
    /// - `full`: the application state.
    ///
    /// # Returns
    /// The server task, or `None` without SSH.
    ///
    /// # Errors
    /// When the host key cannot be loaded or the address cannot be bound.
    async fn start_ssh(cfg: &Config, full: Arc<Full>) -> Result<Option<tokio::task::JoinHandle<()>>, String> {
        let Some(ssh) = &cfg.git.ssh else { return Ok(None) };
        let key = HostKey::load(&ssh.host_key, ssh.generate_host_key)?;
        let listener = tokio::net::TcpListener::bind(ssh.bind).await.map_err(|e| format!("{}: {e}", ssh.bind))?;
        eprintln!(
            "gitvault-server: SSH on {} (host key {}, clone URLs {}owner/name.git)",
            listener.local_addr().map_err(|e| e.to_string())?,
            ssh.host_key.display(),
            ssh.url_base
        );
        let server = SshServer::new(full, SshSettings::new(key));
        Ok(Some(tokio::spawn(async move {
            if let Err(e) = server.run(listener).await {
                eprintln!("gitvault-server: SSH server stopped: {e}");
            }
        })))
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

/// The Actions engine's settings.
struct ActionsHost;

impl ActionsHost {
    /// The runner service URL, the log directory and the secrets keyring
    /// codec (which seals the engine's keys).
    ///
    /// # Parameters:
    /// - `cfg`: the server configuration.
    /// - `loaded`: the loaded outbound settings (the codec).
    ///
    /// # Returns
    /// The settings.
    fn config(cfg: &Config, loaded: &outbound::Outbound) -> ActionsConfig {
        ActionsConfig {
            service_url: Some(cfg.actions_service_url.clone()),
            root: cfg.actions_root.clone(),
            codec: Some(loaded.codec.clone()),
        }
    }
}

/// Web sign-in settings; reads the pepper file (never printed).
fn signin_settings(cfg: &Config, loaded: &outbound::Outbound) -> Result<SignInSettings, String> {
    let mut s = SignInSettings::for_web_base(&cfg.web_base);
    s.codec = loaded.codec.clone();
    s.smtp = loaded.smtp.clone();
    s.secure_cookies = cfg.secure_cookies;
    s.trust_client_ip_header = cfg.trust_client_ip_header;
    s.mail_dir = cfg.dev_mail_dir.clone();
    if let Some(path) = &cfg.password_pepper_file {
        use std::os::unix::fs::PermissionsExt;
        let meta = std::fs::metadata(path).map_err(|e| format!("GITVAULT_PASSWORD_PEPPER_FILE: {e}"))?;
        if meta.permissions().mode() & 0o077 != 0 {
            return Err("GITVAULT_PASSWORD_PEPPER_FILE: must not be readable by group or others".into());
        }
        let raw = std::fs::read(path).map_err(|e| format!("GITVAULT_PASSWORD_PEPPER_FILE: {e}"))?;
        let pepper = raw.trim_ascii().to_vec();
        if pepper.len() < 16 {
            return Err("GITVAULT_PASSWORD_PEPPER_FILE: must hold at least 16 bytes".into());
        }
        s.pepper = Some(pepper);
    }
    Ok(s)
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
    if let Some(pw_file) = &cfg.dev_seed_password_file {
        if let Err(e) = dev_seed::seed_password(full, pw_file).await {
            eprintln!("gitvault-server: development seed failed: {e}");
            std::process::exit(2);
        }
        eprintln!("gitvault-server: DEVELOPMENT SEED: password for {:?} written to {}", dev_seed::DEV_USER_LOGIN, pw_file.display());
    }
    eprintln!(
        "gitvault-server: DEVELOPMENT SEED: user {:?}, repository {}/{} (id {}) with issues, a pull request{}, organization {:?}; token written to {}",
        dev_seed::DEV_USER_LOGIN,
        dev_seed::DEV_USER_LOGIN,
        dev_seed::DEV_REPO_NAME,
        dev_seed::DEV_REPO_ID,
        if cfg.mysql_url.is_some() { "" } else { " and a release" },
        dev_seed::DEV_ORG_LOGIN,
        file.display()
    );
}

async fn serve(cfg: &Config, state: Arc<Full>, writes: bool) -> std::io::Result<()> {
    let listener = tokio::net::TcpListener::bind(cfg.bind).await?;
    // Config holds no secrets, so the summary is safe to print.
    eprintln!(
        "gitvault-server: listening on {} (api {}, web {}, git root {}, hooks {}, writes {}, cookies {}, mail {})",
        listener.local_addr()?,
        cfg.api_base,
        cfg.web_base,
        cfg.git_root.display(),
        cfg.hooks_dir.as_ref().map_or("none".into(), |d| d.display().to_string()),
        match (writes, cfg.mysql_url.is_some()) {
            (false, _) => "refused (503)",
            (true, false) => "ENABLED (in memory, lost on exit)",
            (true, true) => "enabled",
        },
        if cfg.secure_cookies { "secure" } else { "NOT SECURE (plain-HTTP development)" },
        match (&cfg.outbound.smtp, &cfg.dev_mail_dir) {
            (Some(s), _) => format!("smtp {}:{} ({:?})", s.host, s.port, s.security),
            (None, Some(d)) => d.display().to_string(),
            (None, None) => "in memory".into(),
        },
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
