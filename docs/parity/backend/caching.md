# Caching (memcached, Redis, HTTP ETags)

Scope: server-side caches (memcached/Redis key-value caches, write-through denormalised columns) and HTTP caching (ETag, Last-Modified, Cache-Control, 304). Redis used purely as a rate-limit store is in rate-limiting.md; feature flag caches are summarised in feature-flags.md.

## 1. Legacy

### 1.1 Key-value cache (`GitVault.cache`)

- Client: `GitVault.cache` defined in `lib/github/config/cache_store.rb` (`cache`, `lazy_cache` via `LazyMemcache::PassThrough`, `cache_partitions`, `regional_caches`, `set_up_rails_cache_store`); the default client is built per partition by `GitVault::Cache::ClientBuilder.clients_by_partition` (`lib/github/cache/client_builder.rb:28`).
- Implementation: `lib/github/cache/` (30 entries): Dalli memcached client and codec, `partition.rb`, `failover.rb`, `local.rb` (in-process layer), `long_ttl.rb`, `zip.rb`, `disable_write.rb`, `skip.rb`, `timid.rb`, `fake*.rb` for tests, `redis_client.rb` and `dual_client.rb`. `DualClient` routes between Redis and memcached "based on a feature flag check performed once per request" for a memcached-to-Redis migration in Proxima (`lib/github/cache/dual_client.rb` header).
- Servers: `config/memcached_servers.yml` (dev: `localhost`), `config/memcached_partitioned.yml` (namespace `gitvault`, default TTL 0, 0.1 s timeouts, auto-eject, failure limits from `GITVAULT_MEMCACHED_*` env), `config/redis_rails_cache.yml` (Redis for the M2R migration; endpoint from `ENTERPRISE_REDIS_*` env), memcached proxy configuration in `config/moda/configuration/production/memcached-proxy.yml`, `cache-proxy` sidecar in `Procfile`.
- Usage: `GitVault.cache.fetch` 115, `.get` 62, `.set` 57, `.delete` 20, `.add` 13, `.get_multi` 9, `.incr` 1 call sites, in 162 non-test files (top areas: `lib/github` 28 files, `app/controllers` 13, `packages/repositories` 8, `packages/security_products` 7, `app/platform` 7, `app/jobs` 7). `Rails.cache` is nearly unused (3 call sites).
- REST API examples: user repository id list (`app/api/repositories.rb:121`, `USER_REPOS_TTL`), employee id list (`app/api/serializer/user_dependency.rb:704`), global feature flags (`app/api/internal/global_flags.rb:31`), package count invalidation (`app/api/internal/twirp/registrymetadata/core/v1/repo_api_handler.rb:24`).
- Invalidation broadcast: `lib/github/cache_invalidation_event_publisher.rb` emits `CacheInvalidationEvent` Hydro events to region-local clusters.
- Locks on the cache: `lib/github/cache_lock.rb` ("legacy atomic locking ... avoid in new code"), 6 non-test references.
- Feature flag cache: `lib/feature_flag/cache/` (memcached, LZ4/MsgPack), `org_cache.rb`, `team_cache.rb`.

### 1.2 Redis (non-cache roles)

13 Redis config files in `config/`: `redis_rate_limiter.yml`, `redis_concurrent_request_limiter.yml`, `monolith_redis_rate_limiter.yml` (rate limiting), `redis_job_coord.yml`, `redis_search_index_job_coord.yml`, `redis_active_job_payload_pointers.yml` (job coordination and out-of-band payloads), `redis_global_cache.yml`, `redis_rails_cache.yml` (caches), `redis_repos.yml`, `redis_authnd.yml`, `redis_blackbird.yml`, `redis_copilot.yml`, `redis2.yml`, plus `redis-down.yml`. `TimerDaemon` also synchronises through Redis (`lib/timer_daemon.rb`), and `ApplicationJob` locking uses Redis (`ActiveJob::LockingJob`).

### 1.3 Write-through / denormalised caches in MySQL

Examples: `integration_installations.permissions_cache` and `repository_selection_cache` (ported, see 2.3); `business_update_write_through_cache_job.rb` in `app/jobs`. Many models keep counter or summary columns refreshed by jobs (likely; not inventoried).

### 1.4 HTTP caching (REST API)

- `Api::App::CachingHelpers` (`app/api/app/caching_helpers.rb`): `set_caching_headers!` (`:30`) and `CacheHeaderSetter#apply` (`:63-90`): default `max_age` 60, `Cache-Control: public|private, max-age, s-maxage` (`:200`), `Vary: Accept` plus `Authorization, Cookie, X-GitVault-OTP` when authenticated, ETag = SHA-256 of the Vary header values joined with the body or a supplied fingerprint (`etag_with`, `:152-156`), weak-to-strong conversion, 304 via Sinatra `etag`/`last_modified`. Called for every JSON body from `deliver` (`app/api/app/delivery_dependency.rb:26`).
- Endpoints with explicit `etag:`/`last_modified:` options or `set_caching_headers!`: 47 files in `app/api` (e.g. events use `Conduit.fingerprint`/timeline fingerprints, `app/api/events.rb:30-157`; contents, commits, trees, notifications, repositories, avatars).
- `app/api/middleware/conditional_request_header.rb`: rejects `If-Match`/`If-Unmodified-Since` on unsafe methods.

## 2. Rust

### 2.1 HTTP caching: substantial

- `crates/api/gitvault-api/src/platform/conditional.rs` (172 lines): `reject_unsafe_conditionals` (`:40`, ports the middleware), `etag_for` (`:75`, same SHA-256 over Vary values + body), `etag` middleware (`:98-172`) adding `ETag`, `Vary`, `Cache-Control` (`DEFAULT_MAX_AGE = 60`, `:20`; authenticated Vary list `:24`) to 200/201 JSON without their own validators, then 304 (safe) / 412 (unsafe) on `If-None-Match`, 412 on failed `If-Match`. Mounted in the platform stack (`platform/mod.rs:104`, `:114`).
- Fingerprint ETags: activity/events handlers compute ETag from an event fingerprint plus `Last-Modified` (`crates/api/gitvault-api-activity/src/handlers.rs:28-31`, `:135-150`); archives/contents `cached()` sets `Cache-Control`, `Vary`, `ETag`, `Last-Modified`, then 304 (`crates/api/gitvault-api-archives/src/handlers.rs:563-571`, used at `:663`, `:753`; fixed `max-age=0` at `:244`). Search sets `no-cache` (`crates/api/gitvault-api-search/src/lib.rs:163-164`).
- Note: the generic middleware buffers the full body (`to_bytes(body, usize::MAX)`, `conditional.rs:127`) to hash it, as legacy did; fine for JSON, but streaming responses must set their own validators to bypass it.
- Only `gitvault-api` routes get the middleware in the running server; the other `gitvault-api-*` crates are not mounted in `gitvault-server` (see configuration.md).

### 2.2 Key-value cache: none

No memcached, Redis, or in-process cache crate is a dependency anywhere (no `redis`, `memcache`, `moka`, `lru`, `dashmap` in any `Cargo.toml`), and no cache port trait exists. Pages health keeps the legacy KV key formats (`crates/domain/gitvault-pages/src/health.rs:71-79`, `dns_kv_key`, `job_status_kv_key`) for an adapter to implement, but no adapter exists. The rate limiter is in-process memory (`InMemoryRateLimiter`, `crates/api/gitvault-api/src/platform/rate_limit.rs:150`), so limits are per process.

### 2.3 Denormalised MySQL caches: ported where touched

`crates/adapters/gitvault-store-mysql::credentials/src/apps.rs` reads and writes `permissions_cache` and `repository_selection_cache` (`:123-152`, `:211-212`, upsert at `:397-416`), matching legacy `integration_installation.rb:962-975`.

## 3. What is needed

1. **Decide whether a shared KV cache is needed at all** in the first deployment. Most legacy `GitVault.cache` uses either protect MySQL fan-out at very large scale or cache sidecar responses that the rewrite does not call. Candidates that likely matter: per-user repository id lists for `GET /user/repos` (`repositories.rb:121`), permission/ability lookups, org/team membership for authz and flags, commit/diff metadata from git.
2. **If yes, a `Cache` port** (get/set/delete/add/get_multi with TTL, namespaced keys) in `gitvault-core` with in-memory and Redis adapters (Redis is the direction legacy itself is moving: `DualClient`, M2R). Avoid memcached to keep one dependency for cache + rate limiting + leases if needed.
3. **Explicit invalidation**: tie invalidation to outbox events (consumer that deletes keys) rather than ad-hoc deletes, so caches converge after a missed delete (fundamental 08 pattern).
4. **Shared rate-limit store** (Redis) so limits hold across server processes (rate-limiting.md).
5. **Validators for non-JSON/streaming responses** (raw blobs, archives, LFS) using git oids as strong ETags, as archives already does; extend to contents raw and git-http dumb endpoints if served.
6. **Audit the 47 legacy files with explicit `etag:`/`last_modified:`** against Rust handlers so cheap fingerprint ETags (events, notifications) are used instead of hashing bodies, and so `Last-Modified` matches for `If-Modified-Since` clients (notifications polling relies on it, likely).
7. **Pages health KV adapter** for the `health.rs` key formats if Pages health checks are served.

## 4. Dependencies

- configuration.md (Redis endpoint settings), rate-limiting.md (shared limiter store), jobs.md (outbox-driven invalidation), feature-flags.md (flag/membership cache), notifications-delivery.md (Last-Modified polling semantics).
