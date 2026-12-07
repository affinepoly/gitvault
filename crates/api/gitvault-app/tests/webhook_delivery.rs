//! Webhook delivery through the assembled application: a hook created over
//! the API is pinged, the in-process delivery worker sends the ping to a
//! local receiver that checks the signature like a real receiver, the
//! delivery shows in the delivery log, and redelivery only works for a
//! delivery of the hook in the URL, by a caller who may manage the hook.

mod common;

use std::sync::{Arc, Mutex};

use axum::http::StatusCode;
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use common::*;
use gitvault_app::mount::repo::webhooks::DeliverySettings;
use gitvault_jobs::Shutdown;
use gitvault_repos::model::Account;
use gitvault_webhooks::signature::Signer;

const SECRET: &str = "receiver-test-secret";

/// One request the receiver got.
#[derive(Clone, Debug)]
struct Received {
    path: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Received {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
}

/// A plain HTTP/1.1 receiver on loopback that answers `200 ok`.
struct Receiver {
    port: u16,
    got: Arc<Mutex<Vec<Received>>>,
}

impl Receiver {
    async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let got = Arc::new(Mutex::new(Vec::new()));
        let sink = got.clone();
        tokio::spawn(async move {
            loop {
                let Ok((mut s, _)) = listener.accept().await else { return };
                let sink = sink.clone();
                tokio::spawn(async move {
                    let mut buf = Vec::new();
                    let mut chunk = [0u8; 4096];
                    let head_end = loop {
                        let n = s.read(&mut chunk).await.unwrap_or(0);
                        if n == 0 {
                            return;
                        }
                        buf.extend_from_slice(&chunk[..n]);
                        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            break i + 4;
                        }
                    };
                    let head = String::from_utf8_lossy(&buf[..head_end]).into_owned();
                    let mut lines = head.split("\r\n");
                    let path = lines.next().unwrap_or("").split(' ').nth(1).unwrap_or("").to_owned();
                    let headers: Vec<(String, String)> = lines
                        .filter_map(|l| l.split_once(':'))
                        .map(|(k, v)| (k.trim().to_owned(), v.trim().to_owned()))
                        .collect();
                    let len: usize = headers
                        .iter()
                        .find(|(k, _)| k.eq_ignore_ascii_case("content-length"))
                        .and_then(|(_, v)| v.parse().ok())
                        .unwrap_or(0);
                    while buf.len() < head_end + len {
                        let n = s.read(&mut chunk).await.unwrap_or(0);
                        if n == 0 {
                            break;
                        }
                        buf.extend_from_slice(&chunk[..n]);
                    }
                    let body = buf[head_end..].to_vec();
                    sink.lock().unwrap().push(Received { path, headers, body });
                    let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok").await;
                });
            }
        });
        Self { port, got }
    }

    fn received(&self) -> Vec<Received> {
        self.got.lock().unwrap().clone()
    }
}

fn delivering_world() -> World {
    world_prepared(|full| {
        full.with_delivery(DeliverySettings { in_process: true, allow_loopback: true, ..DeliverySettings::default() })
    })
}

async fn create_hook(w: &World, port: u16, path: &str) -> Value {
    let r = w
        .send(
            "POST",
            "/repos/octo/hello/hooks",
            Some(json!({"config": {"url": format!("http://127.0.0.1:{port}{path}"), "content_type": "json", "secret": SECRET}})),
        )
        .await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
    r.body
}

async fn drain(w: &World) {
    let worker = w.full.delivery_worker("test-worker").unwrap();
    worker.drain(&Shutdown::new()).await.unwrap();
}

#[tokio::test]
async fn ping_on_create_is_delivered_signed_and_logged() {
    let w = delivering_world();
    let rx = Receiver::start().await;
    let hook = create_hook(&w, rx.port, "/ping").await;
    let id = hook["id"].as_u64().unwrap();
    drain(&w).await;

    let got = rx.received();
    assert_eq!(got.len(), 1, "{got:?}");
    let ping = &got[0];
    assert_eq!(ping.path, "/ping");
    assert_eq!(ping.header("X-GitHub-Event").or(ping.header("X-GitVault-Event")), Some("ping"));
    // What a receiver does: recompute the HMAC over the raw body.
    let sig = ping.header("X-Hub-Signature-256").expect("signed");
    assert!(Signer::verify_sha256(SECRET.as_bytes(), &ping.body, sig));
    assert!(!Signer::verify_sha256(b"wrong", &ping.body, sig));
    let payload: Value = serde_json::from_slice(&ping.body).unwrap();
    assert_eq!(payload["hook_id"], id);
    assert_eq!(payload["repository"]["full_name"], "octo/hello");
    assert!(payload["zen"].is_string());
    // The secret is never in the payload.
    assert!(!String::from_utf8_lossy(&ping.body).contains(SECRET));

    let r = w.send("GET", &format!("/repos/octo/hello/hooks/{id}/deliveries"), None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    let list = r.body.as_array().unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0]["event"], "ping");
    assert_eq!(list[0]["status_code"], 200);
    assert_eq!(list[0]["redelivery"], false);
}

#[tokio::test]
async fn redelivery_is_checked_against_the_hook_and_the_caller() {
    let w = delivering_world();
    let rx = Receiver::start().await;
    let a = create_hook(&w, rx.port, "/a").await["id"].as_u64().unwrap();
    let b = create_hook(&w, rx.port, "/b").await["id"].as_u64().unwrap();
    drain(&w).await;
    assert_eq!(rx.received().len(), 2);

    let r = w.send("GET", &format!("/repos/octo/hello/hooks/{a}/deliveries"), None).await;
    let delivery = r.body[0]["id"].as_u64().unwrap();
    let guid = r.body[0]["guid"].as_str().unwrap().to_owned();

    // A delivery of hook `a` through hook `b`'s URL is not found.
    let r = w.send("POST", &format!("/repos/octo/hello/hooks/{b}/deliveries/{delivery}/attempts"), None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND, "{}", r.raw);

    // A user who cannot manage the repository's hooks cannot redeliver.
    w.full.core.accounts.insert(Account::user(7, "mallory"));
    let token = classic_token(&w, 70, 7, &["repo", "admin:repo_hook"]);
    let r = w
        .send_as("POST", &format!("/repos/octo/hello/hooks/{a}/deliveries/{delivery}/attempts"), Some(&token), None)
        .await;
    assert!(matches!(r.status, StatusCode::NOT_FOUND | StatusCode::FORBIDDEN), "{} {}", r.status, r.raw);
    let r = w
        .send_as("POST", &format!("/repos/octo/hello/hooks/{a}/deliveries/{delivery}/attempts"), None, None)
        .await;
    assert!(r.status.is_client_error(), "{}", r.status);
    drain(&w).await;
    assert_eq!(rx.received().len(), 2, "nothing was redelivered");

    // The admin redelivers: same guid, to hook `a` only, marked redelivery.
    let r = w.send("POST", &format!("/repos/octo/hello/hooks/{a}/deliveries/{delivery}/attempts"), None).await;
    assert_eq!(r.status, StatusCode::ACCEPTED, "{}", r.raw);
    drain(&w).await;
    let got = rx.received();
    assert_eq!(got.len(), 3);
    assert_eq!(got[2].path, "/a");
    assert_eq!(got[2].header("X-GitHub-Delivery").or(got[2].header("X-GitVault-Delivery")), Some(guid.as_str()));
    let r = w.send("GET", &format!("/repos/octo/hello/hooks/{a}/deliveries"), None).await;
    let list = r.body.as_array().unwrap();
    assert_eq!(list.len(), 2);
    assert!(list.iter().any(|d| d["redelivery"] == true && d["guid"] == guid.as_str()));
}

/// A hook saved while its name pointed somewhere allowed, whose address is
/// loopback when it is delivered (DNS rebinding), is refused at delivery.
#[tokio::test]
async fn loopback_targets_are_refused_at_delivery() {
    let w = world_prepared(|full| {
        let mut full = full.with_delivery(DeliverySettings { in_process: true, ..DeliverySettings::default() });
        full.repo.webhooks.settings.url_policy.allow_loopback = true;
        full
    });
    let rx = Receiver::start().await;
    let id = create_hook(&w, rx.port, "/x").await["id"].as_u64().unwrap();
    drain(&w).await;
    assert!(rx.received().is_empty(), "a loopback target was contacted");
    let r = w.send("GET", &format!("/repos/octo/hello/hooks/{id}/deliveries"), None).await;
    let list = r.body.as_array().unwrap();
    assert_eq!(list.len(), 1, "{}", r.raw);
    assert_ne!(list[0]["status_code"], 200);
}
