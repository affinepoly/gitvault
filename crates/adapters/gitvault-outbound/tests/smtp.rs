//! The SMTP sender against an in-process SMTP server: STARTTLS required,
//! implicit TLS, refusal when the server offers no STARTTLS or presents an
//! untrusted certificate, plaintext only for a development relay and never
//! with credentials, header injection refused.

mod common;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::TestCert;
use gitvault_outbound::{SmtpConfig, SmtpMailer, SmtpPassword, SmtpSecurity};
use gitvault_signin::{AccountMail, Mail, Mailer};
use rustls::ServerConfig;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// Plain connection; STARTTLS not offered.
    NoTls,
    /// Plain connection offering STARTTLS.
    StartTls,
    /// TLS from the first byte.
    Implicit,
}

/// What the server saw: each command with whether TLS was on, and the
/// message data.
#[derive(Default)]
struct Seen {
    commands: Vec<(bool, String)>,
    data: Vec<String>,
}

struct Server {
    port: u16,
    seen: Arc<Mutex<Seen>>,
}

enum Step {
    Done,
    Upgrade,
}

impl Server {
    async fn start(mode: Mode, tls: Arc<ServerConfig>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let seen = Arc::new(Mutex::new(Seen::default()));
        let s = seen.clone();
        tokio::spawn(async move {
            loop {
                let Ok((tcp, _)) = listener.accept().await else { return };
                let (tls, s) = (tls.clone(), s.clone());
                tokio::spawn(async move { Self::connection(mode, tcp, tls, s).await });
            }
        });
        Self { port, seen }
    }

    async fn connection(mode: Mode, mut tcp: TcpStream, tls: Arc<ServerConfig>, seen: Arc<Mutex<Seen>>) {
        let acceptor = tokio_rustls::TlsAcceptor::from(tls);
        if mode == Mode::Implicit {
            let Ok(mut t) = acceptor.accept(tcp).await else { return };
            let _ = t.write_all(b"220 test ESMTP\r\n").await;
            Self::session(&mut t, true, false, &seen).await;
            return;
        }
        let _ = tcp.write_all(b"220 test ESMTP\r\n").await;
        if let Step::Upgrade = Self::session(&mut tcp, false, mode == Mode::StartTls, &seen).await {
            let Ok(mut t) = acceptor.accept(tcp).await else { return };
            Self::session(&mut t, true, false, &seen).await;
        }
    }

    async fn session<S: AsyncRead + AsyncWrite + Unpin>(s: &mut S, tls: bool, offer_starttls: bool, seen: &Mutex<Seen>) -> Step {
        let mut r = BufReader::new(s);
        loop {
            let mut line = String::new();
            if r.read_line(&mut line).await.unwrap_or(0) == 0 {
                return Step::Done;
            }
            let cmd = line.trim_end().to_owned();
            seen.lock().unwrap().commands.push((tls, cmd.clone()));
            let upper = cmd.to_ascii_uppercase();
            let reply: String = if upper.starts_with("EHLO") || upper.starts_with("HELO") {
                let mut x = String::from("250-test\r\n");
                if offer_starttls {
                    x.push_str("250-STARTTLS\r\n");
                }
                x.push_str("250-AUTH PLAIN LOGIN\r\n250 OK\r\n");
                x
            } else if upper == "STARTTLS" {
                let _ = r.get_mut().write_all(b"220 go ahead\r\n").await;
                return Step::Upgrade;
            } else if upper.starts_with("AUTH") {
                "235 ok\r\n".into()
            } else if upper == "DATA" {
                let _ = r.get_mut().write_all(b"354 send\r\n").await;
                let mut data = String::new();
                loop {
                    let mut l = String::new();
                    if r.read_line(&mut l).await.unwrap_or(0) == 0 {
                        return Step::Done;
                    }
                    if l == ".\r\n" {
                        break;
                    }
                    data.push_str(&l);
                }
                seen.lock().unwrap().data.push(data);
                "250 queued\r\n".into()
            } else if upper == "QUIT" {
                let _ = r.get_mut().write_all(b"221 bye\r\n").await;
                return Step::Done;
            } else {
                "250 OK\r\n".into()
            };
            let _ = r.get_mut().write_all(reply.as_bytes()).await;
        }
    }
}

fn config(port: u16, security: SmtpSecurity, pem: Option<&str>) -> SmtpConfig {
    SmtpConfig {
        host: "mail.test".into(),
        port,
        security,
        username: Some("mailer".into()),
        password: Some(SmtpPassword("hunter2-smtp".into())),
        from: "GitVault <noreply@gitvault.test>".into(),
        extra_roots_pem: pem.map(|p| p.as_bytes().to_vec()),
        timeout: Duration::from_secs(5),
    }
}

/// `mail.test` must resolve to the local server: the tests connect by
/// name, so map it with an IP literal instead where the system resolver
/// does not know it.
fn host_for_tests(mut c: SmtpConfig) -> SmtpConfig {
    c.host = "localhost".into();
    c
}

fn reset_mail() -> Mail {
    AccountMail::password_reset("octo@example.test", "https://gv.test/password_reset/TOKEN123", 1, "https://gv.test")
}

#[tokio::test]
async fn starttls_is_required_and_used() {
    let cert = TestCert::new(&["localhost"]);
    let server = Server::start(Mode::StartTls, cert.server.clone()).await;
    let mailer = SmtpMailer::new(&host_for_tests(config(server.port, SmtpSecurity::StartTls, Some(&cert.pem)))).unwrap();
    mailer.send(reset_mail()).await.unwrap();
    let seen = server.seen.lock().unwrap();
    assert!(seen.commands.iter().any(|(tls, c)| !tls && c == "STARTTLS"));
    // Credentials and the message only after the upgrade.
    for (tls, c) in &seen.commands {
        if c.starts_with("AUTH") || c.starts_with("MAIL FROM") || c == "DATA" {
            assert!(tls, "{c} sent before TLS");
        }
    }
    let data = &seen.data[0];
    assert!(data.contains("Subject: [GitVault] Please reset your password"));
    assert!(data.contains("multipart/alternative"));
    assert!(data.contains("text/html"));
    assert!(data.contains("From: GitVault <noreply@gitvault.test>"));
}

#[tokio::test]
async fn no_starttls_offered_means_no_mail() {
    let cert = TestCert::new(&["localhost"]);
    let server = Server::start(Mode::NoTls, cert.server.clone()).await;
    let mailer = SmtpMailer::new(&host_for_tests(config(server.port, SmtpSecurity::StartTls, Some(&cert.pem)))).unwrap();
    let err = mailer.send(reset_mail()).await.unwrap_err();
    let msg = format!("{err:?}");
    assert!(!msg.contains("hunter2") && !msg.contains("TOKEN123"), "{msg}");
    let seen = server.seen.lock().unwrap();
    assert!(seen.data.is_empty());
    assert!(!seen.commands.iter().any(|(_, c)| c.starts_with("AUTH") || c.starts_with("MAIL")));
}

#[tokio::test]
async fn implicit_tls_works_and_untrusted_certificates_are_refused() {
    let cert = TestCert::new(&["localhost"]);
    let server = Server::start(Mode::Implicit, cert.server.clone()).await;
    let mailer = SmtpMailer::new(&host_for_tests(config(server.port, SmtpSecurity::ImplicitTls, Some(&cert.pem)))).unwrap();
    mailer.send(reset_mail()).await.unwrap();
    assert_eq!(server.seen.lock().unwrap().data.len(), 1);

    // The same server without trusting its certificate.
    let untrusting = SmtpMailer::new(&host_for_tests(config(server.port, SmtpSecurity::ImplicitTls, None))).unwrap();
    assert!(untrusting.send(reset_mail()).await.is_err());
    // STARTTLS with an untrusted certificate: nothing after the handshake.
    let st = Server::start(Mode::StartTls, cert.server.clone()).await;
    let untrusting = SmtpMailer::new(&host_for_tests(config(st.port, SmtpSecurity::StartTls, None))).unwrap();
    assert!(untrusting.send(reset_mail()).await.is_err());
    assert!(st.seen.lock().unwrap().commands.iter().all(|(tls, _)| !tls));
    assert_eq!(server.seen.lock().unwrap().data.len(), 1);
}

#[tokio::test]
async fn plaintext_is_for_development_relays_without_credentials() {
    let cert = TestCert::new(&["localhost"]);
    let server = Server::start(Mode::NoTls, cert.server.clone()).await;
    let with_creds = host_for_tests(config(server.port, SmtpSecurity::Plaintext, None));
    assert!(SmtpMailer::new(&with_creds).unwrap_err().contains("without TLS"));
    let mut relay = with_creds;
    relay.username = None;
    relay.password = None;
    let mailer = SmtpMailer::new(&relay).unwrap();
    mailer.send(reset_mail()).await.unwrap();
    let seen = server.seen.lock().unwrap();
    assert_eq!(seen.data.len(), 1);
    assert!(!seen.commands.iter().any(|(_, c)| c.starts_with("AUTH")));
}

#[tokio::test]
async fn header_injection_is_refused() {
    let mailer = SmtpMailer::new(&host_for_tests(config(1, SmtpSecurity::StartTls, None))).unwrap();
    let mut m = reset_mail();
    m.subject = "Hi\r\nBcc: victim@example.test".into();
    assert!(mailer.message(&m).is_err());
    let mut m = reset_mail();
    m.to = "a@example.test\r\nBcc: b@example.test".into();
    assert!(mailer.message(&m).is_err());
    let mut bad = config(1, SmtpSecurity::StartTls, None);
    bad.from = "x\n<a@b.test>".into();
    assert!(SmtpMailer::new(&bad).is_err());
    assert!(!format!("{:?}", config(1, SmtpSecurity::StartTls, None)).contains("hunter2"));
}
