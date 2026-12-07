//! Typed configuration, parsed once at startup (fundamental 11, decisions 1
//! and 2). This is the only module that reads the environment. A missing or
//! invalid value is an error before anything is written.
//!
//! | Variable | Required | Default |
//! |---|---|---|
//! | `GITVAULT_ENV` | yes | `development`, `test`, `staging` or `production` |
//! | `GITVAULT_DEPLOYMENT_MODE` | no | `dotcom` (or `enterprise`) |
//! | `GITVAULT_GIT_ROOT` | yes | repository storage root; `setup` creates it |
//! | `GITVAULT_SCHEMAS_DIR` | no | `schemas` |
//! | `GITVAULT_MYSQL_URL_FILE` | no | path to a file holding the MySQL URL (secret) |
//! | `GITVAULT_MYSQL_URL` | no | the MySQL URL itself (secret); not with `_FILE` |
//! | `GITVAULT_MYSQL_CA_FILE` | no | PEM file of the CA that signed the MySQL server certificate: connections then require TLS and verify the certificate (`VERIFY_CA`). Unset: the URL's `ssl-mode` (default `PREFERRED`). Read by `gitvault_store_mysql::MysqlConnection` |
//! | `GITVAULT_INITIAL_ADMINS` | no | `login:email[,login:email...]` |
//! | `GITVAULT_STAFF_USER` | no | `true` on dotcom, `false` on enterprise |
//! | `GITVAULT_GIST_CLIENT_ID` | no | with `_HOST` and `_SECRET_FILE`, creates the Gist OAuth app |
//! | `GITVAULT_GIST_HOST` | no | |
//! | `GITVAULT_GIST_SECRET_FILE` | no | path to a file holding the Gist client secret |
//!
//! Without a MySQL URL the commands run against in-memory stores (nothing
//! persists; useful to check configuration), which is refused in
//! staging/production. Secret values are read from files or the
//! environment, never from argv, and never appear in errors or `Debug`.

use std::fmt;
use std::path::PathBuf;

use gitvault_setup::{accounts, DeploymentMode, Environment, GistConfig, InitialAdmin};

/// A secret string. `Debug` and `Display` redact it.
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

/// The server-side password pepper (`GITVAULT_PASSWORD_PEPPER_FILE`). `Debug`
/// redacts it.
#[derive(Clone, PartialEq, Eq)]
pub struct Pepper(Vec<u8>);

impl Pepper {
    /// Reads the pepper file with the server's rules: not readable by group or
    /// others, surrounding whitespace dropped, at least 16 bytes.
    ///
    /// # Parameters:
    /// - `path`: the file named by `GITVAULT_PASSWORD_PEPPER_FILE`.
    ///
    /// # Note
    /// The same bytes must reach the server, or passwords hashed here do not
    /// verify at sign-in.
    ///
    /// # Returns
    /// The pepper bytes.
    ///
    /// # Errors
    /// When the file is missing, too open, or shorter than 16 bytes. The content
    /// is never echoed.
    pub fn read(path: &str) -> Result<Self, ConfigError> {
        use std::os::unix::fs::PermissionsExt;
        const VAR: &str = "GITVAULT_PASSWORD_PEPPER_FILE";
        let meta = std::fs::metadata(path).map_err(|e| err(VAR, format!("cannot read {path}: {}", e.kind())))?;
        if meta.permissions().mode() & 0o077 != 0 {
            return Err(err(VAR, "must not be readable by group or others"));
        }
        let raw = std::fs::read(path).map_err(|e| err(VAR, format!("cannot read {path}: {}", e.kind())))?;
        let pepper = raw.trim_ascii().to_vec();
        if pepper.len() < 16 {
            return Err(err(VAR, "must hold at least 16 bytes"));
        }
        Ok(Self(pepper))
    }

    /// The pepper bytes.
    ///
    /// # Returns
    /// The bytes, for the password hasher only.
    pub fn expose(&self) -> &[u8] {
        &self.0
    }
}

impl fmt::Debug for Pepper {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Pepper([REDACTED])")
    }
}

#[derive(Clone, Debug)]
pub struct Config {
    pub environment: Environment,
    pub mode: DeploymentMode,
    pub git_root: PathBuf,
    pub schemas_dir: PathBuf,
    pub mysql_url: Option<Secret>,
    pub initial_admins: Vec<InitialAdmin>,
    pub staff_user: bool,
    pub gist: Option<GistConfig>,
    /// The password pepper, when the server uses one (`create-admin` hashes
    /// the one-time password with it).
    pub password_pepper: Option<Pepper>,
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

/// Reads a secret file; trailing newlines are dropped. The path may be
/// echoed in errors, the content never is.
pub fn read_secret_file(variable: &'static str, path: &str) -> Result<Secret, ConfigError> {
    let text = std::fs::read_to_string(path).map_err(|e| err(variable, format!("cannot read {path}: {}", e.kind())))?;
    let value = text.trim_end_matches(['\n', '\r']).to_owned();
    if value.is_empty() {
        return Err(err(variable, format!("{path} is empty")));
    }
    Ok(Secret(value))
}

impl Config {
    pub fn from_env() -> Result<Self, ConfigError> {
        Self::from_lookup(|k| std::env::var(k).ok())
    }

    /// Reads settings through `get`. Empty values count as unset.
    pub fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Result<Self, ConfigError> {
        let get = |k: &str| get(k).filter(|v| !v.is_empty());
        let environment = match get("GITVAULT_ENV") {
            None => return Err(err("GITVAULT_ENV", "is required (development, test, staging or production)")),
            Some(v) => Environment::parse(&v)
                .ok_or_else(|| err("GITVAULT_ENV", "must be development, test, staging or production"))?,
        };
        let mode = match get("GITVAULT_DEPLOYMENT_MODE").as_deref() {
            None | Some("dotcom") => DeploymentMode::Dotcom,
            Some("enterprise") => DeploymentMode::Enterprise,
            Some(_) => return Err(err("GITVAULT_DEPLOYMENT_MODE", "must be dotcom or enterprise")),
        };
        let git_root = PathBuf::from(get("GITVAULT_GIT_ROOT").ok_or_else(|| err("GITVAULT_GIT_ROOT", "is required"))?);
        let schemas_dir = PathBuf::from(get("GITVAULT_SCHEMAS_DIR").unwrap_or_else(|| "schemas".into()));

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
        if mysql_url.is_none() && environment.is_production() {
            return Err(err("GITVAULT_MYSQL_URL", "is required in staging and production (in-memory stores persist nothing)"));
        }

        let mut initial_admins = Vec::new();
        if let Some(list) = get("GITVAULT_INITIAL_ADMINS") {
            for item in list.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                let (login, email) = item
                    .split_once(':')
                    .ok_or_else(|| err("GITVAULT_INITIAL_ADMINS", "entries must be login:email"))?;
                if login.is_empty() || email.is_empty() {
                    return Err(err("GITVAULT_INITIAL_ADMINS", "entries must be login:email"));
                }
                initial_admins.push(InitialAdmin { login: login.into(), email: email.into() });
            }
        }

        let staff_user = match get("GITVAULT_STAFF_USER").as_deref() {
            None => accounts::staff_user_enabled_by_default(mode),
            Some("true") => true,
            Some("false") => false,
            Some(_) => return Err(err("GITVAULT_STAFF_USER", "must be true or false")),
        };

        let gist = match (get("GITVAULT_GIST_CLIENT_ID"), get("GITVAULT_GIST_HOST"), get("GITVAULT_GIST_SECRET_FILE")) {
            (None, None, None) => None,
            (Some(client_id), Some(host), Some(path)) => {
                let secret = read_secret_file("GITVAULT_GIST_SECRET_FILE", &path)?;
                if client_id.len() > 20 {
                    return Err(err("GITVAULT_GIST_CLIENT_ID", "is longer than 20 characters (oauth_applications.key)"));
                }
                Some(GistConfig { client_id, secret: secret.expose().to_owned(), host })
            }
            _ => {
                return Err(err(
                    "GITVAULT_GIST_CLIENT_ID",
                    "GITVAULT_GIST_CLIENT_ID, GITVAULT_GIST_HOST and GITVAULT_GIST_SECRET_FILE go together",
                ))
            }
        };

        let password_pepper = get("GITVAULT_PASSWORD_PEPPER_FILE").map(|p| Pepper::read(&p)).transpose()?;

        Ok(Self { environment, mode, git_root, schemas_dir, mysql_url, initial_admins, staff_user, gist, password_pepper })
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

    #[test]
    fn required_values_and_defaults() {
        assert_eq!(load(&[("GITVAULT_GIT_ROOT", "/r")]).unwrap_err().variable, "GITVAULT_ENV");
        assert_eq!(load(&[("GITVAULT_ENV", "development")]).unwrap_err().variable, "GITVAULT_GIT_ROOT");
        assert_eq!(load(&[("GITVAULT_ENV", "prod"), ("GITVAULT_GIT_ROOT", "/r")]).unwrap_err().variable, "GITVAULT_ENV");
        let c = load(&[("GITVAULT_ENV", "development"), ("GITVAULT_GIT_ROOT", "/r")]).unwrap();
        assert_eq!(c.mode, DeploymentMode::Dotcom);
        assert!(c.staff_user && c.mysql_url.is_none() && c.gist.is_none());
        assert_eq!(c.schemas_dir, PathBuf::from("schemas"));
        let c = load(&[
            ("GITVAULT_ENV", "test"),
            ("GITVAULT_GIT_ROOT", "/r"),
            ("GITVAULT_DEPLOYMENT_MODE", "enterprise"),
            ("GITVAULT_INITIAL_ADMINS", "alice:a@example.com, bob:b@example.com"),
        ])
        .unwrap();
        assert!(!c.staff_user);
        assert_eq!(c.initial_admins.len(), 2);
        assert_eq!(c.initial_admins[1].login, "bob");
        let e = load(&[("GITVAULT_ENV", "test"), ("GITVAULT_GIT_ROOT", "/r"), ("GITVAULT_INITIAL_ADMINS", "alice")]);
        assert_eq!(e.unwrap_err().variable, "GITVAULT_INITIAL_ADMINS");
    }

    #[test]
    fn production_needs_mysql_and_secrets_are_never_echoed() {
        let e = load(&[("GITVAULT_ENV", "production"), ("GITVAULT_GIT_ROOT", "/r")]).unwrap_err();
        assert_eq!(e.variable, "GITVAULT_MYSQL_URL");
        let e = load(&[("GITVAULT_ENV", "test"), ("GITVAULT_GIT_ROOT", "/r"), ("GITVAULT_MYSQL_URL", "postgres://u:hunter2@x")])
            .unwrap_err();
        assert!(!e.to_string().contains("hunter2") && !format!("{e:?}").contains("hunter2"));

        let t = tempfile::tempdir().unwrap();
        let url = t.path().join("url");
        std::fs::write(&url, "mysql://u:hunter2@db/gv\n").unwrap();
        let c = load(&[
            ("GITVAULT_ENV", "production"),
            ("GITVAULT_GIT_ROOT", "/r"),
            ("GITVAULT_MYSQL_URL_FILE", url.to_str().unwrap()),
        ])
        .unwrap();
        assert_eq!(c.mysql_url.as_ref().unwrap().expose(), "mysql://u:hunter2@db/gv");
        assert!(!format!("{c:?}").contains("hunter2"));

        let secret = t.path().join("gist");
        std::fs::write(&secret, "gistsecret42\n").unwrap();
        let c = load(&[
            ("GITVAULT_ENV", "test"),
            ("GITVAULT_GIT_ROOT", "/r"),
            ("GITVAULT_GIST_CLIENT_ID", "gistid"),
            ("GITVAULT_GIST_HOST", "gist.test"),
            ("GITVAULT_GIST_SECRET_FILE", secret.to_str().unwrap()),
        ])
        .unwrap();
        assert_eq!(c.gist.as_ref().unwrap().secret, "gistsecret42");
        assert!(!format!("{c:?}").contains("gistsecret42"));
        let e = load(&[("GITVAULT_ENV", "test"), ("GITVAULT_GIT_ROOT", "/r"), ("GITVAULT_GIST_CLIENT_ID", "x")]);
        assert_eq!(e.unwrap_err().variable, "GITVAULT_GIST_CLIENT_ID");
    }
}
