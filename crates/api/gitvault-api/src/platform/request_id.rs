//! `X-GitVault-Request-Id`. The legacy edge assigns it and the app reads
//! `HTTP_X_GITVAULT_REQUEST_ID` (`middleware/route_finder.rb:55`) and echoes
//! it (`service_proxy.rb:345`). Here an incoming id is kept, a missing one is
//! generated, and it is set on the response and as a [`RequestId`] extension.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use axum::extract::Request;
use axum::http::HeaderValue;
use axum::middleware::Next;
use axum::response::Response;

use super::headers;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RequestId(pub String);

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// `XXXX:XXXX:XXXXXX:XXXXXXX:XXXXXXXX`-style hex id, unique per process.
fn generate() -> String {
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let t = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let pid = u64::from(std::process::id());
    format!(
        "{:04X}:{:04X}:{:06X}:{:07X}:{:08X}",
        pid & 0xFFFF,
        (t >> 16) & 0xFFFF,
        n & 0xFF_FFFF,
        (t >> 32) & 0xFFF_FFFF,
        t & 0xFFFF_FFFF
    )
}

pub async fn request_id(mut req: Request, next: Next) -> Response {
    let id = req
        .headers()
        .get(headers::REQUEST_ID)
        .and_then(|v| v.to_str().ok())
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(generate);
    let value = HeaderValue::from_str(&id).ok();
    req.extensions_mut().insert(RequestId(id));
    let mut res = next.run(req).await;
    if let Some(v) = value {
        res.headers_mut().insert(headers::REQUEST_ID, v);
    }
    res
}
