//! Outbound network adapters (roadmap item 4).
//!
//! - [`http::HttpsSender`]: the webhooks `HttpSender` over TCP and rustls,
//!   connecting only to SSRF-checked addresses.
//! - [`dns::SystemResolver`]: the webhooks `Resolver` over the system
//!   resolver.
//! - [`idp::IdpClient`]: outbound HTTP to OpenID providers, with the
//!   same address checks.
//! - [`smtp::SmtpMailer`]: the sign-in `Mailer` over SMTP with TLS
//!   required by default.

#![warn(missing_docs)]

pub mod dns;
pub mod http;
pub mod idp;
pub mod smtp;

pub use dns::SystemResolver;
pub use http::HttpsSender;
pub use idp::IdpClient;
pub use smtp::{SmtpConfig, SmtpMailer, SmtpPassword, SmtpSecurity};
