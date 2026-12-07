//! Sending one delivery.
//!
//! Legacy Ruby hands deliveries to Hookshot (`hook/delivery_system.rb:141-330`)
//! and reads results back (`hookshot/delivery.rb`). Timeouts, redirect
//! handling and response truncation live in Hookshot (Go) and are not in the
//! legacy source; the values in [`DeliveryPolicy::default`] are rewrite
//! decisions that match the public contract (a hook must answer within 10
//! seconds; redirects are not followed). Legacy Ruby has no automatic
//! disabling of failing hooks: hooks are only disabled by their owners or by
//! staff (`hook.rb:318`, `toggle_active_status_from_stafftools`), so none is
//! implemented here.

use std::future::Future;
use std::net::IpAddr;
use std::time::{Duration, Instant};

use crate::hook::Hook;
use crate::payload::{self, Envelope, SignedRequest};
use crate::url_rules;

/// What the sender adapter must do. It must connect only to `addrs` (already
/// SSRF-checked, which also defeats DNS rebinding), never follow redirects,
/// stop reading the response after `max_response_body` bytes, and give up
/// after `timeout`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HttpRequest {
    pub url: String,
    pub addrs: Vec<IpAddr>,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    pub timeout: Duration,
    pub verify_tls: bool,
    pub max_response_body: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HttpResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SendError {
    Timeout,
    Connect(String),
    Tls(String),
}

/// HTTP port. No implementation in this crate talks to the network.
pub trait HttpSender {
    fn send<'a>(&'a self, req: &'a HttpRequest) -> impl Future<Output = Result<HttpResponse, SendError>> + Send + 'a;
}

/// DNS port.
pub trait Resolver {
    fn resolve<'a>(&'a self, host: &'a str, port: u16) -> impl Future<Output = Result<Vec<IpAddr>, String>> + Send + 'a;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeliveryPolicy {
    pub timeout: Duration,
    pub max_response_body: usize,
    pub payload_size_limit: usize,
    /// `GitVault.allow_webhook_loopback_addresses?`.
    pub allow_loopback: bool,
    /// Version suffix for `User-Agent: GitVault-Hookshot/<v>`.
    pub agent_version: String,
}

impl Default for DeliveryPolicy {
    fn default() -> Self {
        Self {
            timeout: Duration::from_secs(10),
            max_response_body: 1024 * 1024,
            payload_size_limit: payload::PAYLOAD_SIZE_LIMIT,
            allow_loopback: false,
            agent_version: "gitvault-rs".into(),
        }
    }
}

/// `Hookshot::Delivery.status_code_to_label` (`hookshot/delivery.rb:21`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusLabel {
    Unused,
    Active,
    Missing,
    Misconfigured,
    HookshotError,
    ConnectionError,
    ExternalServiceOffline,
    Timeout,
}

pub fn status_code_to_label(code: u16) -> Option<StatusLabel> {
    use StatusLabel::*;
    Some(match code {
        0 => Unused,
        200..=299 => Active,
        404 | 410 => Missing,
        422 => Misconfigured,
        500 => HookshotError,
        502 => ConnectionError,
        503 => ExternalServiceOffline,
        504 => Timeout,
        _ => return None,
    })
}

/// `Hookshot::Delivery.status_class` (`hookshot/delivery.rb:34`).
pub fn status_class(label: Option<StatusLabel>) -> &'static str {
    match label {
        Some(StatusLabel::Active) => "success",
        Some(StatusLabel::Unused) => "pending",
        _ => "failure",
    }
}

/// A recorded delivery, the fields of `Hookshot::Delivery` (`hookshot/delivery.rb:53-124`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeliveryRecord {
    pub guid: String,
    pub hook_id: u64,
    pub event: String,
    pub action: Option<String>,
    pub redelivery: bool,
    /// Redacted URL (`safe_hook_url`, `delivery_system.rb:1560`).
    pub url: String,
    /// HTTP status, or 0 when no response was received.
    pub status_code: u16,
    /// `"OK"` or an error message (`hook_response`).
    pub status: String,
    pub request_headers: Vec<(String, String)>,
    pub request_body: Vec<u8>,
    pub response_headers: Vec<(String, String)>,
    pub response_body: Vec<u8>,
    pub response_truncated: bool,
    pub duration: Duration,
}

impl DeliveryRecord {
    pub fn succeeded(&self) -> bool {
        (200..300).contains(&self.status_code)
    }
}

/// `Hook::DeliverySystem.safe_hook_url` (`delivery_system.rb:1560`): drop
/// userinfo and query.
pub fn safe_hook_url(raw: &str) -> String {
    match url::Url::parse(raw) {
        Ok(mut u) => {
            let _ = u.set_username("");
            let _ = u.set_password(None);
            u.set_query(None);
            u.to_string()
        }
        Err(_) => String::new(),
    }
}

/// Resolves and SSRF-checks the hook URL. Returns the allowed addresses.
pub async fn resolve_target<R: Resolver>(raw_url: &str, resolver: &R, allow_loopback: bool) -> Result<Vec<IpAddr>, String> {
    Target::resolve(raw_url, resolver, allow_loopback).await.map_err(|e| e.message)
}

/// Why a hook URL cannot be delivered to right now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TargetError {
    /// What is recorded as the delivery status.
    pub message: String,
    /// Whether a later attempt may succeed (a DNS failure), as opposed to a
    /// refused URL or address.
    pub retryable: bool,
}

/// Delivery targets: resolution and the SSRF check.
pub struct Target;

impl Target {
    /// Resolves the hook URL's host once and checks every address.
    ///
    /// # Parameters:
    /// - `raw_url`: the hook URL.
    /// - `resolver`: DNS.
    /// - `allow_loopback`: whether loopback addresses are allowed.
    ///
    /// # Returns
    /// The checked addresses; the sender connects only to these, so a
    /// second (rebinding) resolution never happens.
    ///
    /// # Errors
    /// A [`TargetError`] for an invalid URL, a blocked host or address
    /// (any blocked address refuses the delivery), or a DNS failure.
    pub async fn resolve<R: Resolver>(raw_url: &str, resolver: &R, allow_loopback: bool) -> Result<Vec<IpAddr>, TargetError> {
        let refused = |message: String| TargetError { message, retryable: false };
        let u = url::Url::parse(raw_url).map_err(|e| refused(format!("invalid url: {e}")))?;
        if !matches!(u.scheme(), "http" | "https") {
            return Err(refused(format!("unsupported scheme {}", u.scheme())));
        }
        let port = u.port_or_known_default().unwrap_or(80);
        let addrs = match u.host() {
            Some(url::Host::Ipv4(ip)) => vec![IpAddr::V4(ip)],
            Some(url::Host::Ipv6(ip)) => vec![IpAddr::V6(ip)],
            Some(url::Host::Domain(d)) => {
                if !allow_loopback && url_rules::is_loopback_host(d) {
                    return Err(refused(format!("blocked host {d}")));
                }
                resolver.resolve(d, port).await.map_err(|message| TargetError { message, retryable: true })?
            }
            None => return Err(refused("missing host".into())),
        };
        if addrs.is_empty() {
            return Err(TargetError { message: "host did not resolve".into(), retryable: true });
        }
        for a in &addrs {
            url_rules::check_resolved_addr(*a, allow_loopback).map_err(|b| refused(format!("blocked address {}", b.0)))?;
        }
        Ok(addrs)
    }
}

/// Delivers one envelope to one hook and returns the record. Never panics on
/// network failure; failures are recorded.
pub async fn deliver<S: HttpSender, R: Resolver>(
    hook: &Hook,
    envelope: &Envelope,
    redelivery: bool,
    sender: &S,
    resolver: &R,
    policy: &DeliveryPolicy,
) -> DeliveryRecord {
    attempt(hook, envelope, redelivery, sender, resolver, policy).await.record
}

/// One delivery attempt and whether it is worth retrying.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attempt {
    /// What is recorded in the delivery log.
    pub record: DeliveryRecord,
    /// `true` for failures a later attempt may fix: no connection, a
    /// timeout, a TLS failure, a DNS failure, or status 408, 429 or 5xx.
    /// Refused URLs and addresses, oversized payloads, redirects and other
    /// statuses are final.
    pub retryable: bool,
}

/// Delivers one envelope to one hook, like [`deliver`], and classifies the
/// outcome for retries.
///
/// # Parameters:
/// - `hook`: the hook, with its current config.
/// - `envelope`: what to send.
/// - `redelivery`: flag the record as a redelivery.
/// - `sender`: the HTTP port.
/// - `resolver`: the DNS port.
/// - `policy`: timeouts and limits.
///
/// # Returns
/// The attempt.
pub async fn attempt<S: HttpSender, R: Resolver>(
    hook: &Hook,
    envelope: &Envelope,
    redelivery: bool,
    sender: &S,
    resolver: &R,
    policy: &DeliveryPolicy,
) -> Attempt {
    let signed = payload::build_request(hook, envelope, &policy.agent_version);
    deliver_signed(hook, envelope, signed, redelivery, sender, resolver, policy).await
}

async fn deliver_signed<S: HttpSender, R: Resolver>(
    hook: &Hook,
    envelope: &Envelope,
    signed: SignedRequest,
    redelivery: bool,
    sender: &S,
    resolver: &R,
    policy: &DeliveryPolicy,
) -> Attempt {
    let mut record = DeliveryRecord {
        guid: envelope.guid.clone(),
        hook_id: hook.id.unwrap_or(0),
        event: envelope.event.clone(),
        action: envelope.action.clone(),
        redelivery,
        url: safe_hook_url(&signed.url),
        status_code: 0,
        status: String::new(),
        request_headers: signed.headers.clone(),
        request_body: signed.body.clone(),
        response_headers: Vec::new(),
        response_body: Vec::new(),
        response_truncated: false,
        duration: Duration::ZERO,
    };
    if signed.body.len() > policy.payload_size_limit {
        // `delivery_system.rb:1251`.
        record.status = format!(
            "Payload size of {} exceeds limit: {}, will not be delivered to Hookshot.",
            signed.body.len(),
            policy.payload_size_limit
        );
        return Attempt { record, retryable: false };
    }
    let addrs = match Target::resolve(&signed.url, resolver, policy.allow_loopback).await {
        Ok(a) => a,
        Err(e) => {
            record.status = e.message;
            return Attempt { record, retryable: e.retryable };
        }
    };
    let req = HttpRequest {
        url: signed.url,
        addrs,
        headers: signed.headers,
        body: signed.body,
        timeout: policy.timeout,
        verify_tls: !hook.insecure_ssl(),
        max_response_body: policy.max_response_body,
    };
    let start = Instant::now();
    let result = sender.send(&req).await;
    record.duration = start.elapsed();
    let retryable = match &result {
        Ok(resp) => matches!(resp.status, 408 | 429 | 500..=599),
        Err(_) => true,
    };
    match result {
        Ok(mut resp) => {
            if resp.body.len() > policy.max_response_body {
                resp.body.truncate(policy.max_response_body);
                record.response_truncated = true;
            }
            record.status_code = resp.status;
            record.status = if (200..300).contains(&resp.status) {
                "OK".into()
            } else if (300..400).contains(&resp.status) {
                // Redirects are recorded, never followed.
                format!("Redirect not followed ({})", resp.status)
            } else {
                format!("Invalid HTTP Response: {}", resp.status)
            };
            record.response_headers = resp.headers;
            record.response_body = resp.body;
        }
        Err(SendError::Timeout) => record.status = "timed out".into(),
        Err(SendError::Connect(e)) => record.status = format!("failed to connect: {e}"),
        Err(SendError::Tls(e)) => record.status = format!("tls error: {e}"),
    }
    Attempt { record, retryable }
}

/// Redelivers a past delivery (`Hook::DeliverySystem.redeliver`,
/// `delivery_system.rb:110`): same GUID and payload, sent with the hook's
/// current config (URL, secret, content type), flagged as a redelivery.
pub async fn redeliver<S: HttpSender, R: Resolver>(
    hook: &Hook,
    past: &Envelope,
    sender: &S,
    resolver: &R,
    policy: &DeliveryPolicy,
) -> DeliveryRecord {
    deliver(hook, past, true, sender, resolver, policy).await
}

#[cfg(test)]
pub(crate) mod testing {
    use super::*;
    use std::sync::Mutex;

    #[derive(Default)]
    pub struct FakeSender {
        pub sent: Mutex<Vec<HttpRequest>>,
        pub response: Mutex<Option<Result<HttpResponse, SendError>>>,
    }

    impl HttpSender for FakeSender {
        fn send<'a>(&'a self, req: &'a HttpRequest) -> impl Future<Output = Result<HttpResponse, SendError>> + Send + 'a {
            self.sent.lock().unwrap().push(req.clone());
            let r = self.response.lock().unwrap().clone().unwrap_or(Ok(HttpResponse {
                status: 200,
                headers: vec![],
                body: b"ok".to_vec(),
            }));
            async move { r }
        }
    }

    pub struct FakeResolver(pub Vec<IpAddr>);

    impl Resolver for FakeResolver {
        fn resolve<'a>(&'a self, _host: &'a str, _port: u16) -> impl Future<Output = Result<Vec<IpAddr>, String>> + Send + 'a {
            let a = self.0.clone();
            async move { Ok(a) }
        }
    }

    pub fn public() -> FakeResolver {
        FakeResolver(vec!["93.184.216.34".parse().unwrap()])
    }
}

#[cfg(test)]
mod tests {
    use super::testing::*;
    use super::*;
    use crate::events::TargetKind;
    use crate::hook::HookTarget;
    use serde_json::json;

    fn hook(url: &str) -> Hook {
        let mut h = Hook::new_web(HookTarget { kind: TargetKind::Repository, id: 1 }, url, &["push"]);
        h.id = Some(5);
        h
    }
    fn env() -> Envelope {
        Envelope { event: "push".into(), action: None, guid: "guid-1".into(), payload: json!({"x": 1}) }
    }

    #[tokio::test]
    async fn successful_delivery() {
        let s = FakeSender::default();
        let r = deliver(&hook("https://u:p@example.com/h?token=1"), &env(), false, &s, &public(), &DeliveryPolicy::default()).await;
        assert!(r.succeeded());
        assert_eq!(r.status, "OK");
        assert_eq!(r.url, "https://example.com/h");
        let sent = s.sent.lock().unwrap();
        assert_eq!(sent[0].timeout, Duration::from_secs(10));
        assert!(sent[0].verify_tls);
        assert_eq!(sent[0].url, "https://u:p@example.com/h?token=1");
    }

    #[tokio::test]
    async fn ssrf_blocked_before_sending() {
        let s = FakeSender::default();
        let p = DeliveryPolicy::default();
        for (url, res) in [
            ("http://internal.example/", FakeResolver(vec!["10.0.0.5".parse().unwrap()])),
            ("http://169.254.169.254/latest", public()),
            ("http://[::1]:8080/", public()),
            ("http://localhost/", public()),
            ("http://rebind.example/", FakeResolver(vec!["8.8.8.8".parse().unwrap(), "127.0.0.1".parse().unwrap()])),
        ] {
            let r = deliver(&hook(url), &env(), false, &s, &res, &p).await;
            assert_eq!(r.status_code, 0, "{url}");
            assert!(r.status.starts_with("blocked"), "{url}: {}", r.status);
        }
        assert!(s.sent.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn redirects_timeouts_and_truncation() {
        let s = FakeSender::default();
        let p = DeliveryPolicy { max_response_body: 4, ..DeliveryPolicy::default() };
        *s.response.lock().unwrap() =
            Some(Ok(HttpResponse { status: 301, headers: vec![("Location".into(), "http://10.0.0.1".into())], body: b"moved away".to_vec() }));
        let r = deliver(&hook("https://example.com"), &env(), false, &s, &public(), &p).await;
        assert_eq!(r.status_code, 301);
        assert!(!r.succeeded());
        assert_eq!(r.response_body, b"move");
        assert!(r.response_truncated);
        assert_eq!(s.sent.lock().unwrap().len(), 1, "redirect not followed");

        *s.response.lock().unwrap() = Some(Err(SendError::Timeout));
        let r = deliver(&hook("https://example.com"), &env(), false, &s, &public(), &p).await;
        assert_eq!((r.status_code, r.status.as_str()), (0, "timed out"));
    }

    #[tokio::test]
    async fn payload_too_large_and_insecure_ssl() {
        let s = FakeSender::default();
        let p = DeliveryPolicy { payload_size_limit: 3, ..DeliveryPolicy::default() };
        let r = deliver(&hook("https://example.com"), &env(), false, &s, &public(), &p).await;
        assert!(r.status.starts_with("Payload size of"));
        let mut h = hook("https://example.com");
        h.set_config_bool("insecure_ssl", true);
        deliver(&h, &env(), false, &s, &public(), &DeliveryPolicy::default()).await;
        assert!(!s.sent.lock().unwrap()[0].verify_tls);
    }

    #[tokio::test]
    async fn redelivery_keeps_guid_and_resigns_with_current_secret() {
        let s = FakeSender::default();
        let mut h = hook("https://example.com");
        h.set_config("secret", "new");
        let r = redeliver(&h, &env(), &s, &public(), &DeliveryPolicy::default()).await;
        assert!(r.redelivery);
        assert_eq!(r.guid, "guid-1");
        let sent = s.sent.lock().unwrap();
        let sig = sent[0].headers.iter().find(|(k, _)| k == "X-Hub-Signature-256").unwrap();
        assert!(crate::signature::verify_sha256(b"new", &sent[0].body, &sig.1));
    }

    #[test]
    fn labels() {
        assert_eq!(status_code_to_label(204), Some(StatusLabel::Active));
        assert_eq!(status_code_to_label(410), Some(StatusLabel::Missing));
        assert_eq!(status_code_to_label(504), Some(StatusLabel::Timeout));
        assert_eq!(status_code_to_label(418), None);
        assert_eq!(status_class(status_code_to_label(0)), "pending");
        assert_eq!(status_class(None), "failure");
    }
}
