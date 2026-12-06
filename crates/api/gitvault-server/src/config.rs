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
//! | `GITVAULT_GIT_MAX_PACK_BYTES` | no | `2147483648` (2 GiB): the largest pack a push may send (HTTP and SSH) |
//! | `GITVAULT_GIT_TIMEOUT_SECS` | no | `600`: the longest a fetch or push may take |
//! | `GITVAULT_GIT_MAX_CONCURRENT` | no | `32`: fetches and pushes served at once (HTTP and SSH); more are refused (HTTP 503) instead of queued |
//! | `GITVAULT_SSH_BIND` | no | none: no SSH server. An address such as `0.0.0.0:2222` serves git over SSH (`git-upload-pack`, `git-receive-pack`, `git-lfs-authenticate`) for registered keys |
//! | `GITVAULT_SSH_HOST_KEY` | with `GITVAULT_SSH_BIND` | the server's host key: an unencrypted OpenSSH private key file, mode 0600 |
//! | `GITVAULT_SSH_GENERATE_HOST_KEY` | no | `false`. `true` creates an Ed25519 host key at `GITVAULT_SSH_HOST_KEY` when the file does not exist. Development only: clients pin host keys, so production keys are provisioned |
//! | `GITVAULT_SSH_PUBLIC_HOST` | no | the web base's host with the `GITVAULT_SSH_BIND` port: the `host[:port]` rendered in `ssh_url` (`git@host:owner/name.git` on port 22, `ssh://git@host:port/owner/name.git` otherwise) |
//! | `GITVAULT_LFS_ROOT` | no | none: Git LFS answers that it is disabled. An existing directory where LFS objects are stored |
//! | `GITVAULT_LFS_TOKEN_SECRET_FILE` | no | a random key per process (LFS links and SSH LFS grants then stop working on restart and do not work across replicas). A file of at least 32 bytes, mode 0600, read at startup; its content is never printed |
//! | `GITVAULT_LFS_MAX_OBJECT_BYTES` | no | `5368709120` (5 GiB): the largest LFS object accepted |
//!
//! No setting here is a secret (`GITVAULT_LFS_TOKEN_SECRET_FILE` names a
//! file that holds one). `GITVAULT_MYSQL_URL` would hold one (a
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
    /// The git transports and LFS.
    pub git: GitHostConfig,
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
        let git = GitHostConfig::from_lookup(&get, &web_base)?;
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
            git,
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
