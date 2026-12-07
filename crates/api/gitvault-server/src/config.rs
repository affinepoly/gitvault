//! Typed configuration, parsed once at startup (fundamental 11, decisions 1
//! and 2). This is the only module that reads the environment. A missing or
//! invalid value is an error before the server binds.
//!
//! | Variable | Required | Default |
//! |---|---|---|
//! | `GITVAULT_BIND` | no | `127.0.0.1:8080` |
//! | `GITVAULT_API_BASE` | yes | |
//! | `GITVAULT_DOCS_BASE` | no | `https://docs.gitvault.com` |
//! | `GITVAULT_WEB_BASE` | no | the API base without a leading `api.` host label |
//! | `GITVAULT_AVATARS_BASE` | no | the web base with an `avatars.` host label, or `{web base}/avatars` on an IP or localhost base. This server serves the identicons at `/avatars/u/{id}` and `/avatars/{login}`, and at `/u/{id}` and `/{login}` for requests whose `Host` is a separate avatars host (`gitvault_app::avatars`) |
//! | `GITVAULT_GIT_ROOT` | yes | (an existing directory of `<repo_id>.git` bare repositories) |
//! | `GITVAULT_HOOKS_DIR` | no | none: no pre-receive hooks run |
//! | `GITVAULT_HOOK_TIMEOUT_SECS` | no | `30` |
//! | `GITVAULT_MYSQL_URL_FILE` | no | path to a file holding the MySQL URL (`mysql://...`, a secret). Preferred over `GITVAULT_MYSQL_URL`. When set, every domain that has a MySQL adapter persists in that database (`gitvault_app::persistence`); the others stay in memory and are listed at startup |
//! | `GITVAULT_MYSQL_URL` | no | the MySQL URL itself; not with `_FILE` |
//! | `GITVAULT_MYSQL_CA_FILE` | no | PEM file of the CA that signed the MySQL server certificate: connections then require TLS and verify the certificate (`VERIFY_CA`). Unset: the URL's `ssl-mode` (default `PREFERRED`). Read by `gitvault_store_mysql::MysqlConnection` |
//! | `GITVAULT_ENV` | no | `development`, `test`, `staging` or `production`. Only needed for `GITVAULT_MIGRATE_ON_START` |
//! | `GITVAULT_MIGRATE_ON_START` | no | `false`. `true` applies pending `schemas/` migrations before serving; needs a MySQL URL and `GITVAULT_ENV=development` or `test` (deployments run `gitvault-admin migrate` instead, fundamental 11 decision 11) |
//! | `GITVAULT_SCHEMAS_DIR` | no | `schemas` (for `GITVAULT_MIGRATE_ON_START`) |
//! | `GITVAULT_ALLOW_EPHEMERAL_WRITES` | no | `false`. It protects in-memory data only. When a domain of the core write path (see `gitvault_app::persistence::WRITE_PATH`) is in memory, which is always the case without a MySQL URL, every mutating request (anything but GET, HEAD and OPTIONS) is refused with 503 unless this is `true` (or `1`); for development only. With a MySQL URL the core write path persists and writes are accepted without it; writes to the domains that are still in memory are accepted too and are lost on restart (startup lists those domains as EPHEMERAL). A repository created through the API gets its bare git directory under `GITVAULT_GIT_ROOT`. |
//! | `GITVAULT_DEV_SEED_TOKEN_FILE` | no | none: no development seed. When set, a development user, a sample repository (with issues, a label, a comment, a second branch, an open pull request and a release) and an organization with a team are created (see `dev_seed.rs`), and a new random token is written to this path. Development only. In memory the path must not exist yet. On MySQL the seed runs only on an empty database (no users) and then needs a path that does not exist; on a database that already has users it is skipped. The file is never overwritten. |
//! | `GITVAULT_GIT_MAX_PACK_BYTES` | no | `2147483648` (2 GiB): the largest pack a push may send (HTTP and SSH) |
//! | `GITVAULT_GIT_TIMEOUT_SECS` | no | `600`: the longest a fetch or push may take |
//! | `GITVAULT_GIT_MAX_CONCURRENT` | no | `32`: fetches and pushes served at once (HTTP and SSH); more are refused (HTTP 503) instead of queued |
//! | `GITVAULT_SSH_BIND` | no | none: no SSH server. An address such as `0.0.0.0:2222` serves git over SSH (`git-upload-pack`, `git-receive-pack`, `git-lfs-authenticate`) for registered keys |
//! | `GITVAULT_SSH_HOST_KEY` | with `GITVAULT_SSH_BIND` | the server's host key: an unencrypted OpenSSH private key file, mode 0600 |
//! | `GITVAULT_SSH_GENERATE_HOST_KEY` | no | `false`. `true` creates an Ed25519 host key at `GITVAULT_SSH_HOST_KEY` when the file does not exist. Development only: clients pin host keys, so production keys are provisioned |
//! | `GITVAULT_SSH_PUBLIC_HOST` | no | the web base's host with the `GITVAULT_SSH_BIND` port: the `host[:port]` rendered in `ssh_url` (`git@host:owner/name.git` on port 22, `ssh://git@host:port/owner/name.git` otherwise) |
//! | `GITVAULT_LFS_ROOT` | no | none: Git LFS answers that it is disabled. An existing directory where LFS objects are stored |
//! | `GITVAULT_LFS_TOKEN_SECRET_FILE` | no | a random key per process (LFS links and SSH LFS grants then stop working on restart and do not work across replicas). A file of at least 32 bytes, mode 0600, read at startup; its content is never printed |
//! | `GITVAULT_CODE_SCANNING_ROOT` | no | none: uploaded SARIF files are kept in memory. An existing directory where uploaded SARIF files (gzip) are stored. Nothing in them is ever fetched or used as a path |
//! | `GITVAULT_LFS_MAX_OBJECT_BYTES` | no | `5368709120` (5 GiB): the largest LFS object accepted |
//! | `GITVAULT_ACTIONS_SERVICE_URL` | no | the web base: the base URL self-hosted runners reach this server at (`config.sh --url <this>/<owner>/<repo>`); every URL handed to a runner is built from it |
//! | `GITVAULT_ACTIONS_ROOT` | no | none: Actions job logs are kept in memory. An existing directory where job logs are stored |
//!
//! | `GITVAULT_SECURE_COOKIES` | no | `true` on an `https://` web base, `false` on `http://`. Session and CSRF cookies are `Secure` and `__Host-` prefixed when true. `false` is refused on an `https://` web base; it exists only for plain-HTTP development, where browsers drop `Secure` cookies |
//! | `GITVAULT_TRUST_CLIENT_IP_HEADER` | no | `false`: the client address for sign-in limits and session records is the TCP peer. `true` takes `X-Client-IP`, only behind a proxy that sets it and strips the client's own |
//! | `GITVAULT_PASSWORD_PEPPER_FILE` | no | none. A file (not readable by group or others) whose contents are mixed into every password hash; changing it invalidates every password |
//! | `GITVAULT_DEV_MAIL_DIR` | no | none: mail (password reset links, notices) is kept in memory and never sent. When set, each message is written to a mode-0600 `.eml` file in this directory. Development only |
//! | `GITVAULT_DEV_SEED_PASSWORD_FILE` | no | none. With the development seed, a random password for the development user is written to this path (which must not exist yet), and the user gets the verified email `dev@example.invalid` |
//!
//! The secrets key ring, SMTP and webhook delivery settings are listed in
//! `outbound.rs`, the Pages build engine settings in `pages.rs`.
//!
//! The MySQL URL holds a password: it is read from the file or variable,
//! kept in a [`Secret`] (redacted in `Debug`), and never echoed in errors or logs.
//! `GITVAULT_LFS_TOKEN_SECRET_FILE` and `GITVAULT_PASSWORD_PEPPER_FILE` name
//! files that hold a secret; their content is never printed.

use std::fmt;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

/// A secret string. `Debug` redacts it.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret([REDACTED])")
    }
}

/// `GITVAULT_ENV`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Environment {
    Development,
    Test,
    Staging,
    Production,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    pub bind: SocketAddr,
    pub api_base: String,
    pub docs_base: String,
    pub web_base: String,
    pub avatars_base: String,
    pub git_root: PathBuf,
    pub hooks_dir: Option<PathBuf>,
    pub hook_timeout: Duration,
    pub dev_seed_token_file: Option<PathBuf>,
    /// `GITVAULT_ALLOW_EPHEMERAL_WRITES`.
    pub allow_ephemeral_writes: bool,
    /// `GITVAULT_MYSQL_URL_FILE` or `GITVAULT_MYSQL_URL`.
    pub mysql_url: Option<Secret>,
    pub environment: Option<Environment>,
    /// `GITVAULT_MIGRATE_ON_START`.
    pub migrate_on_start: bool,
    pub schemas_dir: PathBuf,
    /// The git transports and LFS.
    pub git: GitHostConfig,
    /// `GITVAULT_SECURE_COOKIES`.
    pub secure_cookies: bool,
    /// `GITVAULT_TRUST_CLIENT_IP_HEADER`.
    pub trust_client_ip_header: bool,
    /// `GITVAULT_PASSWORD_PEPPER_FILE`.
    pub password_pepper_file: Option<PathBuf>,
    /// `GITVAULT_DEV_MAIL_DIR`.
    pub dev_mail_dir: Option<PathBuf>,
    /// `GITVAULT_DEV_SEED_PASSWORD_FILE`.
    pub dev_seed_password_file: Option<PathBuf>,
    /// Secrets key ring, SMTP and webhook delivery (`outbound.rs`).
    pub outbound: crate::outbound::OutboundConfig,
    /// The Pages build engine (`pages.rs`).
    pub pages: gitvault_app::mount::repo::pages_engine::PagesEngineSettings,
    /// `GITVAULT_CODE_SCANNING_ROOT`.
    pub code_scanning_root: Option<PathBuf>,
    /// `GITVAULT_ACTIONS_SERVICE_URL`.
    pub actions_service_url: String,
    /// `GITVAULT_ACTIONS_ROOT`.
    pub actions_root: Option<PathBuf>,
}

/// Settings of git over HTTP and SSH, and of LFS.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitHostConfig {
    pub max_pack_bytes: u64,
    pub timeout: Duration,
    pub max_concurrent: usize,
    pub ssh: Option<SshConfig>,
    pub lfs_root: Option<PathBuf>,
    pub lfs_token_secret_file: Option<PathBuf>,
    pub lfs_max_object_bytes: u64,
}

/// The SSH listener.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SshConfig {
    pub bind: SocketAddr,
    pub host_key: PathBuf,
    pub generate_host_key: bool,
    /// What `ssh_url` starts with: `git@host:` or `ssh://git@host:port/`.
    pub url_base: String,
}

#[derive(Debug, PartialEq, Eq)]
pub struct ConfigError {
    pub variable: &'static str,
    pub problem: String,
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.variable, self.problem)
    }
}

impl std::error::Error for ConfigError {}

fn err(variable: &'static str, problem: impl Into<String>) -> ConfigError {
    ConfigError { variable, problem: problem.into() }
}

/// `true`/`1` or `false`/`0`; unset is false.
fn flag(value: Option<String>, variable: &'static str) -> Result<bool, ConfigError> {
    match value.as_deref() {
        None | Some("false" | "0") => Ok(false),
        Some("true" | "1") => Ok(true),
        Some(_) => Err(err(variable, "must be true, false, 1 or 0")),
    }
}

/// Reads a secret file; trailing newlines are dropped. The path may be
/// echoed in errors, the content never is.
fn read_secret_file(variable: &'static str, path: &str) -> Result<Secret, ConfigError> {
    let text = std::fs::read_to_string(path).map_err(|e| err(variable, format!("cannot read {path}: {}", e.kind())))?;
    let value = text.trim_end_matches(['\n', '\r']).to_owned();
    if value.is_empty() {
        return Err(err(variable, format!("{path} is empty")));
    }
    Ok(Secret(value))
}

/// An `http(s)://host[/path]` base without a trailing slash.
fn base_url(variable: &'static str, value: String) -> Result<String, ConfigError> {
    let rest = value
        .strip_prefix("https://")
        .or_else(|| value.strip_prefix("http://"))
        .ok_or_else(|| err(variable, "must start with http:// or https://"))?;
    if rest.is_empty() || rest.starts_with('/') {
        return Err(err(variable, "has no host"));
    }
    if value.ends_with('/') {
        return Err(err(variable, "must not end with a slash"));
    }
    Ok(value)
}

/// `scheme://host...` with `label.` put in front of the host, after removing
/// a leading `api.`.
fn with_host_label(base: &str, label: &str) -> String {
    match base.split_once("://") {
        Some((scheme, rest)) => {
            let rest = rest.strip_prefix("api.").unwrap_or(rest);
            if !label.is_empty() && !takes_host_label(rest) {
                // An IP address or localhost cannot take a subdomain (browsers reject
                // `avatars.127.0.0.1`), so use the path form, as an appliance without
                // subdomain isolation does: `http://10.0.0.5/avatars`.
                return format!("{scheme}://{}/{}", rest.trim_end_matches('/'), label.trim_end_matches('.'));
            }
            format!("{scheme}://{label}{rest}")
        }
        None => base.to_owned(),
    }
}

/// Whether the authority at the start of `rest` is a DNS name that can take a label.
fn takes_host_label(rest: &str) -> bool {
    let authority = rest.split('/').next().unwrap_or("");
    if authority.starts_with('[') {
        return false; // IPv6 literal
    }
    let host = authority.rsplit_once(':').map_or(authority, |(h, _)| h);
    let last = host.rsplit('.').next().unwrap_or("");
    !(host.eq_ignore_ascii_case("localhost") || last.chars().all(|c| c.is_ascii_digit()))
}

impl Config {
    /// Reads the process environment.
    pub fn from_env() -> Result<Self, ConfigError> {
        Self::from_lookup(|k| std::env::var(k).ok())
    }

    /// Reads settings through `get`. Empty values count as unset.
    pub fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Result<Self, ConfigError> {
        let get = |k: &str| get(k).filter(|v| !v.is_empty());
        let mysql_url = match (get("GITVAULT_MYSQL_URL"), get("GITVAULT_MYSQL_URL_FILE")) {
            (Some(_), Some(_)) => {
                return Err(err("GITVAULT_MYSQL_URL", "set either GITVAULT_MYSQL_URL or GITVAULT_MYSQL_URL_FILE, not both"))
            }
            (Some(v), None) => Some(Secret(v)),
            (None, Some(path)) => Some(read_secret_file("GITVAULT_MYSQL_URL_FILE", &path)?),
            (None, None) => None,
        };
        if let Some(url) = &mysql_url {
            if !url.expose().starts_with("mysql://") {
                return Err(err("GITVAULT_MYSQL_URL", "must start with mysql://"));
            }
        }
        let environment = match get("GITVAULT_ENV").as_deref() {
            None => None,
            Some("development") => Some(Environment::Development),
            Some("test") => Some(Environment::Test),
            Some("staging") => Some(Environment::Staging),
            Some("production") => Some(Environment::Production),
            Some(_) => return Err(err("GITVAULT_ENV", "must be development, test, staging or production")),
        };
        let migrate_on_start = flag(get("GITVAULT_MIGRATE_ON_START"), "GITVAULT_MIGRATE_ON_START")?;
        if migrate_on_start {
            if mysql_url.is_none() {
                return Err(err("GITVAULT_MIGRATE_ON_START", "needs GITVAULT_MYSQL_URL_FILE or GITVAULT_MYSQL_URL"));
            }
            if !matches!(environment, Some(Environment::Development | Environment::Test)) {
                return Err(err(
                    "GITVAULT_MIGRATE_ON_START",
                    "is for development only: needs GITVAULT_ENV=development or test (deployments run gitvault-admin migrate)",
                ));
            }
        }
        let schemas_dir = PathBuf::from(get("GITVAULT_SCHEMAS_DIR").unwrap_or_else(|| "schemas".into()));
        let bind = match get("GITVAULT_BIND") {
            None => SocketAddr::from(([127, 0, 0, 1], 8080)),
            Some(v) => v.parse().map_err(|_| err("GITVAULT_BIND", "must be an address such as 0.0.0.0:8080"))?,
        };
        let api_base = base_url(
            "GITVAULT_API_BASE",
            get("GITVAULT_API_BASE").ok_or_else(|| err("GITVAULT_API_BASE", "is required"))?,
        )?;
        let docs_base = base_url(
            "GITVAULT_DOCS_BASE",
            get("GITVAULT_DOCS_BASE").unwrap_or_else(|| "https://docs.gitvault.com".into()),
        )?;
        let web_base = base_url(
            "GITVAULT_WEB_BASE",
            get("GITVAULT_WEB_BASE").unwrap_or_else(|| with_host_label(&api_base, "")),
        )?;
        let avatars_base = base_url(
            "GITVAULT_AVATARS_BASE",
            get("GITVAULT_AVATARS_BASE").unwrap_or_else(|| with_host_label(&web_base, "avatars.")),
        )?;
        let git_root = PathBuf::from(get("GITVAULT_GIT_ROOT").ok_or_else(|| err("GITVAULT_GIT_ROOT", "is required"))?);
        if !git_root.is_dir() {
            return Err(err("GITVAULT_GIT_ROOT", "is not a directory"));
        }
        let hooks_dir = get("GITVAULT_HOOKS_DIR").map(PathBuf::from);
        if let Some(d) = &hooks_dir {
            if !d.is_dir() {
                return Err(err("GITVAULT_HOOKS_DIR", "is not a directory"));
            }
        }
        let hook_timeout = match get("GITVAULT_HOOK_TIMEOUT_SECS") {
            None => Duration::from_secs(30),
            Some(v) => match v.parse::<u64>() {
                Ok(n) if n > 0 => Duration::from_secs(n),
                _ => return Err(err("GITVAULT_HOOK_TIMEOUT_SECS", "must be a positive number of seconds")),
            },
        };
        let dev_seed_token_file = get("GITVAULT_DEV_SEED_TOKEN_FILE").map(PathBuf::from);
        if let Some(f) = &dev_seed_token_file {
            // On MySQL an existing file means "already seeded": the seed is
            // skipped at startup and the file is left alone.
            if f.exists() && mysql_url.is_none() {
                return Err(err("GITVAULT_DEV_SEED_TOKEN_FILE", "already exists; remove it or pick a new path"));
            }
        }
        let allow_ephemeral_writes = flag(get("GITVAULT_ALLOW_EPHEMERAL_WRITES"), "GITVAULT_ALLOW_EPHEMERAL_WRITES")?;
        let git = GitHostConfig::from_lookup(&get, &web_base)?;
        let opt_flag = |variable: &'static str| -> Result<Option<bool>, ConfigError> {
            match get(variable).as_deref() {
                None => Ok(None),
                Some("false" | "0") => Ok(Some(false)),
                Some("true" | "1") => Ok(Some(true)),
                Some(_) => Err(err(variable, "must be true, false, 1 or 0")),
            }
        };
        let https = web_base.starts_with("https://");
        let secure_cookies = match opt_flag("GITVAULT_SECURE_COOKIES")? {
            None => https,
            Some(false) if https => {
                return Err(err("GITVAULT_SECURE_COOKIES", "cannot be false on an https:// web base"));
            }
            Some(v) => v,
        };
        let trust_client_ip_header = opt_flag("GITVAULT_TRUST_CLIENT_IP_HEADER")?.unwrap_or(false);
        let password_pepper_file = get("GITVAULT_PASSWORD_PEPPER_FILE").map(PathBuf::from);
        if let Some(f) = &password_pepper_file {
            if !f.is_file() {
                return Err(err("GITVAULT_PASSWORD_PEPPER_FILE", "is not a file"));
            }
        }
        let dev_mail_dir = get("GITVAULT_DEV_MAIL_DIR").map(PathBuf::from);
        let dev_seed_password_file = get("GITVAULT_DEV_SEED_PASSWORD_FILE").map(PathBuf::from);
        if let Some(f) = &dev_seed_password_file {
            if dev_seed_token_file.is_none() {
                return Err(err("GITVAULT_DEV_SEED_PASSWORD_FILE", "needs GITVAULT_DEV_SEED_TOKEN_FILE"));
            }
            if f.exists() {
                return Err(err("GITVAULT_DEV_SEED_PASSWORD_FILE", "already exists; remove it or pick a new path"));
            }
        }
        let outbound = crate::outbound::OutboundConfig::from_lookup(&get, mysql_url.is_some()).map_err(|(v, p)| err(v, p))?;
        let pages = crate::pages::PagesConfig::from_lookup(&get).map_err(|(v, p)| err(v, p))?;
        let code_scanning_root = get("GITVAULT_CODE_SCANNING_ROOT").map(PathBuf::from);
        if code_scanning_root.as_ref().is_some_and(|d| !d.is_dir()) {
            return Err(err("GITVAULT_CODE_SCANNING_ROOT", "is not a directory"));
        }
        let actions_service_url =
            base_url("GITVAULT_ACTIONS_SERVICE_URL", get("GITVAULT_ACTIONS_SERVICE_URL").unwrap_or_else(|| web_base.clone()))?;
        let actions_root = get("GITVAULT_ACTIONS_ROOT").map(PathBuf::from);
        if actions_root.as_ref().is_some_and(|d| !d.is_dir()) {
            return Err(err("GITVAULT_ACTIONS_ROOT", "is not a directory"));
        }
        Ok(Self {
            outbound,
            pages,
            code_scanning_root,
            actions_service_url,
            actions_root,
            secure_cookies,
            trust_client_ip_header,
            password_pepper_file,
            dev_mail_dir,
            dev_seed_password_file,
            bind,
            api_base,
            docs_base,
            web_base,
            avatars_base,
            git_root,
            hooks_dir,
            hook_timeout,
            dev_seed_token_file,
            allow_ephemeral_writes,
            git,
            mysql_url,
            environment,
            migrate_on_start,
            schemas_dir,
        })
    }
}

impl GitHostConfig {
    /// A positive number, or the default when unset.
    fn positive(get: &impl Fn(&str) -> Option<String>, variable: &'static str, default: u64) -> Result<u64, ConfigError> {
        match get(variable) {
            None => Ok(default),
            Some(v) => match v.parse::<u64>() {
                Ok(n) if n > 0 => Ok(n),
                _ => Err(err(variable, "must be a positive integer")),
            },
        }
    }

    fn flag(get: &impl Fn(&str) -> Option<String>, variable: &'static str) -> Result<bool, ConfigError> {
        match get(variable).as_deref() {
            None | Some("false" | "0") => Ok(false),
            Some("true" | "1") => Ok(true),
            Some(_) => Err(err(variable, "must be true, false, 1 or 0")),
        }
    }

    /// Reads the git and LFS settings.
    ///
    /// # Parameters:
    /// - `get`: the lookup, empty values already removed.
    /// - `web_base`: the web base, whose host `ssh_url` uses by default.
    ///
    /// # Errors
    /// The first invalid setting.
    fn from_lookup(get: &impl Fn(&str) -> Option<String>, web_base: &str) -> Result<Self, ConfigError> {
        let max_pack_bytes = Self::positive(get, "GITVAULT_GIT_MAX_PACK_BYTES", 2 << 30)?;
        let timeout = Duration::from_secs(Self::positive(get, "GITVAULT_GIT_TIMEOUT_SECS", 600)?);
        let max_concurrent = Self::positive(get, "GITVAULT_GIT_MAX_CONCURRENT", 32)? as usize;
        let ssh = match get("GITVAULT_SSH_BIND") {
            None => None,
            Some(v) => {
                let bind: SocketAddr =
                    v.parse().map_err(|_| err("GITVAULT_SSH_BIND", "must be an address such as 0.0.0.0:2222"))?;
                let host_key = PathBuf::from(
                    get("GITVAULT_SSH_HOST_KEY").ok_or_else(|| err("GITVAULT_SSH_HOST_KEY", "is required with GITVAULT_SSH_BIND"))?,
                );
                let generate_host_key = Self::flag(get, "GITVAULT_SSH_GENERATE_HOST_KEY")?;
                if !generate_host_key && !host_key.is_file() {
                    return Err(err("GITVAULT_SSH_HOST_KEY", "does not exist (set GITVAULT_SSH_GENERATE_HOST_KEY=true in development)"));
                }
                let public = match get("GITVAULT_SSH_PUBLIC_HOST") {
                    Some(h) if SshConfig::valid_host(&h) => h,
                    Some(_) => return Err(err("GITVAULT_SSH_PUBLIC_HOST", "must be host or host:port")),
                    None => format!("{}:{}", SshConfig::web_host(web_base), bind.port()),
                };
                Some(SshConfig { bind, host_key, generate_host_key, url_base: SshConfig::url_base(&public) })
            }
        };
        let lfs_root = get("GITVAULT_LFS_ROOT").map(PathBuf::from);
        if lfs_root.as_ref().is_some_and(|d| !d.is_dir()) {
            return Err(err("GITVAULT_LFS_ROOT", "is not a directory"));
        }
        let lfs_token_secret_file = get("GITVAULT_LFS_TOKEN_SECRET_FILE").map(PathBuf::from);
        if lfs_token_secret_file.as_ref().is_some_and(|f| !f.is_file()) {
            return Err(err("GITVAULT_LFS_TOKEN_SECRET_FILE", "is not a file"));
        }
        let lfs_max_object_bytes = Self::positive(get, "GITVAULT_LFS_MAX_OBJECT_BYTES", 5 << 30)?;
        Ok(Self { max_pack_bytes, timeout, max_concurrent, ssh, lfs_root, lfs_token_secret_file, lfs_max_object_bytes })
    }
}

impl SshConfig {
    /// The host of `web_base`, without its port.
    fn web_host(web_base: &str) -> &str {
        let authority = web_base.split("://").nth(1).unwrap_or(web_base).split('/').next().unwrap_or("");
        match authority.strip_prefix('[') {
            Some(rest) => rest.split_once(']').map_or(authority, |(ip, _)| &authority[..ip.len() + 2]),
            None => authority.split(':').next().unwrap_or(authority),
        }
    }

    /// Splits `host[:port]` (IPv6 hosts in brackets).
    fn split(public: &str) -> Option<(&str, Option<&str>)> {
        match public.strip_prefix('[') {
            Some(rest) => {
                let (ip, tail) = rest.split_once(']')?;
                let port = match tail {
                    "" => None,
                    t => Some(t.strip_prefix(':')?),
                };
                Some((&public[..ip.len() + 2], port))
            }
            None => Some(match public.split_once(':') {
                Some((h, p)) => (h, Some(p)),
                None => (public, None),
            }),
        }
    }

    /// `host` or `host:port`: a DNS name, IPv4 or bracketed IPv6 address.
    fn valid_host(public: &str) -> bool {
        let Some((host, port)) = Self::split(public) else { return false };
        let host_ok = !host.is_empty() && host.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b':' | b'[' | b']'));
        host_ok && port.is_none_or(|p| (1..=5).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_digit()))
    }

    /// The `ssh_url` prefix for `host[:port]`: scp form on port 22 (or
    /// without a port), the `ssh://` form otherwise.
    fn url_base(public: &str) -> String {
        match Self::split(public) {
            Some((host, None | Some("22"))) => format!("git@{host}:"),
            _ => format!("ssh://git@{public}/"),
        }
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn load(pairs: &[(&str, &str)]) -> Result<Config, ConfigError> {
        let m: HashMap<String, String> = pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        Config::from_lookup(|k| m.get(k).cloned())
    }

    fn tmp() -> String {
        std::env::temp_dir().to_string_lossy().into_owned()
    }

    #[test]
    fn defaults_derive_from_the_api_base() {
        let root = tmp();
        let c = load(&[("GITVAULT_API_BASE", "https://api.example.test"), ("GITVAULT_GIT_ROOT", &root)]).unwrap();
        assert_eq!(c.bind, "127.0.0.1:8080".parse().unwrap());
        assert_eq!(c.web_base, "https://example.test");
        assert_eq!(c.avatars_base, "https://avatars.example.test");
        assert_eq!(c.docs_base, "https://docs.gitvault.com");
        assert_eq!(c.hooks_dir, None);
        assert_eq!(c.hook_timeout, Duration::from_secs(30));
        assert!(!c.allow_ephemeral_writes, "writes are refused unless enabled");
    }

    #[test]
    fn ip_and_localhost_bases_use_the_path_form() {
        assert_eq!(with_host_label("http://127.0.0.1:8137", "avatars."), "http://127.0.0.1:8137/avatars");
        assert_eq!(with_host_label("http://[::1]:8080/", "avatars."), "http://[::1]:8080/avatars");
        assert_eq!(with_host_label("http://localhost:3000", "avatars."), "http://localhost:3000/avatars");
        assert_eq!(with_host_label("https://api.gitvault.example", "avatars."), "https://avatars.gitvault.example");
        assert_eq!(with_host_label("http://127.0.0.1:8137", ""), "http://127.0.0.1:8137");
    }

    #[test]
    fn ephemeral_writes_switch() {
        let root = tmp();
        let with = |v: &str| {
            load(&[("GITVAULT_API_BASE", "https://x.test"), ("GITVAULT_GIT_ROOT", &root), ("GITVAULT_ALLOW_EPHEMERAL_WRITES", v)])
        };
        assert!(with("true").unwrap().allow_ephemeral_writes);
        assert!(with("1").unwrap().allow_ephemeral_writes);
        assert!(!with("false").unwrap().allow_ephemeral_writes);
        assert_eq!(with("yes").unwrap_err().variable, "GITVAULT_ALLOW_EPHEMERAL_WRITES");
    }

    #[test]
    fn missing_and_invalid_values_fail_fast() {
        let root = tmp();
        assert_eq!(load(&[("GITVAULT_GIT_ROOT", &root)]).unwrap_err().variable, "GITVAULT_API_BASE");
        assert_eq!(load(&[("GITVAULT_API_BASE", "https://api.x.test")]).unwrap_err().variable, "GITVAULT_GIT_ROOT");
        let e = load(&[("GITVAULT_API_BASE", "ftp://x"), ("GITVAULT_GIT_ROOT", &root)]).unwrap_err();
        assert_eq!(e.variable, "GITVAULT_API_BASE");
        let e = load(&[("GITVAULT_API_BASE", "https://x.test/"), ("GITVAULT_GIT_ROOT", &root)]).unwrap_err();
        assert_eq!(e.variable, "GITVAULT_API_BASE");
        let e = load(&[("GITVAULT_API_BASE", "https://x.test"), ("GITVAULT_GIT_ROOT", &root), ("GITVAULT_BIND", "nope")])
            .unwrap_err();
        assert_eq!(e.variable, "GITVAULT_BIND");
        let e = load(&[("GITVAULT_API_BASE", "https://x.test"), ("GITVAULT_GIT_ROOT", "/definitely/not/here")])
            .unwrap_err();
        assert_eq!(e.variable, "GITVAULT_GIT_ROOT");
    }

    #[test]
    fn git_host_settings() {
        let root = tmp();
        let base = [("GITVAULT_API_BASE", "http://127.0.0.1:8097"), ("GITVAULT_GIT_ROOT", root.as_str())];
        let c = load(&base).unwrap();
        assert_eq!(c.git.ssh, None);
        assert_eq!(c.git.max_pack_bytes, 2 << 30);
        assert_eq!(c.git.max_concurrent, 32);
        assert_eq!(c.git.lfs_root, None);
        let with = |extra: &[(&str, &str)]| {
            let mut v = base.to_vec();
            v.extend_from_slice(extra);
            load(&v)
        };
        let key = std::env::temp_dir().join("gitvault-config-test-missing-key");
        let key = key.to_str().unwrap();
        assert_eq!(with(&[("GITVAULT_SSH_BIND", "127.0.0.1:2222")]).unwrap_err().variable, "GITVAULT_SSH_HOST_KEY");
        assert_eq!(
            with(&[("GITVAULT_SSH_BIND", "127.0.0.1:2222"), ("GITVAULT_SSH_HOST_KEY", key)]).unwrap_err().variable,
            "GITVAULT_SSH_HOST_KEY"
        );
        let ssh = with(&[("GITVAULT_SSH_BIND", "0.0.0.0:2222"), ("GITVAULT_SSH_HOST_KEY", key), ("GITVAULT_SSH_GENERATE_HOST_KEY", "true")])
            .unwrap()
            .git
            .ssh
            .unwrap();
        assert_eq!(ssh.url_base, "ssh://git@127.0.0.1:2222/");
        assert_eq!(SshConfig::url_base("gitvault.example:22"), "git@gitvault.example:");
        assert_eq!(SshConfig::url_base("gitvault.example"), "git@gitvault.example:");
        assert_eq!(SshConfig::url_base("[::1]:2222"), "ssh://git@[::1]:2222/");
        assert_eq!(SshConfig::web_host("http://[::1]:8080/x"), "[::1]");
        assert_eq!(SshConfig::web_host("https://gitvault.example"), "gitvault.example");
        let bad = with(&[
            ("GITVAULT_SSH_BIND", "0.0.0.0:2222"),
            ("GITVAULT_SSH_HOST_KEY", key),
            ("GITVAULT_SSH_GENERATE_HOST_KEY", "true"),
            ("GITVAULT_SSH_PUBLIC_HOST", "h/x"),
        ]);
        assert_eq!(bad.unwrap_err().variable, "GITVAULT_SSH_PUBLIC_HOST");
        assert_eq!(with(&[("GITVAULT_GIT_MAX_CONCURRENT", "0")]).unwrap_err().variable, "GITVAULT_GIT_MAX_CONCURRENT");
        assert_eq!(with(&[("GITVAULT_LFS_ROOT", "/definitely/not/here")]).unwrap_err().variable, "GITVAULT_LFS_ROOT");
        assert_eq!(with(&[("GITVAULT_LFS_ROOT", &root)]).unwrap().git.lfs_root, Some(PathBuf::from(&root)));
        assert_eq!(with(&[]).unwrap().code_scanning_root, None);
        assert_eq!(with(&[("GITVAULT_CODE_SCANNING_ROOT", "/definitely/not/here")]).unwrap_err().variable, "GITVAULT_CODE_SCANNING_ROOT");
        assert_eq!(with(&[("GITVAULT_CODE_SCANNING_ROOT", &root)]).unwrap().code_scanning_root, Some(PathBuf::from(&root)));
        // Actions: the runner service URL defaults to the web base.
        assert_eq!(c.actions_service_url, c.web_base);
        assert_eq!(c.actions_root, None);
        let a = with(&[("GITVAULT_ACTIONS_SERVICE_URL", "https://runners.example.test"), ("GITVAULT_ACTIONS_ROOT", &root)]).unwrap();
        assert_eq!((a.actions_service_url.as_str(), a.actions_root), ("https://runners.example.test", Some(PathBuf::from(&root))));
        assert_eq!(with(&[("GITVAULT_ACTIONS_ROOT", "/definitely/not/here")]).unwrap_err().variable, "GITVAULT_ACTIONS_ROOT");
        assert_eq!(with(&[("GITVAULT_ACTIONS_SERVICE_URL", "ftp://x")]).unwrap_err().variable, "GITVAULT_ACTIONS_SERVICE_URL");
    }

    #[test]
    fn cookie_security_follows_the_web_base() {
        let root = tmp();
        let with = |base: &str, v: Option<&str>| {
            let mut pairs = vec![("GITVAULT_API_BASE", base), ("GITVAULT_GIT_ROOT", root.as_str())];
            if let Some(v) = v {
                pairs.push(("GITVAULT_SECURE_COOKIES", v));
            }
            load(&pairs)
        };
        assert!(with("https://api.x.test", None).unwrap().secure_cookies);
        assert!(!with("http://127.0.0.1:8099", None).unwrap().secure_cookies);
        assert!(with("http://127.0.0.1:8099", Some("true")).unwrap().secure_cookies);
        assert_eq!(with("https://api.x.test", Some("false")).unwrap_err().variable, "GITVAULT_SECURE_COOKIES");
        let e = load(&[
            ("GITVAULT_API_BASE", "https://x.test"),
            ("GITVAULT_GIT_ROOT", &root),
            ("GITVAULT_DEV_SEED_PASSWORD_FILE", "/nonexistent/pw"),
        ])
        .unwrap_err();
        assert_eq!(e.variable, "GITVAULT_DEV_SEED_PASSWORD_FILE");
    }

    fn with(extra: &[(&str, &str)]) -> Result<Config, ConfigError> {
        let root = tmp();
        // The key ring is only checked for existence here (read at startup).
        let mut pairs = vec![
            ("GITVAULT_API_BASE", "https://x.test"),
            ("GITVAULT_GIT_ROOT", root.as_str()),
            ("GITVAULT_SECRETS_KEYRING", root.as_str()),
        ];
        pairs.extend_from_slice(extra);
        load(&pairs)
    }

    #[test]
    fn mysql_url_is_read_from_a_file_and_never_echoed() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("url");
        std::fs::write(&file, "mysql://u:hunter2@db/gv\n").unwrap();
        let file_s = file.to_string_lossy().into_owned();
        let c = with(&[("GITVAULT_MYSQL_URL_FILE", &file_s)]).unwrap();
        assert_eq!(c.mysql_url.as_ref().unwrap().expose(), "mysql://u:hunter2@db/gv");
        assert!(!format!("{c:?}").contains("hunter2"));
        let e = with(&[("GITVAULT_MYSQL_URL", "postgres://u:hunter2@db/gv")]).unwrap_err();
        assert!(!e.to_string().contains("hunter2") && !format!("{e:?}").contains("hunter2"));
        let e = with(&[("GITVAULT_MYSQL_URL", "mysql://a"), ("GITVAULT_MYSQL_URL_FILE", &file_s)]).unwrap_err();
        assert_eq!(e.variable, "GITVAULT_MYSQL_URL");
        assert!(with(&[("GITVAULT_MYSQL_URL_FILE", "/definitely/not/here")]).is_err());
    }

    #[test]
    fn migrate_on_start_is_for_development_with_mysql_only() {
        let url = ("GITVAULT_MYSQL_URL", "mysql://u:p@db/gv");
        let on = ("GITVAULT_MIGRATE_ON_START", "true");
        assert_eq!(with(&[on]).unwrap_err().variable, "GITVAULT_MIGRATE_ON_START");
        assert_eq!(with(&[on, url]).unwrap_err().variable, "GITVAULT_MIGRATE_ON_START");
        assert_eq!(with(&[on, url, ("GITVAULT_ENV", "production")]).unwrap_err().variable, "GITVAULT_MIGRATE_ON_START");
        let c = with(&[on, url, ("GITVAULT_ENV", "development")]).unwrap();
        assert!(c.migrate_on_start);
        assert_eq!(c.schemas_dir, PathBuf::from("schemas"));
    }

    #[test]
    fn an_existing_seed_token_file_is_refused_only_in_memory() {
        let dir = tempfile::tempdir().unwrap();
        let token = dir.path().join("token");
        std::fs::write(&token, "x").unwrap();
        let token = token.to_string_lossy().into_owned();
        let seed = ("GITVAULT_DEV_SEED_TOKEN_FILE", token.as_str());
        assert_eq!(with(&[seed]).unwrap_err().variable, "GITVAULT_DEV_SEED_TOKEN_FILE");
        assert!(with(&[seed, ("GITVAULT_MYSQL_URL", "mysql://u:p@db/gv")]).is_ok());
    }
}
