//! Production adapters the consumers need that no other crate provides yet:
//! the webhooks `RepoContext`, `HttpSender` and `Resolver`, and the outbox
//! handler that runs the notifications consumer.

use std::future::Future;
use std::net::{IpAddr, SocketAddr};

use gitvault_core::outbox::{HandlerError, OutboxHandler, OutboxRecord};
use gitvault_core::RepoId;
use gitvault_notify::ports::{Directory, Outgoing};
use gitvault_notify::UnixTime;
use gitvault_repos::model::Visibility;
use gitvault_store_mysql::accounts::MysqlUserStore;
use gitvault_store_mysql::notify::MysqlNotifyConsumer;
use gitvault_store_mysql::repos::MysqlRepoStore;
use gitvault_users::{UserId, UserStore};
use gitvault_webhooks::consumer::RepoContext;
use gitvault_webhooks::delivery::{HttpRequest, HttpResponse, HttpSender, Resolver, SendError};
use gitvault_webhooks::payload::{Pusher, RepoInfo};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

/// Current repository and pusher state for webhook payloads (fundamental
/// 08, decision 5), from the repositories and users stores.
pub struct MysqlRepoContext {
    pub repos: MysqlRepoStore,
    pub users: MysqlUserStore,
    /// `GITVAULT_WEB_BASE`.
    pub base_url: String,
}

impl MysqlRepoContext {
    async fn info(&self, repo: RepoId) -> Result<Option<RepoInfo>, String> {
        let Some(r) = self.repos.get_async(repo).await.map_err(|e| format!("{e:?}"))? else { return Ok(None) };
        if !r.active {
            return Ok(None);
        }
        Ok(Some(RepoInfo {
            id: r.id.get(),
            name: r.name,
            owner_login: r.owner_login,
            private: r.visibility != Visibility::Public,
            default_branch: r.default_branch,
            description: r.description,
            base_url: self.base_url.clone(),
        }))
    }

    async fn find_pusher(&self, actor: u64) -> Result<Option<Pusher>, String> {
        let user = self.users.get(UserId(actor)).await.map_err(|e| format!("{e:?}"))?;
        // The users adapter does not expose the primary email here; legacy
        // push payloads carry it (`push_payload.rb`). See the crate report.
        Ok(user.map(|u| Pusher { login: u.login, email: None }))
    }
}

impl RepoContext for MysqlRepoContext {
    fn repo_info<'a>(&'a self, repo: RepoId) -> impl Future<Output = Result<Option<RepoInfo>, String>> + Send + 'a {
        self.info(repo)
    }

    fn pusher<'a>(&'a self, actor: u64) -> impl Future<Output = Result<Option<Pusher>, String>> + Send + 'a {
        self.find_pusher(actor)
    }
}

/// DNS through the system resolver (`getaddrinfo` on the blocking pool).
#[derive(Clone, Copy, Debug, Default)]
pub struct DnsResolver;

impl Resolver for DnsResolver {
    async fn resolve<'a>(&'a self, host: &'a str, port: u16) -> Result<Vec<IpAddr>, String> {
        let addrs = tokio::net::lookup_host((host, port)).await.map_err(|e| format!("dns: {}", e.kind()))?;
        Ok(addrs.map(|a| a.ip()).collect())
    }
}

/// HTTP/1.1 over plain TCP. Connects only to the SSRF-checked `addrs`, never
/// follows redirects, stops reading after `max_response_body` bytes of body
/// and gives up after `timeout`, as `HttpSender` requires. `https://` URLs
/// fail with `SendError::Tls`: this build has no TLS client (the config
/// refuses to start the webhooks consumer unless the operator acknowledges
/// that with `GITVAULT_WEBHOOKS_HTTP_ONLY=true`).
#[derive(Clone, Copy, Debug, Default)]
pub struct PlainHttpSender;

/// `(host header, port, path-and-query)` of an `http://` URL.
pub fn split_http_url(url: &str) -> Option<(String, u16, String)> {
    let rest = url.strip_prefix("http://")?;
    let (authority, path) = match rest.find(['/', '?']) {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    let authority = authority.rsplit('@').next()?;
    if authority.is_empty() {
        return None;
    }
    // `[v6]:port`, `[v6]`, `host:port` or `host`.
    let port_part = match authority.strip_prefix('[') {
        Some(v6) => v6.split_once(']')?.1.strip_prefix(':'),
        None => authority.rsplit_once(':').map(|(_, p)| p),
    };
    let port = match port_part {
        Some(p) => p.parse().ok()?,
        None => 80,
    };
    let path = if path.starts_with('?') { format!("/{path}") } else { path.to_owned() };
    Some((authority.to_owned(), port, path))
}

/// Header block cap; a response whose headers exceed it is cut there.
const MAX_HEADER_BYTES: usize = 64 * 1024;

async fn exchange(req: &HttpRequest) -> Result<HttpResponse, SendError> {
    if req.url.starts_with("https://") {
        return Err(SendError::Tls("https delivery needs a TLS client, which this build lacks".into()));
    }
    let (host, port, path) = split_http_url(&req.url).ok_or_else(|| SendError::Connect("unsupported URL".into()))?;
    let mut stream = None;
    let mut last = String::from("no address");
    for ip in &req.addrs {
        match TcpStream::connect(SocketAddr::new(*ip, port)).await {
            Ok(s) => {
                stream = Some(s);
                break;
            }
            Err(e) => last = format!("{}", e.kind()),
        }
    }
    let mut stream = stream.ok_or(SendError::Connect(last))?;
    let mut head = format!("POST {path} HTTP/1.1\r\nHost: {host}\r\n");
    for (k, v) in &req.headers {
        if k.contains(['\r', '\n', ':']) || v.contains(['\r', '\n']) {
            return Err(SendError::Connect("invalid header".into()));
        }
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str(&format!("Content-Length: {}\r\nConnection: close\r\n\r\n", req.body.len()));
    let io = |e: std::io::Error| SendError::Connect(format!("{}", e.kind()));
    stream.write_all(head.as_bytes()).await.map_err(io)?;
    stream.write_all(&req.body).await.map_err(io)?;

    let limit = MAX_HEADER_BYTES + req.max_response_body;
    let mut buf = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        let n = stream.read(&mut chunk).await.map_err(io)?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
        if buf.len() >= limit {
            break;
        }
    }
    parse_response(&buf, req.max_response_body).ok_or_else(|| SendError::Connect("malformed HTTP response".into()))
}

/// Parses a raw HTTP/1.x response. The body is kept as received (chunked
/// encoding is not decoded) and cut at `max_body` bytes.
pub fn parse_response(raw: &[u8], max_body: usize) -> Option<HttpResponse> {
    let end = raw.windows(4).position(|w| w == b"\r\n\r\n")?;
    let head = std::str::from_utf8(&raw[..end]).ok()?;
    let mut lines = head.split("\r\n");
    let status_line = lines.next()?;
    let mut parts = status_line.splitn(3, ' ');
    if !parts.next()?.starts_with("HTTP/1.") {
        return None;
    }
    let status: u16 = parts.next()?.parse().ok()?;
    let headers = lines
        .filter_map(|l| l.split_once(':').map(|(k, v)| (k.trim().to_owned(), v.trim().to_owned())))
        .collect();
    let body = raw[end + 4..].iter().take(max_body).copied().collect();
    Some(HttpResponse { status, headers, body })
}

impl HttpSender for PlainHttpSender {
    async fn send<'a>(&'a self, req: &'a HttpRequest) -> Result<HttpResponse, SendError> {
        match tokio::time::timeout(req.timeout, exchange(req)).await {
            Ok(r) => r,
            Err(_) => Err(SendError::Timeout),
        }
    }
}

/// Runs the notifications consumer for each relayed record. Records that do
/// not notify (ref updates) are accepted untouched. Storage errors are
/// retryable; the runtime's attempt cap dead-letters a row that keeps
/// failing.
pub struct NotifyHandler<D, O> {
    pub consumer: MysqlNotifyConsumer,
    pub directory: D,
    pub outgoing: O,
}

impl<D: Directory + Sync, O: Outgoing + Sync> OutboxHandler for NotifyHandler<D, O> {
    fn name(&self) -> &'static str {
        "notifications"
    }

    async fn handle<'a>(&'a self, record: &'a OutboxRecord) -> Result<(), HandlerError> {
        let Some(ev) = gitvault_notify::consumer::decode(record) else { return Ok(()) };
        let now = UnixTime((gitvault_core::outbox::UnixMillis::now().0 / 1000) as i64);
        match self.consumer.handle(&ev, now, &self.directory, &self.outgoing).await {
            Ok(_) => Ok(()),
            Err(e) => Err(HandlerError::Retryable(format!("{e:?}"))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_http_urls() {
        assert_eq!(split_http_url("http://h.example/x?y=1"), Some(("h.example".into(), 80, "/x?y=1".into())));
        assert_eq!(split_http_url("http://h.example:8080"), Some(("h.example:8080".into(), 8080, "/".into())));
        assert_eq!(split_http_url("http://h.example?q"), Some(("h.example".into(), 80, "/?q".into())));
        assert_eq!(split_http_url("http://[::1]:9000/p"), Some(("[::1]:9000".into(), 9000, "/p".into())));
        assert_eq!(split_http_url("http://[::1]/p"), Some(("[::1]".into(), 80, "/p".into())));
        assert_eq!(split_http_url("https://h.example/"), None);
        assert_eq!(split_http_url("http://h.example:port/"), None);
    }

    #[test]
    fn parses_responses() {
        let r = parse_response(b"HTTP/1.1 202 Accepted\r\nX-A: b\r\n\r\nhello world", 5).unwrap();
        assert_eq!(r.status, 202);
        assert_eq!(r.headers, [("X-A".to_string(), "b".to_string())]);
        assert_eq!(r.body, b"hello");
        assert!(parse_response(b"garbage", 10).is_none());
    }

    #[tokio::test]
    async fn sends_to_a_local_listener_and_refuses_https() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = tokio::spawn(async move {
            let (mut s, _) = listener.accept().await.unwrap();
            let mut buf = vec![0u8; 4096];
            let mut got = Vec::new();
            while !String::from_utf8_lossy(&got).contains("{\"a\":1}") {
                let n = s.read(&mut buf).await.unwrap();
                got.extend_from_slice(&buf[..n]);
            }
            s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok").await.unwrap();
            String::from_utf8(got).unwrap()
        });
        let req = HttpRequest {
            url: format!("http://hooks.example:{port}/in"),
            addrs: vec!["127.0.0.1".parse().unwrap()],
            headers: vec![("X-GitVault-Event".into(), "push".into())],
            body: b"{\"a\":1}".to_vec(),
            timeout: std::time::Duration::from_secs(5),
            verify_tls: true,
            max_response_body: 1024,
        };
        let resp = PlainHttpSender.send(&req).await.unwrap();
        assert_eq!((resp.status, resp.body.as_slice()), (200, &b"ok"[..]));
        let raw = server.await.unwrap();
        assert!(raw.starts_with("POST /in HTTP/1.1\r\n"));
        assert!(raw.contains(&format!("Host: hooks.example:{port}\r\n")));
        assert!(raw.contains("X-GitVault-Event: push\r\n"));

        let https = HttpRequest { url: "https://hooks.example/".into(), ..req };
        assert!(matches!(PlainHttpSender.send(&https).await, Err(SendError::Tls(_))));
    }
}
