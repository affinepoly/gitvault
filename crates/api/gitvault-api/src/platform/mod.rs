//! Cross-cutting API platform: behaviour every legacy REST endpoint gets from
//! `Api::App` before filters, `app/api/middleware/*` and `deliver`.
//!
//! Each concern is an axum middleware function (`axum::middleware::from_fn` /
//! `from_fn_with_state`). [`apply`] stacks them in the legacy order; use it in
//! `router()`:
//!
//! ```ignore
//! let platform = Arc::new(platform::Platform::new(cfg.clone(), versions, limiter));
//! platform::apply(Router::new().route(...).with_state(backend), platform)
//! ```

pub mod clock;
pub mod conditional;
pub mod cors;
pub mod media_type;
pub mod pagination;
pub mod rate_limit;
pub mod request_id;
pub mod versioning;

use std::sync::Arc;

use axum::middleware::{from_fn, from_fn_with_state};
use axum::Router;

use crate::ApiConfig;

pub use clock::{Clock, SystemClock};
pub use media_type::{AcceptedMediaTypes, MediaType};
pub use pagination::{LinkCollection, Paginator};
pub use rate_limit::{
    InMemoryRateLimiter, RateLimitConfig, RateLimitFamily, RateLimitResult, RateLimiter,
};
pub use request_id::RequestId;
pub use versioning::{ApiVersions, SelectedVersion, VersionDefinition};

/// Legacy header names (`app/api/middleware/cors.rb:17` exposes all of them).
pub mod headers {
    pub const MEDIA_TYPE: &str = "x-gitvault-media-type";
    pub const REQUEST_ID: &str = "x-gitvault-request-id";
    pub const RATELIMIT_LIMIT: &str = "x-ratelimit-limit";
    pub const RATELIMIT_REMAINING: &str = "x-ratelimit-remaining";
    pub const RATELIMIT_RESET: &str = "x-ratelimit-reset";
    pub const RATELIMIT_USED: &str = "x-ratelimit-used";
    pub const RATELIMIT_RESOURCE: &str = "x-ratelimit-resource";
    /// `Api::SelectedVersion::HTTP_HEADER_API_REQUESTED_VERSION`.
    pub const API_VERSION: &str = "x-gitvault-api-version";
    /// `Api::SelectedVersion::HTTP_HEADER_API_SELECTED_VERSION`.
    pub const API_VERSION_SELECTED: &str = "x-gitvault-api-version-selected";
    /// Used for anonymous rate-limit keys (`rate_limit_configuration.rb:758`).
    pub const CLIENT_IP: &str = "x-client-ip";
}

/// Who the request is for, as far as the platform cares. A future
/// authentication layer inserts this as a request extension; without it the
/// request is anonymous.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Actor {
    /// Legacy `RateLimitKey`, such as `user-123` or `installation-7`. The
    /// `type-id` shape drives the rate-limit message.
    pub rate_limit_key: String,
    pub authenticated: bool,
}

/// Shared state for the platform layers.
pub struct Platform {
    pub config: ApiConfig,
    pub versions: ApiVersions,
    pub rate_limits: RateLimitConfig,
    pub limiter: Arc<dyn RateLimiter>,
    pub clock: Arc<dyn Clock>,
}

impl Platform {
    /// Legacy defaults: the `core` family, 60/5000 per hour.
    pub fn new(config: ApiConfig, versions: ApiVersions, limiter: Arc<dyn RateLimiter>) -> Self {
        Self {
            config,
            versions,
            rate_limits: RateLimitConfig::default(),
            limiter,
            clock: Arc::new(SystemClock),
        }
    }
}

/// Wrap `router` in every platform layer, outermost first:
/// request id, content-type normalisation, CORS, conditional-header guard,
/// Accept negotiation (415), primary rate limit, API version, ETag/304.
///
/// Legacy order: `app/api/app.rb:171-174` (rack middleware) then the before
/// filter at `app/api/app.rb:248-252`, then `deliver` (caching helpers).
pub fn apply(router: Router, platform: Arc<Platform>) -> Router {
    apply_after_request_id(router, platform).layer(from_fn(request_id::request_id))
}

/// Every layer of [`apply`] except the request id, for stacks that put
/// another layer (authentication, in `crate::app`) between the request id and
/// the rest.
pub fn apply_after_request_id(router: Router, platform: Arc<Platform>) -> Router {
    // `.layer` wraps, so the last call is the outermost.
    router
        .layer(from_fn(conditional::etag))
        .layer(from_fn_with_state(
            platform.clone(),
            versioning::select_version,
        ))
        .layer(from_fn_with_state(
            platform.clone(),
            rate_limit::primary_rate_limit,
        ))
        .layer(from_fn_with_state(platform, media_type::negotiate))
        .layer(from_fn(conditional::reject_unsafe_conditionals))
        .layer(from_fn(cors::cors))
        .layer(from_fn(media_type::enforce_content_type))
}
