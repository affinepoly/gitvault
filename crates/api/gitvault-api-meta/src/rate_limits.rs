//! `GET /rate_limit`: the status of every public rate-limit family
//! (`app/api/rate_limit_status.rb`, `app/api/rate_limit_configuration.rb`
//! `PUBLIC_FAMILIES` (:152) and `self.for` (:201-520), the defaults of
//! `lib/github/config/rate_limits.rb`).

use std::net::SocketAddr;

use axum::extract::ConnectInfo;
use axum::http::request::Parts;

use gitvault_api::platform::{headers, Actor, Platform, RateLimitFamily};

use crate::json::Obj;

fn fam(name: &str, unauthenticated_limit: u64, authenticated_limit: u64, duration: u64) -> RateLimitFamily {
    RateLimitFamily { name: name.into(), unauthenticated_limit, authenticated_limit, duration, private: false }
}

/// `PUBLIC_FAMILIES` in order, with their default limits. `checks` is left
/// out (`actions_checks_api_rate_limit_enforce` defaults off,
/// `rate_limit_status.rb:27-29`); `copilot_usage_records` is out of scope.
/// `core` comes from the platform configuration so both agree.
pub fn public_families(core: &RateLimitFamily) -> Vec<RateLimitFamily> {
    vec![
        core.clone(),
        RateLimitFamily::search(),
        fam("graphql", 0, 5_000, 3600),
        fam("integration_manifest", 5_000, 5_000, 3600),
        fam("source_import", 5, 100, 60),
        fam("code_scanning_autofix", 0, 10, 60),
        fam("actions_runner_registration", 60, 10_000, 3600),
        fam("scim", 60, 15_000, 3600),
        fam("dependency_snapshots", 60, 100, 60),
        fam("dependency_sbom", 60, 100, 60),
        fam("audit_log", 0, 1_750, 3600),
        fam("audit_log_streaming", 0, 15, 3600),
        fam("code_search", 0, 10, 60),
        fam("enterprise_token_inventory", 60, 1_750, 3600),
    ]
}

/// The caller's rate-limit identity, as the platform layer computes it:
/// the [`Actor`] extension, else `X-Client-IP`, else the peer address.
pub fn actor(parts: &Parts) -> Actor {
    if let Some(a) = parts.extensions.get::<Actor>() {
        return a.clone();
    }
    let ip = parts
        .headers
        .get(headers::CLIENT_IP)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned)
        .or_else(|| parts.extensions.get::<ConnectInfo<SocketAddr>>().map(|c| c.0.ip().to_string()))
        .unwrap_or_else(|| "unknown".to_owned());
    Actor { rate_limit_key: ip, authenticated: false }
}

/// `rate_limit_statuses_hash`: `resources` per family, then `rate` (the
/// core family) unless `remove_rate_limit_rate` is active. Only checks the
/// counters; nothing is charged.
pub fn statuses(p: &Platform, actor: &Actor, include_rate: bool) -> Obj {
    let core = if p.rate_limits.family.name == "core" { p.rate_limits.family.clone() } else { RateLimitFamily::core() };
    let now = p.clock.now_unix();
    let mut resources = Obj::new();
    let mut core_hash = None;
    for f in public_families(&core) {
        let limit = if actor.authenticated { f.authenticated_limit } else { f.unauthenticated_limit };
        let r = p.limiter.check(&f.name, &actor.rate_limit_key, limit, f.duration, now);
        let hash = Obj::new()
            .set("limit", &r.limit)
            .set("used", &r.tries.min(r.limit))
            .set("remaining", &r.remaining())
            .set("reset", &r.expires_at);
        if f.name == "core" {
            core_hash = Some(serde_json::to_string(&hash).expect("json"));
        }
        resources.push(f.name.clone(), &hash);
    }
    let mut out = Obj::new().set("resources", &resources);
    if include_rate {
        let raw = core_hash.and_then(|s| serde_json::value::RawValue::from_string(s).ok());
        out.push("rate", &raw);
    }
    out
}
