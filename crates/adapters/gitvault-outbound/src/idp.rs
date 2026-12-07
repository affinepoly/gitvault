//! Outbound HTTP to OpenID providers (`gitvault_sso::oidc::IdpHttp`).
//!
//! The issuer URL is set by enterprise owners, so requests get the webhook
//! sender's protections: HTTPS with certificate verification, addresses
//! resolved once and checked against private, loopback and reserved
//! ranges (the webhooks rule), no redirects, a timeout and a size cap. URLs
//! with credentials are refused. Plain HTTP and loopback addresses are
//! allowed only with [`IdpClient::allow_insecure`] (development and
//! tests).

use std::time::Duration;

use gitvault_sso::oidc::{IdpHttp, IdpResponse};
use gitvault_webhooks::delivery::{HttpRequest, Resolver};
use gitvault_webhooks::url_rules::check_resolved_addr;

use crate::dns::SystemResolver;
use crate::http::{HttpsSender, Target};

/// The OIDC HTTP client.
#[derive(Clone, Debug)]
pub struct IdpClient {
    sender: HttpsSender,
    /// Allow `http://` and loopback addresses (development and tests only).
    pub allow_insecure: bool,
    /// The whole exchange's time limit.
    pub timeout: Duration,
    /// Response bytes kept at most.
    pub max_body: usize,
}

impl IdpClient {
    /// A client over a sender.
    ///
    /// # Parameters:
    /// - `sender`: the TLS client (its roots decide which providers are
    ///   trusted).
    /// - `allow_insecure`: allow plain HTTP and loopback (development).
    ///
    /// # Returns
    /// The client, with a 10 second timeout and a 512 KiB body cap.
    pub fn new(sender: HttpsSender, allow_insecure: bool) -> Self {
        Self { sender, allow_insecure, timeout: Duration::from_secs(10), max_body: 512 * 1024 }
    }

    async fn send(&self, method: &str, url: &str, headers: Vec<(String, String)>, body: Vec<u8>) -> Result<IdpResponse, String> {
        let target = Target::parse(url).ok_or("unsupported URL")?;
        if target.basic_auth.is_some() {
            return Err("URLs with credentials are refused".into());
        }
        if !target.tls && !self.allow_insecure {
            return Err("the identity provider must use https".into());
        }
        let addrs = SystemResolver.resolve(&target.host, target.port).await?;
        if addrs.is_empty() {
            return Err("dns: no address".into());
        }
        for a in &addrs {
            check_resolved_addr(*a, self.allow_insecure).map_err(|b| format!("address {} is not allowed", b.0))?;
        }
        let req = HttpRequest {
            url: url.to_owned(),
            addrs,
            headers,
            body,
            timeout: self.timeout,
            verify_tls: true,
            max_response_body: self.max_body,
        };
        let res = tokio::time::timeout(self.timeout, self.sender.exchange_with(method, &req))
            .await
            .map_err(|_| "timeout".to_owned())?
            .map_err(|e| format!("{e:?}"))?;
        if res.body.len() > self.max_body {
            return Err("response too large".into());
        }
        Ok(IdpResponse { status: res.status, body: res.body })
    }
}

impl IdpHttp for IdpClient {
    async fn get<'a>(&'a self, url: &'a str) -> Result<IdpResponse, String> {
        let headers = vec![("Accept".to_owned(), "application/json".to_owned()), ("User-Agent".to_owned(), "GitVault".to_owned())];
        self.send("GET", url, headers, Vec::new()).await
    }

    async fn post_form<'a>(&'a self, url: &'a str, form: &'a [(String, String)]) -> Result<IdpResponse, String> {
        let body = url::form_urlencoded::Serializer::new(String::new()).extend_pairs(form.iter()).finish().into_bytes();
        let headers = vec![
            ("Accept".to_owned(), "application/json".to_owned()),
            ("Content-Type".to_owned(), "application/x-www-form-urlencoded".to_owned()),
            ("User-Agent".to_owned(), "GitVault".to_owned()),
        ];
        self.send("POST", url, headers, body).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// A one-shot HTTP server on loopback answering `body`.
    async fn serve_once(body: &'static str) -> (String, tokio::task::JoinHandle<String>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/.well-known/openid-configuration", listener.local_addr().unwrap());
        let task = tokio::spawn(async move {
            let (mut s, _) = listener.accept().await.unwrap();
            let mut buf = vec![0u8; 4096];
            let n = s.read(&mut buf).await.unwrap();
            let reply = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nContent-Type: application/json\r\n\r\n{body}", body.len());
            s.write_all(reply.as_bytes()).await.unwrap();
            String::from_utf8_lossy(&buf[..n]).into_owned()
        });
        (url, task)
    }

    #[tokio::test]
    async fn gets_json_and_refuses_unsafe_targets() {
        let (url, task) = serve_once("{\"ok\":true}").await;
        let dev = IdpClient::new(HttpsSender::new(None).unwrap(), true);
        let res = dev.get(&url).await.unwrap();
        assert_eq!((res.status, res.body.as_slice()), (200, &b"{\"ok\":true}"[..]));
        assert!(task.await.unwrap().starts_with("GET /.well-known/openid-configuration HTTP/1.1\r\n"));

        let prod = IdpClient::new(HttpsSender::new(None).unwrap(), false);
        assert!(prod.get(&url).await.unwrap_err().contains("https"));
        assert!(prod.get("https://127.0.0.1:1/x").await.unwrap_err().contains("not allowed"));
        assert!(prod.get("https://10.0.0.1/x").await.unwrap_err().contains("not allowed"));
        assert!(prod.get("https://u:p@idp.example/x").await.unwrap_err().contains("credentials"));
    }

    #[tokio::test]
    async fn posts_forms() {
        let (url, task) = serve_once("{\"id_token\":\"x\"}").await;
        let dev = IdpClient::new(HttpsSender::new(None).unwrap(), true);
        let form = vec![("code".to_owned(), "a b&c".to_owned())];
        assert_eq!(dev.post_form(&url, &form).await.unwrap().status, 200);
        let seen = task.await.unwrap();
        assert!(seen.starts_with("POST "));
        assert!(seen.ends_with("code=a+b%26c"));
    }
}
