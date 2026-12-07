//! Webhook delivery end to end against local HTTP and HTTPS receivers:
//! the delivery worker, the real `HttpsSender`, signatures checked the way
//! a receiver checks them, retries, SSRF refusals (loopback, DNS
//! rebinding), redirects, response caps and timeouts.

mod common;

use std::collections::HashMap;
use std::future::Future;
use std::net::IpAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::TestCert;
use gitvault_core::StorageError;
use gitvault_jobs::{ManualClock, RetryPolicy};
use gitvault_outbound::HttpsSender;
use gitvault_webhooks::delivery::{DeliveryPolicy, HttpRequest, HttpSender, Resolver, SendError};
use gitvault_webhooks::events::TargetKind;
use gitvault_webhooks::hook::{Hook, HookTarget};
use gitvault_webhooks::log::MemDeliveryLog;
use gitvault_webhooks::payload::Envelope;
use gitvault_webhooks::queue::{DeliveryQueue, MemDeliveryQueue, NewDelivery};
use gitvault_webhooks::worker::{DeliveryMetrics, DeliveryWorker, DeliveryWorkerConfig, HookLookup, JobOutcome};
use rustls::ServerConfig;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpListener;

/// One request a receiver got.
#[derive(Clone, Debug)]
struct Received {
    head: String,
    body: Vec<u8>,
}

impl Received {
    fn header(&self, name: &str) -> Option<String> {
        self.head.lines().find_map(|l| {
            let (k, v) = l.split_once(':')?;
            k.eq_ignore_ascii_case(name).then(|| v.trim().to_owned())
        })
    }
}

/// A local receiver answering with scripted raw responses (the last one
/// repeats). `None` as a response means: never answer.
struct Receiver {
    port: u16,
    got: Arc<Mutex<Vec<Received>>>,
}

impl Receiver {
    async fn start(tls: Option<Arc<ServerConfig>>, responses: Vec<Option<Vec<u8>>>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let got = Arc::new(Mutex::new(Vec::new()));
        let g = got.clone();
        tokio::spawn(async move {
            let mut n = 0usize;
            loop {
                let Ok((tcp, _)) = listener.accept().await else { return };
                let resp = responses.get(n).or(responses.last()).cloned().flatten();
                n += 1;
                let g = g.clone();
                let tls = tls.clone();
                tokio::spawn(async move {
                    match tls {
                        Some(cfg) => {
                            if let Ok(s) = tokio_rustls::TlsAcceptor::from(cfg).accept(tcp).await {
                                Self::serve(s, resp, g).await;
                            }
                        }
                        None => Self::serve(tcp, resp, g).await,
                    }
                });
            }
        });
        Self { port, got }
    }

    async fn serve<S: AsyncRead + AsyncWrite + Unpin>(mut s: S, resp: Option<Vec<u8>>, got: Arc<Mutex<Vec<Received>>>) {
        let mut buf = Vec::new();
        let mut chunk = [0u8; 4096];
        let (head, body) = loop {
            let Ok(n) = s.read(&mut chunk).await else { return };
            if n == 0 {
                return;
            }
            buf.extend_from_slice(&chunk[..n]);
            let Some(end) = buf.windows(4).position(|w| w == b"\r\n\r\n") else { continue };
            let head = String::from_utf8_lossy(&buf[..end]).into_owned();
            let len: usize = head
                .lines()
                .find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse().unwrap()))
                .unwrap_or(0);
            if buf.len() >= end + 4 + len {
                break (head, buf[end + 4..end + 4 + len].to_vec());
            }
        };
        got.lock().unwrap().push(Received { head, body });
        match resp {
            Some(r) => {
                let _ = s.write_all(&r).await;
                let _ = s.shutdown().await;
            }
            None => tokio::time::sleep(Duration::from_secs(60)).await,
        }
    }

    fn requests(&self) -> Vec<Received> {
        self.got.lock().unwrap().clone()
    }
}

fn ok(body: &str) -> Option<Vec<u8>> {
    Some(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nX-Receiver: yes\r\n\r\n{body}", body.len()).into_bytes())
}

fn status(code: u16, extra: &str) -> Option<Vec<u8>> {
    Some(format!("HTTP/1.1 {code} X\r\nContent-Length: 0\r\n{extra}\r\n").into_bytes())
}

/// Resolves every name to fixed addresses, counting lookups.
struct StaticDns {
    answers: Mutex<Vec<Vec<IpAddr>>>,
    lookups: Mutex<usize>,
}

impl StaticDns {
    fn new(answers: &[&[&str]]) -> Self {
        Self {
            answers: Mutex::new(answers.iter().map(|a| a.iter().map(|s| s.parse().unwrap()).collect()).collect()),
            lookups: Mutex::new(0),
        }
    }
}

impl Resolver for StaticDns {
    fn resolve<'a>(&'a self, _host: &'a str, _port: u16) -> impl Future<Output = Result<Vec<IpAddr>, String>> + Send + 'a {
        let mut n = self.lookups.lock().unwrap();
        let answers = self.answers.lock().unwrap();
        let a = answers.get(*n).or(answers.last()).cloned().unwrap_or_default();
        *n += 1;
        std::future::ready(Ok(a))
    }
}

#[derive(Default)]
struct Hooks(Mutex<HashMap<u64, Hook>>);

impl HookLookup for Hooks {
    fn hook(&self, id: u64) -> impl Future<Output = Result<Option<Hook>, StorageError>> + Send + '_ {
        std::future::ready(Ok(self.0.lock().unwrap().get(&id).cloned()))
    }
}

type Worker = DeliveryWorker<Arc<MemDeliveryQueue>, Hooks, Arc<MemDeliveryLog>, HttpsSender, StaticDns, Arc<ManualClock>>;

struct Setup {
    worker: Arc<Worker>,
    queue: Arc<MemDeliveryQueue>,
    log: Arc<MemDeliveryLog>,
    clock: Arc<ManualClock>,
}

fn setup(url: &str, secret: Option<&str>, sender: HttpsSender, dns: StaticDns, policy: DeliveryPolicy) -> Setup {
    let hooks = Hooks::default();
    let mut h = Hook::new_web(HookTarget { kind: TargetKind::Repository, id: 1 }, url, &["push"]);
    h.id = Some(9);
    h.set_config("content_type", "json");
    if let Some(s) = secret {
        h.set_config("secret", s);
    }
    hooks.0.lock().unwrap().insert(9, h);
    let queue = Arc::new(MemDeliveryQueue::default());
    let log = Arc::new(MemDeliveryLog::default());
    let clock = Arc::new(ManualClock::at(1_000_000));
    let mut config = DeliveryWorkerConfig::new("test-worker");
    config.retry = RetryPolicy { base: Duration::from_secs(1), cap: Duration::from_secs(2), max_attempts: 3 };
    let worker = Arc::new(DeliveryWorker {
        queue: queue.clone(),
        hooks,
        log: log.clone(),
        sender,
        resolver: dns,
        clock: clock.clone(),
        policy,
        config,
        metrics: DeliveryMetrics::default(),
    });
    Setup { worker, queue, log, clock }
}

impl Setup {
    async fn push(&self, guid: &str) {
        let env = Envelope { event: "push".into(), action: None, guid: guid.into(), payload: serde_json::json!({"ref": "refs/heads/main"}) };
        self.queue.enqueue(NewDelivery { hook_id: 9, envelope: env, redelivery: false }, gitvault_jobs::Clock::now(&*self.clock)).await.unwrap();
    }
}

fn loopback_policy() -> DeliveryPolicy {
    DeliveryPolicy { allow_loopback: true, timeout: Duration::from_secs(5), ..DeliveryPolicy::default() }
}

/// What a receiver does: HMAC-SHA256 of the raw body with the shared
/// secret, compared in constant time with the header.
fn receiver_verifies(secret: &str, body: &[u8], header: &str) -> bool {
    let Some(hex_sig) = header.strip_prefix("sha256=") else { return false };
    let Some(sig) = (0..hex_sig.len()).step_by(2).map(|i| u8::from_str_radix(hex_sig.get(i..i + 2)?, 16).ok()).collect::<Option<Vec<u8>>>() else {
        return false;
    };
    ring::hmac::verify(&ring::hmac::Key::new(ring::hmac::HMAC_SHA256, secret.as_bytes()), body, &sig).is_ok()
}

#[tokio::test]
async fn https_delivery_is_signed_verified_and_logged() {
    let cert = TestCert::new(&["hooks.test"]);
    let rx = Receiver::start(Some(cert.server.clone()), vec![ok("thanks")]).await;
    let sender = HttpsSender::new(Some(cert.pem.as_bytes())).unwrap();
    let s = setup(&format!("https://hooks.test:{}/in?x=1", rx.port), Some("It's a Secret"), sender, StaticDns::new(&[&["127.0.0.1"]]), loopback_policy());
    s.push("guid-1").await;
    let t = s.worker.tick().await.unwrap();
    assert_eq!(t.count(JobOutcome::Succeeded), 1);

    let got = rx.requests();
    assert_eq!(got.len(), 1);
    let r = &got[0];
    assert!(r.head.starts_with("POST /in?x=1 HTTP/1.1"));
    assert_eq!(r.header("Host").as_deref(), Some(&*format!("hooks.test:{}", rx.port)));
    assert_eq!(r.header("X-GitVault-Event").as_deref(), Some("push"));
    assert_eq!(r.header("X-GitVault-Delivery").as_deref(), Some("guid-1"));
    assert_eq!(r.header("Content-Type").as_deref(), Some("application/json"));
    assert!(r.header("User-Agent").unwrap().starts_with("GitVault-Hookshot/"));
    assert!(receiver_verifies("It's a Secret", &r.body, &r.header("X-Hub-Signature-256").unwrap()));
    assert!(!receiver_verifies("wrong", &r.body, &r.header("X-Hub-Signature-256").unwrap()));
    assert!(r.header("X-Hub-Signature").unwrap().starts_with("sha1="));

    let log = s.log.all();
    assert_eq!(log.len(), 1);
    let rec = &log[0].record;
    assert_eq!((rec.status_code, rec.status.as_str()), (200, "OK"));
    assert_eq!(rec.url, format!("https://hooks.test:{}/in", rx.port), "query dropped from the logged URL");
    assert_eq!(rec.response_body, b"thanks");
    assert!(rec.response_headers.iter().any(|(k, v)| k == "X-Receiver" && v == "yes"));
    assert_eq!(rec.request_body, r.body);
}

#[tokio::test]
async fn untrusted_certificates_fail_unless_insecure_ssl() {
    let cert = TestCert::new(&["hooks.test"]);
    let rx = Receiver::start(Some(cert.server.clone()), vec![ok("")]).await;
    // The sender does not trust the test certificate.
    let s = setup(&format!("https://hooks.test:{}/", rx.port), None, HttpsSender::new(None).unwrap(), StaticDns::new(&[&["127.0.0.1"]]), loopback_policy());
    s.push("g").await;
    s.worker.tick().await.unwrap();
    let rec = &s.log.all()[0].record;
    assert_eq!(rec.status_code, 0);
    assert!(rec.status.starts_with("tls error"), "{}", rec.status);
    assert!(rx.requests().is_empty(), "nothing sent over an unverified connection");

    // A certificate for another name is refused too, even when trusted.
    let other = TestCert::new(&["other.test"]);
    let rx2 = Receiver::start(Some(other.server.clone()), vec![ok("")]).await;
    let s2 = setup(&format!("https://hooks.test:{}/", rx2.port), None, HttpsSender::new(Some(other.pem.as_bytes())).unwrap(), StaticDns::new(&[&["127.0.0.1"]]), loopback_policy());
    s2.push("g").await;
    s2.worker.tick().await.unwrap();
    assert!(s2.log.all()[0].record.status.starts_with("tls error"));

    // insecure_ssl = "1": delivered.
    let insecure = setup(&format!("https://hooks.test:{}/", rx.port), None, HttpsSender::new(None).unwrap(), StaticDns::new(&[&["127.0.0.1"]]), loopback_policy());
    insecure.worker.hooks.0.lock().unwrap().get_mut(&9).unwrap().set_config("insecure_ssl", "1");
    insecure.push("g2").await;
    assert_eq!(insecure.worker.tick().await.unwrap().count(JobOutcome::Succeeded), 1);
    assert_eq!(rx.requests().len(), 1);
}

#[tokio::test]
async fn server_errors_are_retried_with_backoff() {
    let rx = Receiver::start(None, vec![status(500, ""), status(503, ""), ok("finally")]).await;
    let s = setup(&format!("http://hooks.test:{}/", rx.port), Some("s"), HttpsSender::new(None).unwrap(), StaticDns::new(&[&["127.0.0.1"]]), loopback_policy());
    s.push("g").await;
    assert_eq!(s.worker.tick().await.unwrap().count(JobOutcome::Retried), 1);
    assert!(s.worker.tick().await.unwrap().jobs.is_empty(), "backing off");
    s.clock.advance(Duration::from_secs(1));
    assert_eq!(s.worker.tick().await.unwrap().count(JobOutcome::Retried), 1);
    s.clock.advance(Duration::from_secs(2));
    assert_eq!(s.worker.tick().await.unwrap().count(JobOutcome::Succeeded), 1);
    let codes: Vec<u16> = s.log.all().iter().map(|r| r.record.status_code).collect();
    assert_eq!(codes, [500, 503, 200]);
    let guids: Vec<String> = rx.requests().iter().map(|r| r.header("X-GitVault-Delivery").unwrap()).collect();
    assert_eq!(guids, ["g", "g", "g"], "every attempt carries the same delivery id");
}

#[tokio::test]
async fn loopback_and_private_targets_are_refused_before_connecting() {
    let rx = Receiver::start(None, vec![ok("")]).await;
    let strict = DeliveryPolicy { timeout: Duration::from_secs(5), ..DeliveryPolicy::default() };
    for (url, dns) in [
        (format!("http://127.0.0.1:{}/", rx.port), StaticDns::new(&[&["127.0.0.1"]])),
        (format!("http://localhost:{}/", rx.port), StaticDns::new(&[&["127.0.0.1"]])),
        (format!("http://hooks.test:{}/", rx.port), StaticDns::new(&[&["10.0.0.7"]])),
        // One blocked address among public ones refuses the delivery.
        (format!("http://hooks.test:{}/", rx.port), StaticDns::new(&[&["93.184.216.34", "127.0.0.1"]])),
        (format!("http://[::ffff:127.0.0.1]:{}/", rx.port), StaticDns::new(&[&[]])),
    ] {
        let s = setup(&url, None, HttpsSender::new(None).unwrap(), dns, strict.clone());
        s.push("g").await;
        assert_eq!(s.worker.tick().await.unwrap().count(JobOutcome::Failed), 1, "{url}");
        let rec = &s.log.all()[0].record;
        assert!(rec.status.starts_with("blocked"), "{url}: {}", rec.status);
        assert!(s.queue.is_empty(), "refusals are not retried");
    }
    assert!(rx.requests().is_empty());
}

#[tokio::test]
async fn dns_rebinding_cannot_redirect_the_connection() {
    let rx = Receiver::start(None, vec![ok("")]).await;
    // A name whose later answers are loopback: the delivery resolves once,
    // checks that answer and hands exactly those addresses to the sender.
    // (The first answer is in a refused range so that no packet leaves the
    // machine; the point is the single lookup and that the loopback answer
    // is never used.)
    let dns = StaticDns::new(&[&["192.0.2.1"], &["127.0.0.1"]]);
    let strict = DeliveryPolicy { timeout: Duration::from_secs(2), ..DeliveryPolicy::default() };
    let sender = HttpsSender::new(None).unwrap().with_connect_timeout(Duration::from_millis(200));
    let s = setup(&format!("http://rebind.test:{}/", rx.port), None, sender, dns, strict);
    s.push("g").await;
    s.worker.tick().await.unwrap();
    assert_eq!(*s.worker.resolver.lookups.lock().unwrap(), 1, "one lookup per attempt");
    assert!(s.log.all()[0].record.status.starts_with("blocked"));
    assert!(rx.requests().is_empty());

    // And the sender itself never resolves: it connects to the given address
    // even though the host name does not exist.
    let req = HttpRequest {
        url: format!("http://does-not-resolve.invalid:{}/x", rx.port),
        addrs: vec!["127.0.0.1".parse().unwrap()],
        headers: vec![],
        body: b"{}".to_vec(),
        timeout: Duration::from_secs(5),
        verify_tls: true,
        max_response_body: 1024,
    };
    let resp = HttpsSender::new(None).unwrap().send(&req).await.unwrap();
    assert_eq!(resp.status, 200);
    assert_eq!(rx.requests()[0].header("Host").as_deref(), Some(&*format!("does-not-resolve.invalid:{}", rx.port)));
}

#[tokio::test]
async fn redirects_are_recorded_not_followed() {
    let target = Receiver::start(None, vec![ok("")]).await;
    let rx = Receiver::start(None, vec![status(302, &format!("Location: http://127.0.0.1:{}/stolen\r\n", target.port))]).await;
    let s = setup(&format!("http://hooks.test:{}/", rx.port), None, HttpsSender::new(None).unwrap(), StaticDns::new(&[&["127.0.0.1"]]), loopback_policy());
    s.push("g").await;
    assert_eq!(s.worker.tick().await.unwrap().count(JobOutcome::Failed), 1);
    let rec = &s.log.all()[0].record;
    assert_eq!((rec.status_code, rec.status.as_str()), (302, "Redirect not followed (302)"));
    assert!(target.requests().is_empty());
}

#[tokio::test]
async fn large_responses_are_capped_and_slow_ones_time_out() {
    let big = "x".repeat(200_000);
    let rx = Receiver::start(None, vec![ok(&big)]).await;
    let policy = DeliveryPolicy { max_response_body: 1000, ..loopback_policy() };
    let s = setup(&format!("http://hooks.test:{}/", rx.port), None, HttpsSender::new(None).unwrap(), StaticDns::new(&[&["127.0.0.1"]]), policy);
    s.push("g").await;
    s.worker.tick().await.unwrap();
    let rec = &s.log.all()[0].record;
    assert_eq!((rec.response_body.len(), rec.response_truncated), (1000, true));

    let silent = Receiver::start(None, vec![None]).await;
    let policy = DeliveryPolicy { timeout: Duration::from_millis(300), ..loopback_policy() };
    let s = setup(&format!("http://hooks.test:{}/", silent.port), None, HttpsSender::new(None).unwrap(), StaticDns::new(&[&["127.0.0.1"]]), policy);
    s.push("g").await;
    assert_eq!(s.worker.tick().await.unwrap().count(JobOutcome::Retried), 1);
    assert_eq!(s.log.all()[0].record.status, "timed out");
}

#[tokio::test]
async fn url_credentials_become_basic_auth_and_stay_out_of_the_log() {
    let rx = Receiver::start(None, vec![ok("")]).await;
    let s = setup(&format!("http://user:pa%24s@hooks.test:{}/", rx.port), None, HttpsSender::new(None).unwrap(), StaticDns::new(&[&["127.0.0.1"]]), loopback_policy());
    s.push("g").await;
    s.worker.tick().await.unwrap();
    assert_eq!(rx.requests()[0].header("Authorization").as_deref(), Some("Basic dXNlcjpwYSRz"));
    let rec = &s.log.all()[0].record;
    assert!(!rec.url.contains("user") && !rec.url.contains("pa"));
    assert!(rec.request_headers.iter().all(|(k, _)| k != "Authorization"));
}

#[tokio::test]
async fn connection_refused_is_retryable() {
    let port = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    let s = setup(&format!("http://hooks.test:{port}/"), None, HttpsSender::new(None).unwrap(), StaticDns::new(&[&["127.0.0.1"]]), loopback_policy());
    s.push("g").await;
    assert_eq!(s.worker.tick().await.unwrap().count(JobOutcome::Retried), 1);
    assert!(s.log.all()[0].record.status.starts_with("failed to connect"));
    let _ = SendError::Timeout;
}
