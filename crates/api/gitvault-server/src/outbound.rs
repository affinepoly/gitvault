//! Settings for what leaves the server or is kept secret at rest: the key
//! ring for stored secrets, the SMTP relay for account mail, and the
//! in-process webhook delivery (development).
//!
//! | Variable | Required | Default |
//! |---|---|---|
//! | `GITVAULT_SECRETS_KEYRING` | with a MySQL URL | a random key per process (secrets stored in memory only). A key directory or file, owner-only mode (`gitvault-admin secrets keygen`); the server does not start when it is missing, unreadable or too open |
//! | `GITVAULT_SECRETS_ACCEPT_PLAINTEXT` | no | `false`. `true` reads secret columns that are not encrypted yet, until `gitvault-admin secrets reencrypt` has run |
//! | `GITVAULT_SMTP_HOST` | no | none: mail goes to `GITVAULT_DEV_MAIL_DIR` or stays in memory |
//! | `GITVAULT_SMTP_PORT` | no | `465` for `tls`, `587` for `starttls`, `25` for `plaintext` |
//! | `GITVAULT_SMTP_SECURITY` | no | `starttls` (required; the message is not sent when the server does not offer it). `tls` is implicit TLS. `plaintext` needs `GITVAULT_SMTP_ALLOW_PLAINTEXT=true` and no credentials |
//! | `GITVAULT_SMTP_ALLOW_PLAINTEXT` | no | `false`. Development relays only |
//! | `GITVAULT_SMTP_USERNAME` | no | none (no authentication) |
//! | `GITVAULT_SMTP_PASSWORD_FILE` | with `_USERNAME` | a file holding the password, not readable by group or others |
//! | `GITVAULT_SMTP_FROM` | with `GITVAULT_SMTP_HOST` | the `From` mailbox, such as `GitVault <noreply@example.com>` |
//! | `GITVAULT_SMTP_CA_FILE` | no | none: the Mozilla roots. Extra PEM roots for a private CA |
//! | `GITVAULT_IN_PROCESS_DELIVERY` | no | `false`. `true` queues webhook deliveries from the in-process relay and runs a delivery worker in the server (development; deployments run `gitvault-worker`) |
//! | `GITVAULT_WEBHOOKS_ALLOW_LOOPBACK` | no | `false`. `true` allows hooks on loopback addresses (development receivers) |
//! | `GITVAULT_WEBHOOKS_CA_FILE` | no | none: the Mozilla roots. Extra PEM roots for `https://` hooks |
//! | `GITVAULT_SSO_ALLOW_INSECURE_IDP` | no | `false`. `true` allows `http://` and loopback or private OpenID providers (development test IdPs) |
//! | `GITVAULT_SSO_CA_FILE` | no | none: the Mozilla roots. Extra PEM roots for OpenID providers |
//!
//! Key files and the SMTP password are read at startup; their content is
//! never printed.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use gitvault_app::mount::repo::webhooks::DeliverySettings;
use gitvault_app::mount::sso_web::WebSsoSettings;
use gitvault_outbound::{SmtpConfig, SmtpPassword, SmtpSecurity};
use gitvault_secrets::{AeadCodec, Keyring, PlaintextReads};

/// The outbound and secrets settings, as read from the environment.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OutboundConfig {
    /// `GITVAULT_SECRETS_KEYRING`.
    pub keyring: Option<PathBuf>,
    /// `GITVAULT_SECRETS_ACCEPT_PLAINTEXT`.
    pub accept_plaintext: bool,
    /// The SMTP relay, when `GITVAULT_SMTP_HOST` is set (password not read yet).
    pub smtp: Option<SmtpSettings>,
    /// `GITVAULT_IN_PROCESS_DELIVERY`.
    pub in_process_delivery: bool,
    /// `GITVAULT_WEBHOOKS_ALLOW_LOOPBACK`.
    pub allow_loopback: bool,
    /// `GITVAULT_WEBHOOKS_CA_FILE`.
    pub webhooks_ca_file: Option<PathBuf>,
    /// `GITVAULT_SSO_ALLOW_INSECURE_IDP`.
    pub sso_allow_insecure_idp: bool,
    /// `GITVAULT_SSO_CA_FILE`.
    pub sso_ca_file: Option<PathBuf>,
}

/// SMTP settings before the secret files are read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SmtpSettings {
    pub host: String,
    pub port: u16,
    pub security: SmtpSecurity,
    pub username: Option<String>,
    pub password_file: Option<PathBuf>,
    pub from: String,
    pub ca_file: Option<PathBuf>,
}

/// What [`OutboundConfig::load`] read from disk.
pub struct Outbound {
    /// The codec for secrets at rest.
    pub codec: Arc<AeadCodec>,
    /// The SMTP relay.
    pub smtp: Option<SmtpConfig>,
    /// The delivery settings.
    pub delivery: DeliverySettings,
    /// SSO sign-in: OpenID provider connections.
    pub sso: WebSsoSettings,
}

impl OutboundConfig {
    /// Reads the settings through `get` (empty values are unset).
    ///
    /// # Parameters:
    /// - `get`: the variable lookup.
    /// - `with_mysql`: whether a MySQL URL is configured (the key ring is
    ///   then required).
    ///
    /// # Returns
    /// The settings.
    ///
    /// # Errors
    /// `(variable, problem)` for a missing or invalid setting.
    pub fn from_lookup(get: &impl Fn(&str) -> Option<String>, with_mysql: bool) -> Result<Self, (&'static str, String)> {
        let get = |k: &str| get(k).filter(|v| !v.is_empty());
        let flag = |k: &'static str| match get(k).as_deref() {
            None | Some("false" | "0") => Ok(false),
            Some("true" | "1") => Ok(true),
            Some(_) => Err((k, "must be true, false, 1 or 0".to_string())),
        };
        let file = |k: &'static str| match get(k).map(PathBuf::from) {
            Some(p) if !p.exists() => Err((k, "does not exist".to_string())),
            other => Ok(other),
        };
        let keyring = file("GITVAULT_SECRETS_KEYRING")?;
        if with_mysql && keyring.is_none() {
            return Err(("GITVAULT_SECRETS_KEYRING", "is required with a MySQL URL (secrets at rest are encrypted)".into()));
        }
        let smtp = match get("GITVAULT_SMTP_HOST") {
            None => None,
            Some(host) => {
                let security = match get("GITVAULT_SMTP_SECURITY") {
                    None => SmtpSecurity::StartTls,
                    Some(s) => SmtpSecurity::parse(&s)
                        .ok_or(("GITVAULT_SMTP_SECURITY", "must be tls, starttls or plaintext".to_string()))?,
                };
                if security == SmtpSecurity::Plaintext && !flag("GITVAULT_SMTP_ALLOW_PLAINTEXT")? {
                    return Err(("GITVAULT_SMTP_SECURITY", "plaintext needs GITVAULT_SMTP_ALLOW_PLAINTEXT=true (development only)".into()));
                }
                let port = match get("GITVAULT_SMTP_PORT") {
                    None => match security {
                        SmtpSecurity::ImplicitTls => 465,
                        SmtpSecurity::StartTls => 587,
                        SmtpSecurity::Plaintext => 25,
                    },
                    Some(p) => p.parse::<u16>().ok().filter(|p| *p > 0).ok_or(("GITVAULT_SMTP_PORT", "must be a port number".to_string()))?,
                };
                let username = get("GITVAULT_SMTP_USERNAME");
                let password_file = file("GITVAULT_SMTP_PASSWORD_FILE")?;
                if username.is_some() != password_file.is_some() {
                    return Err(("GITVAULT_SMTP_PASSWORD_FILE", "goes with GITVAULT_SMTP_USERNAME".into()));
                }
                if username.is_some() && security == SmtpSecurity::Plaintext {
                    return Err(("GITVAULT_SMTP_USERNAME", "credentials are never sent without TLS".into()));
                }
                let from = get("GITVAULT_SMTP_FROM").ok_or(("GITVAULT_SMTP_FROM", "is required with GITVAULT_SMTP_HOST".to_string()))?;
                Some(SmtpSettings { host, port, security, username, password_file, from, ca_file: file("GITVAULT_SMTP_CA_FILE")? })
            }
        };
        Ok(Self {
            keyring,
            accept_plaintext: flag("GITVAULT_SECRETS_ACCEPT_PLAINTEXT")?,
            smtp,
            in_process_delivery: flag("GITVAULT_IN_PROCESS_DELIVERY")?,
            allow_loopback: flag("GITVAULT_WEBHOOKS_ALLOW_LOOPBACK")?,
            webhooks_ca_file: file("GITVAULT_WEBHOOKS_CA_FILE")?,
            sso_allow_insecure_idp: flag("GITVAULT_SSO_ALLOW_INSECURE_IDP")?,
            sso_ca_file: file("GITVAULT_SSO_CA_FILE")?,
        })
    }

    /// Reads the key ring, the SMTP password and the CA files.
    ///
    /// # Returns
    /// The loaded settings.
    ///
    /// # Errors
    /// A message naming the variable (never a secret) when a file is
    /// missing, unreadable, too open or invalid.
    pub fn load(&self) -> Result<Outbound, String> {
        let keyring = match &self.keyring {
            Some(p) => Keyring::load(p).map_err(|e| format!("GITVAULT_SECRETS_KEYRING: {e}"))?,
            None => Keyring::ephemeral(),
        };
        let plaintext = if self.accept_plaintext { PlaintextReads::Accept } else { PlaintextReads::Refuse };
        let smtp = match &self.smtp {
            None => None,
            Some(s) => Some(SmtpConfig {
                host: s.host.clone(),
                port: s.port,
                security: s.security,
                username: s.username.clone(),
                password: match &s.password_file {
                    Some(p) => Some(SmtpPassword(Self::read_secret("GITVAULT_SMTP_PASSWORD_FILE", p)?)),
                    None => None,
                },
                from: s.from.clone(),
                extra_roots_pem: Self::read_opt("GITVAULT_SMTP_CA_FILE", s.ca_file.as_deref())?,
                timeout: Duration::from_secs(30),
            }),
        };
        let delivery = DeliverySettings {
            in_process: self.in_process_delivery,
            allow_loopback: self.allow_loopback,
            extra_roots_pem: Self::read_opt("GITVAULT_WEBHOOKS_CA_FILE", self.webhooks_ca_file.as_deref())?,
            ..DeliverySettings::default()
        };
        let sso = WebSsoSettings {
            allow_insecure_idp: self.sso_allow_insecure_idp,
            extra_roots_pem: Self::read_opt("GITVAULT_SSO_CA_FILE", self.sso_ca_file.as_deref())?,
        };
        Ok(Outbound { codec: Arc::new(AeadCodec::new(keyring, plaintext)), smtp, delivery, sso })
    }

    fn read_opt(variable: &str, path: Option<&Path>) -> Result<Option<Vec<u8>>, String> {
        path.map(|p| std::fs::read(p).map_err(|e| format!("{variable}: {}", e.kind()))).transpose()
    }

    /// A secret file, owner-only, trailing newline dropped.
    fn read_secret(variable: &str, path: &Path) -> Result<String, String> {
        use std::os::unix::fs::PermissionsExt;
        let meta = std::fs::metadata(path).map_err(|e| format!("{variable}: {}", e.kind()))?;
        if meta.permissions().mode() & 0o077 != 0 {
            return Err(format!("{variable}: must not be readable by group or others"));
        }
        let text = std::fs::read_to_string(path).map_err(|e| format!("{variable}: {}", e.kind()))?;
        let value = text.trim_end_matches(['\n', '\r']).to_owned();
        if value.is_empty() {
            return Err(format!("{variable}: is empty"));
        }
        Ok(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(vars: &[(&str, &str)], mysql: bool) -> Result<OutboundConfig, (&'static str, String)> {
        let vars: Vec<(String, String)> = vars.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        OutboundConfig::from_lookup(&|k: &str| vars.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone()), mysql)
    }

    #[test]
    fn keyring_is_required_with_mysql_only() {
        assert_eq!(with(&[], true).unwrap_err().0, "GITVAULT_SECRETS_KEYRING");
        let c = with(&[], false).unwrap();
        assert!(c.keyring.is_none() && c.smtp.is_none() && !c.in_process_delivery);
        assert_eq!(with(&[("GITVAULT_SECRETS_KEYRING", "/definitely/not/here")], false).unwrap_err().0, "GITVAULT_SECRETS_KEYRING");
    }

    #[test]
    fn smtp_requires_tls_unless_plaintext_is_allowed() {
        let base = [("GITVAULT_SMTP_HOST", "mail.example.test"), ("GITVAULT_SMTP_FROM", "GitVault <noreply@example.test>")];
        let c = with(&base, false).unwrap();
        let s = c.smtp.unwrap();
        assert_eq!((s.security, s.port), (SmtpSecurity::StartTls, 587));
        let mut v = base.to_vec();
        v.push(("GITVAULT_SMTP_SECURITY", "tls"));
        assert_eq!(with(&v, false).unwrap().smtp.unwrap().port, 465);
        let mut v = base.to_vec();
        v.push(("GITVAULT_SMTP_SECURITY", "plaintext"));
        assert_eq!(with(&v, false).unwrap_err().0, "GITVAULT_SMTP_SECURITY");
        v.push(("GITVAULT_SMTP_ALLOW_PLAINTEXT", "true"));
        assert_eq!(with(&v, false).unwrap().smtp.unwrap().port, 25);
        v.push(("GITVAULT_SMTP_USERNAME", "u"));
        v.push(("GITVAULT_SMTP_PASSWORD_FILE", "/"));
        assert_eq!(with(&v, false).unwrap_err().0, "GITVAULT_SMTP_USERNAME");
        assert_eq!(with(&[("GITVAULT_SMTP_HOST", "h")], false).unwrap_err().0, "GITVAULT_SMTP_FROM");
        let mut v = base.to_vec();
        v.push(("GITVAULT_SMTP_USERNAME", "u"));
        assert_eq!(with(&v, false).unwrap_err().0, "GITVAULT_SMTP_PASSWORD_FILE");
    }

    #[test]
    fn missing_key_stops_startup() {
        let dir = tempfile::tempdir().unwrap();
        let c = OutboundConfig { keyring: Some(dir.path().join("none")), ..OutboundConfig::default() };
        let e = c.load().err().unwrap();
        assert!(e.starts_with("GITVAULT_SECRETS_KEYRING"), "{e}");
    }
}
