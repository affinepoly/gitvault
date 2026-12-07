//! Typed configuration, parsed once at startup (fundamental 11, decisions 1
//! and 2). This is the only module that reads the environment. A missing or
//! invalid value is an error before any connection is made. Same rules as
//! `gitvault-server/src/config.rs`.
//!
//! | Variable | Required | Default |
//! |---|---|---|
//! | `GITVAULT_MYSQL_URL` | yes | (secret) outbox, `ref_history`, `schemas/jobs` tables |
//! | `GITVAULT_HOOKS_MYSQL_URL` | no | `GITVAULT_MYSQL_URL` (secret) `schemas/webhooks` tables, dead letters |
//! | `GITVAULT_REPOSITORIES_MYSQL_URL` | no | `GITVAULT_MYSQL_URL` (secret) repositories and users, for webhook payloads |
//! | `GITVAULT_MYSQL_CA_FILE` | no | PEM file of the CA that signed the MySQL server certificate: connections then require TLS and verify the certificate (`VERIFY_CA`). Unset: the URL's `ssl-mode` (default `PREFERRED`). Read by `gitvault_store_mysql::MysqlConnection` |
//! | `GITVAULT_WORKER_CONSUMERS` | no | `webhooks,reconcile` (any of `webhooks`, `notify`, `pages`, `code-scanning`, `reconcile`) |
//! | `GITVAULT_WORKER_ID` | no | `<HOSTNAME>:<pid>` |
//! | `GITVAULT_GIT_ROOT` | with `reconcile` | (an existing directory of `<repo_id>.git` bare repositories) |
//! | `GITVAULT_WEB_BASE` | with `webhooks` | (`http(s)://host`, for payload URLs) |
//! | `GITVAULT_WEBHOOKS_CA_FILE` | no | (extra PEM roots trusted for `https://` hooks, besides the Mozilla roots) |
//! | `GITVAULT_WEBHOOKS_TIMEOUT_SECS` | no | `10` (one delivery attempt, connect to last byte) |
//! | `GITVAULT_WEBHOOKS_MAX_ATTEMPTS` | no | `5` (attempts per delivery, retries back off from 10 s to 10 min) |
//! | `GITVAULT_WEBHOOKS_BATCH` | no | `16` (deliveries claimed and sent concurrently per pass) |
//! | `GITVAULT_WEBHOOKS_ALLOW_LOOPBACK` | no | `false` |
//! | `GITVAULT_SECRETS_KEYRING` | with `webhooks` | (key directory or file, owner-only mode; see `gitvault_secrets::keyring`) |
//! | `GITVAULT_SECRETS_ACCEPT_PLAINTEXT` | no | `false` (read unencrypted secret values until `gitvault-admin secrets reencrypt` has run) |
//! | `GITVAULT_WORKER_BATCH` | no | `100` |
//! | `GITVAULT_WORKER_CONCURRENCY` | no | `8` |
//! | `GITVAULT_WORKER_LEASE_SECS` | no | `60` |
//! | `GITVAULT_WORKER_MAX_ATTEMPTS` | no | `8` |
//! | `GITVAULT_WORKER_BACKOFF_BASE_MS` | no | `1000` |
//! | `GITVAULT_WORKER_BACKOFF_CAP_MS` | no | `300000` |
//! | `GITVAULT_WORKER_POLL_MS` | no | `500` |
//! | `GITVAULT_WORKER_SHUTDOWN_GRACE_SECS` | no | `30` |
//! | `GITVAULT_WORKER_POOL_SIZE` | no | `10` (connections per pool) |
//!
//! The MySQL URLs are secrets (they carry a password). They are held in
//! [`Secret`], whose `Debug` prints `<redacted>`, and no error message
//! includes their value. `notify` is refused until production adapters for
//! the notifications `Directory` and `Outgoing` ports exist, and `pages`
//! (the Pages push consumer and build worker) until the Pages stores, build
//! queue and deployment statuses have MySQL adapters, and `code-scanning`
//! (SARIF processing) until the code scanning stores, queue and SARIF blob
//! store are shared with the server (MySQL adapters).

use std::fmt;
use std::path::PathBuf;
use std::time::Duration;

/// A value that must not reach logs.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<redacted>")
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Consumers {
    pub webhooks: bool,
    pub notify: bool,
    /// The Pages push consumer and build worker.
    pub pages: bool,
    /// The SARIF processing worker.
    pub code_scanning: bool,
    pub reconcile: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    pub mysql_url: Secret,
    pub hooks_mysql_url: Secret,
    pub repositories_mysql_url: Secret,
    pub consumers: Consumers,
    pub worker_id: String,
    pub git_root: Option<PathBuf>,
    pub web_base: Option<String>,
    pub allow_loopback: bool,
    /// `GITVAULT_WEBHOOKS_CA_FILE`.
    pub webhooks_ca_file: Option<PathBuf>,
    /// `GITVAULT_WEBHOOKS_TIMEOUT_SECS`.
    pub webhooks_timeout: Duration,
    /// `GITVAULT_WEBHOOKS_MAX_ATTEMPTS`.
    pub webhooks_max_attempts: u32,
    /// `GITVAULT_WEBHOOKS_BATCH`.
    pub webhooks_batch: usize,
    /// `GITVAULT_SECRETS_KEYRING`: where the keys for secrets at rest are.
    pub secrets_keyring: Option<PathBuf>,
    /// `GITVAULT_SECRETS_ACCEPT_PLAINTEXT`.
    pub secrets_accept_plaintext: bool,
    pub batch: usize,
    pub concurrency: usize,
    pub lease_ttl: Duration,
    pub max_attempts: u32,
    pub backoff_base: Duration,
    pub backoff_cap: Duration,
    pub poll_interval: Duration,
    pub shutdown_grace: Duration,
    pub pool_size: u32,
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

/// A `mysql://` URL. The value is never echoed.
fn parse_mysql_url(variable: &'static str, value: String) -> Result<Secret, ConfigError> {
    let rest = value.strip_prefix("mysql://").ok_or_else(|| err(variable, "must start with mysql://"))?;
    if rest.is_empty() {
        return Err(err(variable, "has no host"));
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

fn boolean(variable: &'static str, value: Option<String>) -> Result<bool, ConfigError> {
    match value.as_deref() {
        None | Some("false") => Ok(false),
        Some("true") => Ok(true),
        Some(_) => Err(err(variable, "must be true or false")),
    }
}

fn positive(variable: &'static str, value: Option<String>, default: u64) -> Result<u64, ConfigError> {
    match value {
        None => Ok(default),
        Some(v) => match v.parse::<u64>() {
            Ok(n) if n > 0 => Ok(n),
            _ => Err(err(variable, "must be a positive integer")),
        },
    }
}

impl Config {
    /// Reads the process environment.
    pub fn from_env() -> Result<Self, ConfigError> {
        let pid = std::process::id();
        Self::from_lookup(|k| std::env::var(k).ok(), pid)
    }

    /// Reads settings through `get`. Empty values count as unset. `pid` is
    /// used in the default worker id.
    pub fn from_lookup(get: impl Fn(&str) -> Option<String>, pid: u32) -> Result<Self, ConfigError> {
        let get = |k: &str| get(k).filter(|v| !v.is_empty());

        let mysql_url = parse_mysql_url(
            "GITVAULT_MYSQL_URL",
            get("GITVAULT_MYSQL_URL").ok_or_else(|| err("GITVAULT_MYSQL_URL", "is required"))?,
        )?;
        let hooks_mysql_url = match get("GITVAULT_HOOKS_MYSQL_URL") {
            Some(v) => parse_mysql_url("GITVAULT_HOOKS_MYSQL_URL", v)?,
            None => mysql_url.clone(),
        };
        let repositories_mysql_url = match get("GITVAULT_REPOSITORIES_MYSQL_URL") {
            Some(v) => parse_mysql_url("GITVAULT_REPOSITORIES_MYSQL_URL", v)?,
            None => mysql_url.clone(),
        };

        let mut consumers = Consumers { webhooks: false, notify: false, pages: false, code_scanning: false, reconcile: false };
        let list = get("GITVAULT_WORKER_CONSUMERS").unwrap_or_else(|| "webhooks,reconcile".into());
        for name in list.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            match name {
                "webhooks" => consumers.webhooks = true,
                "notify" => consumers.notify = true,
                "pages" => consumers.pages = true,
                "code-scanning" => consumers.code_scanning = true,
                "reconcile" => consumers.reconcile = true,
                _ => return Err(err("GITVAULT_WORKER_CONSUMERS", "must list webhooks, notify, pages, code-scanning or reconcile")),
            }
        }
        if !(consumers.webhooks || consumers.notify || consumers.pages || consumers.code_scanning || consumers.reconcile) {
            return Err(err("GITVAULT_WORKER_CONSUMERS", "lists no consumer"));
        }
        if consumers.notify {
            return Err(err(
                "GITVAULT_WORKER_CONSUMERS",
                "notify needs production Directory and Outgoing adapters, which are not built yet",
            ));
        }
        if consumers.pages {
            return Err(err(
                "GITVAULT_WORKER_CONSUMERS",
                "pages needs MySQL adapters for the Pages stores, build queue and deployment statuses, which are not built yet",
            ));
        }
        if consumers.code_scanning {
            return Err(err(
                "GITVAULT_WORKER_CONSUMERS",
                "code-scanning needs MySQL adapters for the code scanning stores and queue, which are not built yet",
            ));
        }

        let worker_id = match get("GITVAULT_WORKER_ID") {
            Some(v) if v.len() <= gitvault_store_mysql::jobs::MAX_OWNER_LEN => v,
            Some(_) => return Err(err("GITVAULT_WORKER_ID", "must be at most 128 bytes")),
            None => format!("{}:{pid}", get("HOSTNAME").unwrap_or_else(|| "worker".into())),
        };

        let git_root = match get("GITVAULT_GIT_ROOT").map(PathBuf::from) {
            Some(p) if !p.is_dir() => return Err(err("GITVAULT_GIT_ROOT", "is not a directory")),
            Some(p) => Some(p),
            None if consumers.reconcile => return Err(err("GITVAULT_GIT_ROOT", "is required by the reconcile consumer")),
            None => None,
        };

        let web_base = match get("GITVAULT_WEB_BASE") {
            Some(v) => Some(base_url("GITVAULT_WEB_BASE", v)?),
            None if consumers.webhooks => return Err(err("GITVAULT_WEB_BASE", "is required by the webhooks consumer")),
            None => None,
        };
        let webhooks_ca_file = match get("GITVAULT_WEBHOOKS_CA_FILE").map(PathBuf::from) {
            Some(p) if !p.is_file() => return Err(err("GITVAULT_WEBHOOKS_CA_FILE", "is not a file")),
            other => other,
        };
        let allow_loopback = boolean("GITVAULT_WEBHOOKS_ALLOW_LOOPBACK", get("GITVAULT_WEBHOOKS_ALLOW_LOOPBACK"))?;
        let secrets_keyring = get("GITVAULT_SECRETS_KEYRING").map(PathBuf::from);
        if consumers.webhooks && secrets_keyring.is_none() {
            return Err(err("GITVAULT_SECRETS_KEYRING", "is required by the webhooks consumer (hook secrets are encrypted)"));
        }
        let secrets_accept_plaintext = boolean("GITVAULT_SECRETS_ACCEPT_PLAINTEXT", get("GITVAULT_SECRETS_ACCEPT_PLAINTEXT"))?;

        let n = |var: &'static str, default: u64| positive(var, get(var), default);
        let backoff_base = Duration::from_millis(n("GITVAULT_WORKER_BACKOFF_BASE_MS", 1_000)?);
        let backoff_cap = Duration::from_millis(n("GITVAULT_WORKER_BACKOFF_CAP_MS", 300_000)?);
        if backoff_cap < backoff_base {
            return Err(err("GITVAULT_WORKER_BACKOFF_CAP_MS", "must not be below GITVAULT_WORKER_BACKOFF_BASE_MS"));
        }
        let max_attempts = n("GITVAULT_WORKER_MAX_ATTEMPTS", 8)?;
        let pool_size = n("GITVAULT_WORKER_POOL_SIZE", 10)?;
        let webhooks_max_attempts = u32::try_from(n("GITVAULT_WEBHOOKS_MAX_ATTEMPTS", 5)?)
            .map_err(|_| err("GITVAULT_WEBHOOKS_MAX_ATTEMPTS", "is too large"))?;
        Ok(Self {
            mysql_url,
            hooks_mysql_url,
            repositories_mysql_url,
            consumers,
            worker_id,
            git_root,
            web_base,
            allow_loopback,
            webhooks_ca_file,
            webhooks_timeout: Duration::from_secs(n("GITVAULT_WEBHOOKS_TIMEOUT_SECS", 10)?),
            webhooks_max_attempts,
            webhooks_batch: n("GITVAULT_WEBHOOKS_BATCH", 16)? as usize,
            secrets_keyring,
            secrets_accept_plaintext,
            batch: n("GITVAULT_WORKER_BATCH", 100)? as usize,
            concurrency: n("GITVAULT_WORKER_CONCURRENCY", 8)? as usize,
            lease_ttl: Duration::from_secs(n("GITVAULT_WORKER_LEASE_SECS", 60)?),
            max_attempts: u32::try_from(max_attempts).map_err(|_| err("GITVAULT_WORKER_MAX_ATTEMPTS", "is too large"))?,
            backoff_base,
            backoff_cap,
            poll_interval: Duration::from_millis(n("GITVAULT_WORKER_POLL_MS", 500)?),
            shutdown_grace: Duration::from_secs(n("GITVAULT_WORKER_SHUTDOWN_GRACE_SECS", 30)?),
            pool_size: u32::try_from(pool_size).map_err(|_| err("GITVAULT_WORKER_POOL_SIZE", "is too large"))?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    const URL: &str = "mysql://app:hunter2@db:3306/gitvault";

    fn load(pairs: &[(&str, &str)]) -> Result<Config, ConfigError> {
        let m: HashMap<String, String> = pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        Config::from_lookup(|k| m.get(k).cloned(), 42)
    }

    fn tmp() -> String {
        std::env::temp_dir().to_string_lossy().into_owned()
    }

    fn minimal() -> Vec<(&'static str, String)> {
        vec![
            ("GITVAULT_MYSQL_URL", URL.into()),
            ("GITVAULT_GIT_ROOT", tmp()),
            ("GITVAULT_WEB_BASE", "https://gitvault.example".into()),
            ("GITVAULT_SECRETS_KEYRING", tmp()),
        ]
    }

    fn with(extra: &[(&'static str, &str)]) -> Result<Config, ConfigError> {
        let mut pairs: Vec<(&str, String)> = minimal();
        for (k, v) in extra {
            pairs.retain(|(pk, _)| pk != k);
            pairs.push((k, v.to_string()));
        }
        let refs: Vec<(&str, &str)> = pairs.iter().map(|(k, v)| (*k, v.as_str())).collect();
        load(&refs)
    }

    #[test]
    fn defaults() {
        let c = with(&[]).unwrap();
        assert_eq!(c.consumers, Consumers { webhooks: true, notify: false, pages: false, code_scanning: false, reconcile: true });
        assert_eq!(c.worker_id, "worker:42");
        assert_eq!(c.hooks_mysql_url, c.mysql_url);
        assert_eq!(c.batch, 100);
        assert_eq!(c.max_attempts, 8);
        assert_eq!(c.backoff_cap, Duration::from_secs(300));
        assert!(!c.allow_loopback);
    }

    #[test]
    fn secrets_never_appear_in_debug_or_errors() {
        let c = with(&[]).unwrap();
        assert!(!format!("{c:?}").contains("hunter2"));
        let e = with(&[("GITVAULT_HOOKS_MYSQL_URL", "postgres://u:hunter2@x/db")]).unwrap_err();
        assert_eq!(e.variable, "GITVAULT_HOOKS_MYSQL_URL");
        assert!(!e.to_string().contains("hunter2"));
    }

    #[test]
    fn required_values() {
        assert_eq!(load(&[]).unwrap_err().variable, "GITVAULT_MYSQL_URL");
        let e = load(&[("GITVAULT_MYSQL_URL", URL), ("GITVAULT_WORKER_CONSUMERS", "reconcile")]).unwrap_err();
        assert_eq!(e.variable, "GITVAULT_GIT_ROOT");
        let e = load(&[("GITVAULT_MYSQL_URL", URL), ("GITVAULT_WORKER_CONSUMERS", "webhooks")]).unwrap_err();
        assert_eq!(e.variable, "GITVAULT_WEB_BASE");
        let e = with(&[("GITVAULT_SECRETS_KEYRING", "")]).unwrap_err();
        assert_eq!(e.variable, "GITVAULT_SECRETS_KEYRING");
        // Only the reconciler: no web base or webhook settings needed.
        let c = load(&[("GITVAULT_MYSQL_URL", URL), ("GITVAULT_WORKER_CONSUMERS", "reconcile"), ("GITVAULT_GIT_ROOT", &tmp())])
            .unwrap();
        assert!(!c.consumers.webhooks);
    }

    #[test]
    fn invalid_values() {
        for (var, value) in [
            ("GITVAULT_WORKER_CONSUMERS", "webhooks,cron"),
            ("GITVAULT_WORKER_CONSUMERS", " , "),
            ("GITVAULT_WORKER_CONSUMERS", "notify"),
            ("GITVAULT_WORKER_CONSUMERS", "pages"),
            ("GITVAULT_WORKER_CONSUMERS", "code-scanning"),
            ("GITVAULT_WORKER_BATCH", "0"),
            ("GITVAULT_WORKER_LEASE_SECS", "soon"),
            ("GITVAULT_WORKER_BACKOFF_CAP_MS", "10"),
            ("GITVAULT_WEBHOOKS_ALLOW_LOOPBACK", "yes"),
            ("GITVAULT_WEB_BASE", "gitvault.example"),
            ("GITVAULT_GIT_ROOT", "/definitely/not/here"),
            ("GITVAULT_WEBHOOKS_CA_FILE", "/definitely/not/here.pem"),
            ("GITVAULT_WEBHOOKS_MAX_ATTEMPTS", "0"),
            ("GITVAULT_SECRETS_ACCEPT_PLAINTEXT", "maybe"),
        ] {
            assert!(with(&[(var, value)]).is_err(), "{var}={value} accepted");
        }
    }
}
