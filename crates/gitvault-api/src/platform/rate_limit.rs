//! Primary (per-actor) REST rate limit.
//!
//! Ports the accounting in `app/api/app/rate_limit_dependency.rb`
//! (`ensure_request_is_within_rate_limit!` at ~480-540, the after filter at
//! ~322-347, `set_rate_limit!` at 61), the `core` family in
//! `app/api/rate_limit_configuration.rb` (`self.for`, `key`, `limit`), the
//! defaults in `lib/github/config/rate_limits.rb:7-8`, and the result/header
//! model in `lib/redis_rate_limiter/result.rb`. Redis is replaced by the
//! [`RateLimiter`] port; [`InMemoryRateLimiter`] is the in-process adapter.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use axum::extract::{ConnectInfo, Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::middleware::Next;
use axum::response::Response;

use super::clock::ruby_utc;
use super::request_id::RequestId;
use super::{headers, Actor, Platform};
use crate::response::ApiError;

/// `RateLimitDependency::LIMITING_TOS_MESSAGE`.
pub const LIMITING_TOS_MESSAGE: &str = "For more on scraping GitVault and how it may affect your rights, please review our Terms of Service (https://docs.gitvault.com/en/site-policy/gitvault-terms/gitvault-terms-of-service)";

/// `Api::ErrorHelper::RATE_LIMIT_REQUEST_ID_WITH_TIMESTAMP_MESSAGE`.
fn request_id_message(request_id: &str, now: u64) -> String {
    format!(
        " If you reach out to GitVault Support for help, please include the request ID {request_id} and timestamp {}.",
        ruby_utc(now)
    )
}

/// One family's rules (`Api::RateLimitConfiguration`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RateLimitFamily {
    pub name: String,
    pub unauthenticated_limit: u64,
    pub authenticated_limit: u64,
    /// Window length in seconds.
    pub duration: u64,
    /// `PRIVATE_FAMILIES` never emit `X-RateLimit-*` headers.
    pub private: bool,
}

impl RateLimitFamily {
    /// `DEFAULT_FAMILY` ("core"): 60 anonymous / 5000 authenticated per hour.
    pub fn core() -> Self {
        Self {
            name: "core".into(),
            unauthenticated_limit: 60,
            authenticated_limit: 5000,
            duration: 3600,
            private: false,
        }
    }

    /// `SEARCH_FAMILY`: 10 / 30 per minute.
    pub fn search() -> Self {
        Self {
            name: "search".into(),
            unauthenticated_limit: 10,
            authenticated_limit: 30,
            duration: 60,
            private: false,
        }
    }
}

/// Layer configuration.
#[derive(Clone, Debug)]
pub struct RateLimitConfig {
    pub enabled: bool,
    pub family: RateLimitFamily,
    /// Paths that are checked but never charged (`skipped_rate_limit_paths`).
    /// Legacy matches route patterns; this matches exact paths.
    pub skipped_paths: Vec<String>,
}

impl Default for RateLimitConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            family: RateLimitFamily::core(),
            skipped_paths: Vec::new(),
        }
    }
}

/// `RedisRateLimiter::Result`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RateLimitResult {
    pub tries: u64,
    /// `hard_max_tries` (limit + runway; runway is 0 outside GHEC).
    pub limit: u64,
    /// Unix seconds when the window resets.
    pub expires_at: u64,
    pub family: String,
}

impl RateLimitResult {
    /// `at_limit?`.
    pub fn at_limit(&self) -> bool {
        self.tries >= self.limit
    }

    pub fn remaining(&self) -> u64 {
        self.limit.saturating_sub(self.tries)
    }

    /// `Result#set_headers`.
    pub fn set_headers(&self, h: &mut HeaderMap) {
        let mut put = |k: &'static str, v: String| {
            if let Ok(v) = HeaderValue::from_str(&v) {
                h.insert(k, v);
            }
        };
        put(headers::RATELIMIT_LIMIT, self.limit.to_string());
        put(headers::RATELIMIT_REMAINING, self.remaining().to_string());
        put(headers::RATELIMIT_RESET, self.expires_at.to_string());
        put(
            headers::RATELIMIT_USED,
            self.tries.min(self.limit).to_string(),
        );
        put(headers::RATELIMIT_RESOURCE, self.family.clone());
    }
}

/// Fixed-window counter store (legacy: Redis).
pub trait RateLimiter: Send + Sync {
    /// Current state without charging (`throttler.check`).
    fn check(&self, family: &str, key: &str, limit: u64, window: u64, now: u64) -> RateLimitResult;
    /// Charge `amount` and return the new state (`throttler.rate!`).
    fn rate(
        &self,
        family: &str,
        key: &str,
        limit: u64,
        window: u64,
        now: u64,
        amount: u64,
    ) -> RateLimitResult;
}

/// In-process [`RateLimiter`]. Counters are per process, so several
/// instances do not share a budget.
#[derive(Default)]
pub struct InMemoryRateLimiter {
    windows: Mutex<HashMap<(String, String), (u64, u64)>>,
}

impl InMemoryRateLimiter {
    pub fn new() -> Self {
        Self::default()
    }

    fn with_window<R>(
        &self,
        family: &str,
        key: &str,
        window: u64,
        now: u64,
        f: impl FnOnce(&mut (u64, u64)) -> R,
    ) -> R {
        let mut map = self.windows.lock().expect("limiter lock");
        let entry = map
            .entry((family.to_owned(), key.to_owned()))
            .or_insert((0, now + window));
        if entry.1 <= now {
            *entry = (0, now + window);
        }
        f(entry)
    }
}

impl RateLimiter for InMemoryRateLimiter {
    fn check(&self, family: &str, key: &str, limit: u64, window: u64, now: u64) -> RateLimitResult {
        let (tries, expires_at) = self.with_window(family, key, window, now, |e| *e);
        RateLimitResult {
            tries,
            limit,
            expires_at,
            family: family.to_owned(),
        }
    }

    fn rate(
        &self,
        family: &str,
        key: &str,
        limit: u64,
        window: u64,
        now: u64,
        amount: u64,
    ) -> RateLimitResult {
        let (tries, expires_at) = self.with_window(family, key, window, now, |e| {
            e.0 += amount;
            *e
        });
        RateLimitResult {
            tries,
            limit,
            expires_at,
            family: family.to_owned(),
        }
    }
}

/// The "API rate limit exceeded" message (`rate_limit_dependency.rb:500-528`).
pub fn exceeded_message(
    key: &str,
    authenticated: bool,
    request_id: Option<&str>,
    now: u64,
) -> String {
    let (kind, id) = if key.starts_with("site") {
        let parts: Vec<&str> = key.split('-').collect();
        (
            "installation",
            if parts.len() == 3 {
                parts.last().copied()
            } else {
                None
            },
        )
    } else {
        let mut parts = key.split('-');
        (parts.next().unwrap_or(""), parts.next())
    };
    let mut m = match id {
        Some(id) => format!("API rate limit exceeded for {kind} ID {id}."),
        None => format!("API rate limit exceeded for {kind}."),
    };
    if !authenticated {
        m.push_str(
            " (But here's the good news: Authenticated requests get a higher rate limit. Check out the documentation for more details.)",
        );
    }
    if let Some(rid) = request_id.filter(|r| !r.is_empty()) {
        m.push_str(&request_id_message(rid, now));
    }
    m.push(' ');
    m.push_str(LIMITING_TOS_MESSAGE);
    m
}

/// Anonymous key: `X-Client-IP`, else the peer address (`anonymous_request_key`).
fn actor_for(req: &Request) -> Actor {
    if let Some(a) = req.extensions().get::<Actor>() {
        return a.clone();
    }
    let ip = req
        .headers()
        .get(headers::CLIENT_IP)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned)
        .or_else(|| {
            req.extensions()
                .get::<ConnectInfo<SocketAddr>>()
                .map(|c| c.0.ip().to_string())
        })
        .unwrap_or_else(|| "unknown".to_owned());
    Actor {
        rate_limit_key: ip,
        authenticated: false,
    }
}

/// Check before the handler (403 when at the limit), charge after it. A 304
/// or a skipped path is checked but not charged. Sets `X-RateLimit-*` on
/// every response of a public family.
pub async fn primary_rate_limit(
    State(p): State<Arc<Platform>>,
    req: Request,
    next: Next,
) -> Response {
    let cfg = &p.rate_limits;
    if !cfg.enabled {
        return next.run(req).await;
    }
    let fam = &cfg.family;
    let actor = actor_for(&req);
    let limit = if actor.authenticated {
        fam.authenticated_limit
    } else {
        fam.unauthenticated_limit
    };
    let key = actor.rate_limit_key.as_str();
    let skipped = cfg.skipped_paths.iter().any(|s| s == req.uri().path());
    let now = p.clock.now_unix();

    let initial = p.limiter.check(&fam.name, key, limit, fam.duration, now);
    if !skipped && initial.at_limit() {
        let rid = req.extensions().get::<RequestId>().map(|r| r.0.clone());
        let mut e = ApiError::new(
            403,
            exceeded_message(key, actor.authenticated, rid.as_deref(), now),
        );
        e.documentation_path = Some("/rest/overview/rate-limits-for-the-rest-api");
        let mut res = e.render(&p.config);
        if !fam.private {
            initial.set_headers(res.headers_mut());
        }
        return res;
    }

    let mut res = next.run(req).await;
    let now = p.clock.now_unix();
    let result = if skipped || res.status() == StatusCode::NOT_MODIFIED {
        p.limiter.check(&fam.name, key, limit, fam.duration, now)
    } else {
        p.limiter.rate(&fam.name, key, limit, fam.duration, now, 1)
    };
    if !fam.private {
        result.set_headers(res.headers_mut());
    }
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages() {
        let tail = format!(" {LIMITING_TOS_MESSAGE}");
        assert_eq!(
            exceeded_message("user-12", true, None, 0),
            format!("API rate limit exceeded for user ID 12.{tail}")
        );
        assert!(exceeded_message("1.2.3.4", false, None, 0)
            .starts_with("API rate limit exceeded for 1.2.3.4. (But here's the good news:"));
        assert!(exceeded_message("site-installation-9", true, Some("AB:CD"), 0).starts_with(
            "API rate limit exceeded for installation ID 9. If you reach out to GitVault Support for help, please include the request ID AB:CD and timestamp 1970-01-01 00:00:00 UTC."
        ));
    }

    #[test]
    fn window_resets() {
        let l = InMemoryRateLimiter::new();
        assert_eq!(l.rate("core", "k", 2, 10, 100, 1).tries, 1);
        assert!(l.rate("core", "k", 2, 10, 105, 1).at_limit());
        let r = l.check("core", "k", 2, 10, 110);
        assert_eq!((r.tries, r.expires_at), (0, 120));
    }
}
