//! The webhook HTTP client.
//!
//! [`HttpsSender`] implements the webhooks `HttpSender` port:
//! - it connects only to the addresses the delivery code resolved and
//!   SSRF-checked (`HttpRequest::addrs`), never resolving the host again,
//!   so a DNS answer that changes between the check and the connection
//!   (rebinding) cannot redirect it;
//! - TLS (rustls, `ring` provider) verifies the certificate against the
//!   Mozilla roots (plus optional extra roots) for the URL's host name,
//!   unless the hook has `insecure_ssl = "1"` (`HttpRequest::verify_tls`
//!   false), in which case the chain is not checked but the handshake
//!   signatures still are;
//! - redirects are returned as responses, never followed;
//! - the response is read up to a header cap plus `max_response_body + 1`
//!   bytes (so the caller can tell it was truncated) and the connection is
//!   then dropped; the whole exchange is bounded by `HttpRequest::timeout`,
//!   and each connection attempt by the connect timeout.
//!
//! URL credentials (`https://user:pass@host/`) are sent as HTTP Basic
//! authentication, as Go's client (Hookshot) does; they are added here, so
//! they never appear in the request headers the delivery log records.

use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use gitvault_webhooks::delivery::{HttpRequest, HttpResponse, HttpSender, SendError};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::CryptoProvider;
use rustls::{ClientConfig, DigitallySignedStruct, RootCertStore, SignatureScheme};
use rustls_pki_types::{CertificateDer, ServerName, UnixTime};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;

/// Accepts any certificate chain (for `insecure_ssl`), but still checks
/// that the server signed the handshake with the certificate's key.
#[derive(Debug)]
struct AnyChain(Arc<CryptoProvider>);

impl ServerCertVerifier for AnyChain {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(message, cert, dss, &self.0.signature_verification_algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.0.signature_verification_algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

/// The parts of a hook URL the client needs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    /// `https`.
    pub tls: bool,
    /// The host as written (no brackets for IPv6).
    pub host: String,
    /// The port.
    pub port: u16,
    /// The `Host` header value.
    pub host_header: String,
    /// Path and query.
    pub path: String,
    /// `user:password` from the URL, percent-decoded.
    pub basic_auth: Option<String>,
}

impl Target {
    /// Parses an `http://` or `https://` URL.
    ///
    /// # Parameters:
    /// - `raw`: the URL.
    ///
    /// # Returns
    /// The parts, or `None` for another scheme or no host.
    pub fn parse(raw: &str) -> Option<Self> {
        let u = url::Url::parse(raw).ok()?;
        let tls = match u.scheme() {
            "https" => true,
            "http" => false,
            _ => return None,
        };
        let host = match u.host()? {
            url::Host::Domain(d) => d.to_owned(),
            url::Host::Ipv4(ip) => ip.to_string(),
            url::Host::Ipv6(ip) => ip.to_string(),
        };
        let port = u.port_or_known_default()?;
        let shown = u.host_str()?.to_owned();
        let host_header = match u.port() {
            Some(p) => format!("{shown}:{p}"),
            None => shown,
        };
        let mut path = u.path().to_owned();
        if let Some(q) = u.query() {
            path.push('?');
            path.push_str(q);
        }
        let decode = |s: &str| url::form_urlencoded::parse(format!("x={s}").as_bytes()).next().map(|(_, v)| v.into_owned());
        let basic_auth = (!u.username().is_empty()).then(|| {
            let user = decode(u.username()).unwrap_or_default();
            let pass = u.password().and_then(decode).unwrap_or_default();
            format!("{user}:{pass}")
        });
        Some(Self { tls, host, port, host_header, path, basic_auth })
    }
}

/// HTTP/1.1 over TCP or TLS for webhook deliveries.
#[derive(Clone)]
pub struct HttpsSender {
    verified: Arc<ClientConfig>,
    unverified: Arc<ClientConfig>,
    connect_timeout: Duration,
}

impl std::fmt::Debug for HttpsSender {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HttpsSender").field("connect_timeout", &self.connect_timeout).finish_non_exhaustive()
    }
}

impl HttpsSender {
    /// Bytes of response headers read at most.
    pub const MAX_HEADER_BYTES: usize = 64 * 1024;

    /// A sender trusting the Mozilla roots and, optionally, extra roots.
    ///
    /// # Parameters:
    /// - `extra_roots_pem`: PEM certificates to trust as well (a private
    ///   CA, or a test CA), or `None`.
    ///
    /// # Returns
    /// The sender, with a 5 second connect timeout per address.
    ///
    /// # Errors
    /// When the PEM holds no certificate or one is invalid.
    pub fn new(extra_roots_pem: Option<&[u8]>) -> Result<Self, String> {
        // The ring provider (as lettre and the rest of the workspace use):
        // no C toolchain needed. It lacks post-quantum key exchange, which
        // rustls 0.23.48 flags as a deprecation; classical ECDHE is still
        // what webhook receivers negotiate.
        #[allow(deprecated)]
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let mut roots = RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
        if let Some(pem) = extra_roots_pem {
            let mut added = 0;
            for cert in Self::pem_certs(pem)? {
                roots.add(cert).map_err(|e| format!("invalid root certificate: {e}"))?;
                added += 1;
            }
            if added == 0 {
                return Err("no certificate in the extra roots".into());
            }
        }
        let verified = ClientConfig::builder_with_provider(provider.clone())
            .with_safe_default_protocol_versions()
            .map_err(|e| e.to_string())?
            .with_root_certificates(roots)
            .with_no_client_auth();
        let unverified = ClientConfig::builder_with_provider(provider.clone())
            .with_safe_default_protocol_versions()
            .map_err(|e| e.to_string())?
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(AnyChain(provider)))
            .with_no_client_auth();
        Ok(Self { verified: Arc::new(Self::alpn(verified)), unverified: Arc::new(Self::alpn(unverified)), connect_timeout: Duration::from_secs(5) })
    }

    /// Changes the per-address connect timeout.
    ///
    /// # Parameters:
    /// - `timeout`: the timeout.
    ///
    /// # Returns
    /// The sender.
    pub fn with_connect_timeout(mut self, timeout: Duration) -> Self {
        self.connect_timeout = timeout;
        self
    }

    fn alpn(mut c: ClientConfig) -> ClientConfig {
        c.alpn_protocols = vec![b"http/1.1".to_vec()];
        c
    }

    fn pem_certs(pem: &[u8]) -> Result<Vec<CertificateDer<'static>>, String> {
        use rustls_pki_types::pem::PemObject;
        CertificateDer::pem_slice_iter(pem).collect::<Result<Vec<_>, _>>().map_err(|e| format!("invalid PEM: {e:?}"))
    }

    async fn connect(&self, addrs: &[IpAddr], port: u16) -> Result<TcpStream, SendError> {
        let mut last = String::from("no address");
        for ip in addrs {
            match tokio::time::timeout(self.connect_timeout, TcpStream::connect(SocketAddr::new(*ip, port))).await {
                Ok(Ok(s)) => return Ok(s),
                Ok(Err(e)) => last = format!("{}", e.kind()),
                Err(_) => last = "connect timeout".into(),
            }
        }
        Err(SendError::Connect(last))
    }

    async fn exchange(&self, req: &HttpRequest) -> Result<HttpResponse, SendError> {
        self.exchange_with("POST", req).await
    }

    /// One request with this method (`GET` or `POST`) to the checked
    /// addresses of `req`; no timeout of its own.
    pub(crate) async fn exchange_with(&self, method: &str, req: &HttpRequest) -> Result<HttpResponse, SendError> {
        let target = Target::parse(&req.url).ok_or_else(|| SendError::Connect("unsupported URL".into()))?;
        let tcp = self.connect(&req.addrs, target.port).await?;
        if !target.tls {
            return Self::http(tcp, method, &target, req).await;
        }
        let name = match target.host.parse::<IpAddr>() {
            Ok(ip) => ServerName::IpAddress(ip.into()),
            Err(_) => ServerName::try_from(target.host.clone()).map_err(|_| SendError::Tls("invalid host name".into()))?,
        };
        let config = if req.verify_tls { self.verified.clone() } else { self.unverified.clone() };
        let tls = TlsConnector::from(config).connect(name, tcp).await.map_err(|e| SendError::Tls(Self::tls_reason(&e)))?;
        Self::http(tls, method, &target, req).await
    }

    fn tls_reason(e: &std::io::Error) -> String {
        match e.get_ref().and_then(|inner| inner.downcast_ref::<rustls::Error>()) {
            Some(rustls::Error::InvalidCertificate(c)) => format!("invalid certificate: {c:?}"),
            Some(other) => other.to_string(),
            None => format!("{}", e.kind()),
        }
    }

    async fn http<S: AsyncRead + AsyncWrite + Unpin>(mut stream: S, method: &str, target: &Target, req: &HttpRequest) -> Result<HttpResponse, SendError> {
        let mut head = format!("{method} {} HTTP/1.1\r\nHost: {}\r\n", target.path, target.host_header);
        for (k, v) in &req.headers {
            if k.is_empty() || k.contains(['\r', '\n', ':', '\0']) || v.contains(['\r', '\n', '\0']) {
                return Err(SendError::Connect("invalid header".into()));
            }
            head.push_str(&format!("{k}: {v}\r\n"));
        }
        if let Some(auth) = &target.basic_auth {
            head.push_str(&format!("Authorization: Basic {}\r\n", STANDARD.encode(auth)));
        }
        head.push_str(&format!("Content-Length: {}\r\nConnection: close\r\n\r\n", req.body.len()));
        let io = |e: std::io::Error| SendError::Connect(format!("{}", e.kind()));
        stream.write_all(head.as_bytes()).await.map_err(io)?;
        stream.write_all(&req.body).await.map_err(io)?;
        stream.flush().await.map_err(io)?;

        let limit = Self::MAX_HEADER_BYTES + req.max_response_body + 1;
        let mut buf = Vec::new();
        let mut chunk = [0u8; 8192];
        loop {
            let n = match stream.read(&mut chunk).await {
                Ok(n) => n,
                // A TLS peer that closes without close_notify: keep what was read.
                Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof && !buf.is_empty() => 0,
                Err(e) => return Err(io(e)),
            };
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&chunk[..n]);
            if buf.len() >= limit || ResponseParser::complete(&buf) {
                break;
            }
        }
        ResponseParser::parse(&buf, req.max_response_body + 1).ok_or_else(|| SendError::Connect("malformed HTTP response".into()))
    }
}

/// HTTP/1.x response parsing.
pub struct ResponseParser;

impl ResponseParser {
    /// Parses a raw response: status, headers, and the body (de-chunked
    /// when `Transfer-Encoding: chunked`), cut at `max_body` bytes.
    ///
    /// # Parameters:
    /// - `raw`: the bytes read.
    /// - `max_body`: body bytes kept at most.
    ///
    /// # Returns
    /// The response, or `None` when the status line or headers are
    /// malformed.
    pub fn parse(raw: &[u8], max_body: usize) -> Option<HttpResponse> {
        let end = raw.windows(4).position(|w| w == b"\r\n\r\n")?;
        let head = std::str::from_utf8(&raw[..end]).ok()?;
        let mut lines = head.split("\r\n");
        let mut parts = lines.next()?.splitn(3, ' ');
        if !parts.next()?.starts_with("HTTP/1.") {
            return None;
        }
        let status: u16 = parts.next()?.parse().ok()?;
        let headers: Vec<(String, String)> =
            lines.filter_map(|l| l.split_once(':').map(|(k, v)| (k.trim().to_owned(), v.trim().to_owned()))).collect();
        let raw_body = &raw[end + 4..];
        let chunked = headers.iter().any(|(k, v)| k.eq_ignore_ascii_case("transfer-encoding") && v.to_ascii_lowercase().contains("chunked"));
        let mut body = if chunked { Self::dechunk(raw_body) } else { raw_body.to_vec() };
        if let Some(len) = Self::content_length(&headers) {
            body.truncate(len);
        }
        body.truncate(max_body);
        Some(HttpResponse { status, headers, body })
    }

    fn content_length(headers: &[(String, String)]) -> Option<usize> {
        headers.iter().find(|(k, _)| k.eq_ignore_ascii_case("content-length")).and_then(|(_, v)| v.parse().ok())
    }

    /// Whether `raw` holds a whole response by its `Content-Length`, so the
    /// reader can stop without waiting for the peer to close.
    fn complete(raw: &[u8]) -> bool {
        let Some(end) = raw.windows(4).position(|w| w == b"\r\n\r\n") else { return false };
        let Ok(head) = std::str::from_utf8(&raw[..end]) else { return false };
        let headers: Vec<(String, String)> =
            head.split("\r\n").skip(1).filter_map(|l| l.split_once(':').map(|(k, v)| (k.trim().to_owned(), v.trim().to_owned()))).collect();
        Self::content_length(&headers).is_some_and(|len| raw.len() >= end + 4 + len)
    }

    fn dechunk(mut raw: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        while let Some(eol) = raw.windows(2).position(|w| w == b"\r\n") {
            let size_line = std::str::from_utf8(&raw[..eol]).unwrap_or("");
            let Ok(size) = usize::from_str_radix(size_line.split(';').next().unwrap_or("").trim(), 16) else { break };
            raw = &raw[eol + 2..];
            if size == 0 {
                break;
            }
            let take = size.min(raw.len());
            out.extend_from_slice(&raw[..take]);
            raw = &raw[take..];
            raw = raw.strip_prefix(b"\r\n").unwrap_or(raw);
        }
        out
    }
}

impl HttpSender for HttpsSender {
    async fn send<'a>(&'a self, req: &'a HttpRequest) -> Result<HttpResponse, SendError> {
        match tokio::time::timeout(req.timeout, self.exchange(req)).await {
            Ok(r) => r,
            Err(_) => Err(SendError::Timeout),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_targets() {
        let t = Target::parse("https://u%40x:p%3Aw@hooks.example:8443/in?a=1").unwrap();
        assert_eq!((t.tls, t.host.as_str(), t.port), (true, "hooks.example", 8443));
        assert_eq!((t.host_header.as_str(), t.path.as_str()), ("hooks.example:8443", "/in?a=1"));
        assert_eq!(t.basic_auth.as_deref(), Some("u@x:p:w"));
        let t = Target::parse("http://[::1]/p").unwrap();
        assert_eq!((t.host.as_str(), t.port, t.host_header.as_str()), ("::1", 80, "[::1]"));
        assert!(Target::parse("ftp://x/").is_none());
    }

    #[test]
    fn parses_responses() {
        let r = ResponseParser::parse(b"HTTP/1.1 202 Accepted\r\nX-A: b\r\nContent-Length: 11\r\n\r\nhello world", 5).unwrap();
        assert_eq!((r.status, r.body.as_slice()), (202, &b"hello"[..]));
        let c = ResponseParser::parse(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n6\r\n world\r\n0\r\n\r\n", 100).unwrap();
        assert_eq!(c.body, b"hello world");
        assert!(ResponseParser::parse(b"garbage", 10).is_none());
        assert!(ResponseParser::complete(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok"));
        assert!(!ResponseParser::complete(b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\nok"));
    }
}
