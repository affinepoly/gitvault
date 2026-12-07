//! SMTP delivery of [`Mail`] (the sign-in `Mailer` port), with `lettre`.
//!
//! TLS is required by default: [`SmtpSecurity::ImplicitTls`] (SMTPS,
//! usually port 465) or [`SmtpSecurity::StartTls`] (usually 587; the
//! connection fails if the server does not offer STARTTLS, it never falls
//! back to plaintext). The certificate is verified against the Mozilla
//! roots (plus optional extra roots) for the configured host name.
//! [`SmtpSecurity::Plaintext`] exists only for a local development relay,
//! must be chosen explicitly, and refuses credentials, so a password never
//! crosses an unencrypted connection.
//!
//! Messages are built with lettre's structured builder: addresses are
//! parsed as mailboxes, and a subject, address or display name containing
//! CR, LF or NUL is refused before anything is sent. Bodies, links and the
//! password never appear in errors or `Debug` output.

use std::time::Duration;

use gitvault_core::StorageError;
use gitvault_signin::{Mail, Mailer};
use lettre::message::{header::ContentType, Mailbox, MultiPart, SinglePart};
use lettre::transport::smtp::authentication::Credentials;
use lettre::transport::smtp::client::{Certificate, CertificateStore, Tls, TlsParameters};
use lettre::{AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor};

/// How the connection is protected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SmtpSecurity {
    /// TLS from the first byte (SMTPS).
    ImplicitTls,
    /// Plain connection upgraded with STARTTLS, which is required.
    StartTls,
    /// No TLS. Development relays only; credentials are refused.
    Plaintext,
}

impl SmtpSecurity {
    /// Parses `tls`, `starttls` or `plaintext`.
    ///
    /// # Parameters:
    /// - `s`: the setting.
    ///
    /// # Returns
    /// The mode, or `None` for anything else.
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "tls" => Some(Self::ImplicitTls),
            "starttls" => Some(Self::StartTls),
            "plaintext" => Some(Self::Plaintext),
            _ => None,
        }
    }
}

/// An SMTP password; `Debug` is redacted.
#[derive(Clone, PartialEq, Eq)]
pub struct SmtpPassword(pub String);

impl std::fmt::Debug for SmtpPassword {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SmtpPassword([REDACTED])")
    }
}

/// SMTP settings.
#[derive(Clone, Debug)]
pub struct SmtpConfig {
    /// The server host name (also the TLS name).
    pub host: String,
    /// The port.
    pub port: u16,
    /// Connection security.
    pub security: SmtpSecurity,
    /// The user name, with [`SmtpConfig::password`].
    pub username: Option<String>,
    /// The password.
    pub password: Option<SmtpPassword>,
    /// The `From` mailbox, such as `GitVault <noreply@example.com>`.
    pub from: String,
    /// Extra PEM root certificates to trust (a private CA).
    pub extra_roots_pem: Option<Vec<u8>>,
    /// Timeout for each SMTP command.
    pub timeout: Duration,
}

/// Sends mail over SMTP.
#[derive(Clone)]
pub struct SmtpMailer {
    transport: AsyncSmtpTransport<Tokio1Executor>,
    from: Mailbox,
}

impl std::fmt::Debug for SmtpMailer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SmtpMailer").field("from", &self.from.email.to_string()).finish_non_exhaustive()
    }
}

impl SmtpMailer {
    /// Builds the mailer. Nothing is connected until the first message.
    ///
    /// # Parameters:
    /// - `cfg`: the settings.
    ///
    /// # Returns
    /// The mailer.
    ///
    /// # Errors
    /// For an invalid `From`, extra roots that are not PEM certificates,
    /// a user name without a password (or the reverse), or credentials with
    /// [`SmtpSecurity::Plaintext`].
    pub fn new(cfg: &SmtpConfig) -> Result<Self, String> {
        let from: Mailbox = Self::checked(&cfg.from)?.parse().map_err(|_| "the From address is not a valid mailbox".to_string())?;
        let credentials = match (&cfg.username, &cfg.password) {
            (Some(u), Some(p)) => Some(Credentials::new(u.clone(), p.0.clone())),
            (None, None) => None,
            _ => return Err("an SMTP user name and password go together".into()),
        };
        let tls = match cfg.security {
            SmtpSecurity::Plaintext => {
                if credentials.is_some() {
                    return Err("SMTP credentials are never sent without TLS".into());
                }
                Tls::None
            }
            SmtpSecurity::ImplicitTls => Tls::Wrapper(Self::tls_params(cfg)?),
            SmtpSecurity::StartTls => Tls::Required(Self::tls_params(cfg)?),
        };
        let mut b = AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(cfg.host.clone())
            .port(cfg.port)
            .tls(tls)
            .timeout(Some(cfg.timeout));
        if let Some(c) = credentials {
            b = b.credentials(c);
        }
        Ok(Self { transport: b.build(), from })
    }

    fn tls_params(cfg: &SmtpConfig) -> Result<TlsParameters, String> {
        let mut b = TlsParameters::builder(cfg.host.clone()).certificate_store(CertificateStore::WebpkiRoots);
        if let Some(pem) = &cfg.extra_roots_pem {
            let cert = Certificate::from_pem(pem).map_err(|_| "the extra SMTP roots are not a PEM certificate".to_string())?;
            b = b.add_root_certificate(cert);
        }
        b.build_rustls().map_err(|e| format!("SMTP TLS settings: {e}"))
    }

    fn checked(s: &str) -> Result<&str, String> {
        if s.contains(['\r', '\n', '\0']) {
            return Err("line breaks are not allowed in mail headers".into());
        }
        Ok(s)
    }

    /// Builds the message for `mail`.
    ///
    /// # Parameters:
    /// - `mail`: the message.
    ///
    /// # Returns
    /// The RFC 5322 message: text only, or `multipart/alternative` with
    /// text and HTML.
    ///
    /// # Errors
    /// For an invalid recipient or a header value with a line break.
    pub fn message(&self, mail: &Mail) -> Result<Message, String> {
        let to: Mailbox = Self::checked(&mail.to)?.parse().map_err(|_| "the recipient is not a valid address".to_string())?;
        let subject = Self::checked(&mail.subject)?;
        let builder = Message::builder().from(self.from.clone()).to(to).subject(subject);
        let text = SinglePart::builder().header(ContentType::TEXT_PLAIN).body(mail.body.clone());
        let built = match &mail.html {
            Some(html) => builder.multipart(
                MultiPart::alternative()
                    .singlepart(text)
                    .singlepart(SinglePart::builder().header(ContentType::TEXT_HTML).body(html.clone())),
            ),
            None => builder.singlepart(text),
        };
        built.map_err(|_| "the message could not be built".to_string())
    }
}

impl Mailer for SmtpMailer {
    async fn send(&self, mail: Mail) -> Result<(), StorageError> {
        let message = self.message(&mail).map_err(|e| StorageError::Other(format!("mail {}: {e}", mail.template)))?;
        match self.transport.send(message).await {
            Ok(_) => Ok(()),
            Err(e) => {
                // lettre's errors carry the server's reply and the cause, never
                // the credentials or the body; keep only the category.
                let kind = if e.is_permanent() {
                    "rejected permanently"
                } else if e.is_transient() {
                    "rejected for now"
                } else if e.is_timeout() {
                    "timed out"
                } else if e.is_tls() {
                    "TLS failed"
                } else {
                    "failed"
                };
                Err(StorageError::Other(format!("mail {}: SMTP {kind}", mail.template)))
            }
        }
    }
}
