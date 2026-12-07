//! Connection options shared by every binary: the URL plus TLS.
//!
//! The driver speaks TLS (rustls). Without a CA file the URL's own
//! `ssl-mode` applies (sqlx's default, `PREFERRED`: encrypted when the
//! server offers TLS, the certificate unchecked). With a CA file the
//! connection requires TLS and verifies the server certificate against
//! that CA (`VERIFY_CA`: MySQL's auto-generated certificates name no host,
//! so the host name is not checked).
//!
//! TLS is also what lets `caching_sha2_password` accounts log in after a
//! server restart: the first full authentication of an account needs a
//! secure connection.

use std::path::{Path, PathBuf};
use std::str::FromStr;

use sqlx::mysql::{MySqlConnectOptions, MySqlPoolOptions, MySqlSslMode};
use sqlx::MySqlPool;

/// How to reach MySQL. See the module docs.
#[derive(Clone, Debug)]
pub struct MysqlConnection {
    options: MySqlConnectOptions,
}

impl MysqlConnection {
    /// The environment variable naming the CA file
    /// ([`MysqlConnection::from_env`]).
    pub const CA_FILE_VAR: &'static str = "GITVAULT_MYSQL_CA_FILE";

    /// Options from a URL and an optional CA file.
    ///
    /// # Parameters:
    /// - `url`: the connection URL (it holds a password: never log it or
    ///   the error's text).
    /// - `ca_file`: a PEM file with the CA that signed the server
    ///   certificate; `None` keeps the URL's TLS settings.
    ///
    /// # Note
    /// The dev MySQL's CA is `ca.pem` in its data directory.
    ///
    /// # Returns
    /// Ok() and the options on success, Err() otherwise.
    ///
    /// # Errors
    /// When the URL does not parse.
    pub fn new(url: &str, ca_file: Option<&Path>) -> Result<Self, sqlx::Error> {
        let mut options = MySqlConnectOptions::from_str(url)?;
        if let Some(ca) = ca_file {
            options = options.ssl_mode(MySqlSslMode::VerifyCa).ssl_ca(ca);
        }
        Ok(Self { options })
    }

    /// Options from a URL and the CA file named by `GITVAULT_MYSQL_CA_FILE`
    /// (unset or empty: none).
    ///
    /// # Parameters:
    /// - `url`: the connection URL.
    ///
    /// # Returns
    /// Ok() and the options on success, Err() otherwise.
    ///
    /// # Errors
    /// When the URL does not parse.
    pub fn from_env(url: &str) -> Result<Self, sqlx::Error> {
        let ca = std::env::var_os(Self::CA_FILE_VAR).filter(|v| !v.is_empty()).map(PathBuf::from);
        Self::new(url, ca.as_deref())
    }

    /// The driver options.
    ///
    /// # Returns
    /// A copy of the options.
    pub fn options(&self) -> MySqlConnectOptions {
        self.options.clone()
    }

    /// Connects a pool now.
    ///
    /// # Parameters:
    /// - `max`: the most connections the pool opens.
    ///
    /// # Returns
    /// Ok() and the pool on success, Err() otherwise.
    ///
    /// # Errors
    /// When the server cannot be reached, the TLS handshake or the
    /// certificate check fails, or the login is refused.
    pub async fn pool(&self, max: u32) -> Result<MySqlPool, sqlx::Error> {
        MySqlPoolOptions::new().max_connections(max).connect_with(self.options()).await
    }

    /// A pool that connects on first use.
    ///
    /// # Parameters:
    /// - `max`: the most connections the pool opens.
    ///
    /// # Returns
    /// The pool.
    pub fn pool_lazy(&self, max: u32) -> MySqlPool {
        MySqlPoolOptions::new().max_connections(max).connect_lazy_with(self.options())
    }
}
