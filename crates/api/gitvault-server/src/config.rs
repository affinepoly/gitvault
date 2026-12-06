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
//! | `GITVAULT_ALLOW_EPHEMERAL_WRITES` | no | `false`: every mutating request (anything but GET, HEAD and OPTIONS) is refused with 503, because every store but git is in memory and would lose the write on restart. `true` (or `1`) accepts them; for development only. A repository created through the API gets its bare git directory under `GITVAULT_GIT_ROOT`. |
//! | `GITVAULT_DEV_SEED_TOKEN_FILE` | no | none: no development seed. When set, a development user, a sample repository (with issues, a label, a comment, a second branch, an open pull request and a release) and an organization with a team are created (see `dev_seed.rs`), and a new random token is written to this path (which must not exist yet). Development only. |
//!
//! No setting here is a secret. `GITVAULT_MYSQL_URL` would hold one (a
//! password in the URL); MySQL is not wired into the server yet, so the
//! variable is refused, and its value is never echoed.

use std::fmt;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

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
        if get("GITVAULT_MYSQL_URL").is_some() {
            return Err(err(
                "GITVAULT_MYSQL_URL",
                "MySQL is not wired into the server yet; unset it to run with in-memory stores",
            ));
        }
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
            if f.exists() {
                return Err(err("GITVAULT_DEV_SEED_TOKEN_FILE", "already exists; remove it or pick a new path"));
            }
        }
        let allow_ephemeral_writes = match get("GITVAULT_ALLOW_EPHEMERAL_WRITES").as_deref() {
            None | Some("false" | "0") => false,
            Some("true" | "1") => true,
            Some(_) => return Err(err("GITVAULT_ALLOW_EPHEMERAL_WRITES", "must be true, false, 1 or 0")),
        };
        Ok(Self {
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
        })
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
    fn mysql_url_is_refused_without_echoing_it() {
        let root = tmp();
        let e = load(&[
            ("GITVAULT_API_BASE", "https://x.test"),
            ("GITVAULT_GIT_ROOT", &root),
            ("GITVAULT_MYSQL_URL", "mysql://u:hunter2@db/gv"),
        ])
        .unwrap_err();
        assert!(!e.to_string().contains("hunter2"));
        assert!(!format!("{e:?}").contains("hunter2"));
    }
}
