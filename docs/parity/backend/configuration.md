# Configuration (environment, config files, secrets)

Scope: how legacy processes get their settings (ENV, `GitVault.config` accessors, YAML, deployment overlays, secrets declarations) and what the Rust binaries read. Feature flags are in feature-flags.md; cache/redis endpoints are summarised in caching.md.

## 1. Legacy

### 1.1 Mechanisms

| Mechanism | Location | Size (verified) |
|---|---|---|
| `GitVault` config object (accessors with defaults, often reading ENV) | `lib/github/config.rb` | 9,664 lines; 917 `attr_accessor`/`attr_writer` lines; 141 `ENV[` reads |
| Topic config modules mixed into `GitVault` | `lib/github/config/*.rb` | 156 files (e.g. `aqueduct.rb`, `cache_store.rb`, `elasticsearch.rb`, `hydro.rb`, `mysql.rb`, `rate_limits.rb`, `redis.rb`, `smtp.rb`, `sendgrid.rb`, `notifications.rb`, `feature_management.rb`, `billing.rb`, `audit_log.rb`); ~204 accessor/setter definitions |
| Environment overrides | `lib/github/config/environments/default.rb` (1,263 lines), `enterprise.rb` (361 lines) | enterprise sets e.g. `repository_template`, `hookshot_token` (ENV with a hard-coded test fallback), `alambic_path_prefix` |
| Enterprise appliance YAML | `config/initializers/_config.rb` calls `GitVault.import_yaml_config("#{Rails.root}/config.yml")`; `import_yaml_config` (`lib/github/config.rb:7031`) calls the matching `key=` setter and fails on unknown keys | the "primary means of configuring GitVault Enterprise" per the initializer comment |
| Raw ENV reads | `app/`, `lib/`, `packages/`, `config/` (`*.rb`) | 864 `ENV["X"]`/`ENV.fetch("X")` call sites, 573 distinct names; plus `GitVault.environment[...]`/`.fetch(...)` reads (593 distinct names); 1,152 distinct names across both forms |
| Role / process type | `GitVault.role` from `GITVAULT_CONFIG_ROLE` (`lib/github/config.rb:1666`), `role_from_host` from server metadata | drives timers, eager loading (`config/application.rb`), metrics |
| Deployment mode | `GitVault.enterprise?` (`lib/github/config.rb:820`, from `GitVault.runtime`), `multi_tenant_enterprise?`, proxima | gates hundreds of behaviours (e.g. hook limit 20 vs 250) |
| Rails | `config/application.rb`, `config/environments/production.rb` (only file), `config/initializers/` (91 files), `config/database.yml` (ERB over `ENTERPRISE_MYSQL_*` env vars, optional TLS), `config/secrets.yml` | |
| Service endpoints YAML | `config/memcached_servers.yml`, `memcached_partitioned.yml`, 13 `config/redis*.yml`, `config/monolith_redis_rate_limiter.yml`, `config/background_job_queues/` (141), `config/resqued/` (34), `config/aqueduct_hydro_message_bridge/`, `config/timers.*.rb` | |
| Static data | `config/plans.yml`, `enterprise-plans.yml`, `metered_products.yml`, `money.yml`, `system_roles.yml`, `stafftools_permissions.yml`, `oidc_providers.yml`, `notices.yml`, `ssh_key_blocklists/`, `graphql_previews*.yml`, `config/*-version` pins for sidecar services | |
| Deployment | `config/moda/` (76 files: `configuration/` for 17 environments, each with `env.yml`, `repos.yml`, `background_jobs.yml`, `notifications.yml`, `memcached-proxy.yml`, ...; `secrets/` per environment, metadata only), `config/kustomize/` (`base` + 10 overlays) | |

### 1.2 Secrets

`config/moda/secrets/<env>/*.yml` declare secret names and metadata (kind/type/owner), no values (fundamental 11 analyses this). Values are injected as environment variables at deploy time; code reads them like any other ENV. Some non-production code paths fall back to hard-coded test values (e.g. the hookshot token in `lib/github/config/environments/enterprise.rb`).

## 2. Rust

Three binaries, each with one typed `Config` parsed at startup from the environment only (no file support), fail-fast, no other `std::env::var` calls in non-test code (grep: only the three `from_env` functions call it).

### 2.1 `gitvault-server` (`crates/api/gitvault-server/src/config.rs`, 201 lines)

Variables (doc table `:5-15`): `GITVAULT_BIND` (default `127.0.0.1:8080`), `GITVAULT_API_BASE` (required), `GITVAULT_DOCS_BASE`, `GITVAULT_WEB_BASE`, `GITVAULT_AVATARS_BASE` (derived defaults), `GITVAULT_GIT_ROOT` (required, must exist), `GITVAULT_HOOKS_DIR`, `GITVAULT_HOOK_TIMEOUT_SECS` (30), `GITVAULT_DEV_SEED_TOKEN_FILE`. `GITVAULT_MYSQL_URL` is explicitly refused (`:93-97`) because MySQL is not wired. Used in `src/main.rs:23-88`.

Everything else the API needs is hard-coded in `gitvault-api`'s `AppState::new` (`crates/api/gitvault-api/src/app.rs:182-219`): in-memory stores, `InMemoryRateLimiter`, `RateLimitConfig::default()` (60/5000 per hour, `platform/mod.rs:76-81`), `ApiVersions::default()` with `allow_next: false` (`platform/versioning.rs:46,69`). There is no deployment-mode (dotcom vs enterprise) setting in the server.

The server mounts only `gitvault-api`. The 26 `crates/api/gitvault-api-*` crates and `gitvault-git-http` are libraries that `gitvault-server` does not depend on (`crates/api/gitvault-server/Cargo.toml:10-14`; `gitvault-api/Cargo.toml` has no `gitvault-api-*` dependency), so none of their settings are configurable in a running binary yet.

### 2.2 `gitvault-worker` (`crates/api/gitvault-worker/src/config.rs`, 328 lines)

Doc table `:8-25`: `GITVAULT_MYSQL_URL` (required, secret), `GITVAULT_HOOKS_MYSQL_URL`, `GITVAULT_REPOSITORIES_MYSQL_URL`, `GITVAULT_WORKER_CONSUMERS` (`webhooks,reconcile`; `notify` refused at `:178-181`), `GITVAULT_WORKER_ID`, `GITVAULT_GIT_ROOT`, `GITVAULT_WEB_BASE`, `GITVAULT_WEBHOOKS_HTTP_ONLY` (must be `true`, `:203`), `GITVAULT_WEBHOOKS_ALLOW_LOOPBACK`, batch/concurrency/lease/attempts/backoff/poll/grace/pool-size knobs. A `Secret` newtype redacts `Debug`/errors (`:41-47`; test `secrets_never_appear_in_debug_or_errors` at `:289`).

### 2.3 `gitvault-admin` (`crates/api/gitvault-admin/src/config.rs`)

`GITVAULT_ENV` (development/test/staging/production), `GITVAULT_DEPLOYMENT_MODE` (dotcom/enterprise), `GITVAULT_GIT_ROOT`, `GITVAULT_SCHEMAS_DIR`, `GITVAULT_MYSQL_URL` or `GITVAULT_MYSQL_URL_FILE` (file-based secret), `GITVAULT_INITIAL_ADMINS`, `GITVAULT_STAFF_USER`, `GITVAULT_GIST_CLIENT_ID`/`_HOST`/`_SECRET_FILE`. Environment/mode enums in `crates/core/gitvault-setup/src/env.rs` (`Environment::is_production` mirrors legacy `db:protect`).

### 2.4 Tests

`GITVAULT_TEST_MYSQL_URL` for `#[ignore]`d MySQL tests; `GITVAULT_CLI_CLIENT_ID` is not an environment variable: it names the client id key of the seeded CLI OAuth app (`crates/core/gitvault-setup/src/apps.rs:3`).

### 2.5 Not present

- No config file loader, no precedence rules, no `config.yml`-style appliance settings (fundamental 11 decision 1 allows "an optional file").
- No secret references/rotation/reload (decisions 3-5); worker reads secret URLs directly from env, only admin supports `_FILE`.
- No clippy `disallowed_methods` ban on `std::env::var` (no `clippy.toml`, no lint section in workspace `Cargo.toml`), though the code currently complies (decision 2).
- No deployment manifests, Dockerfiles, or environment overlays (decisions 6-8).
- No settings for: SMTP/email, search backend, caches/Redis, rate limit tiers, feature flags, TLS, external service URLs (avatars/codeload/LFS/hookshot), enterprise mode in the server.

## 3. What is needed

1. **Server persistence settings**: accept `GITVAULT_MYSQL_URL` (+ `_FILE`) and per-schema URLs like the worker (accounts, repositories, issues/pulls, webhooks, notifications, checks, credentials), pool sizes; remove the refusal at `config.rs:93`.
2. **Mount the remaining API crates and `gitvault-git-http`** in a binary, each with its own settings section (e.g. git-http push limits, archive limits, pages, packages).
3. **Deployment mode in server and worker** (`GITVAULT_DEPLOYMENT_MODE`, already parsed in admin) feeding constants that legacy switches on `GitVault.enterprise?` (hook limit 20/250 `crates/domain/gitvault-webhooks/src/hook.rs:18-24`, staff user, plan behaviours).
4. **Rate limit, API version, ETag/cache settings** read from config instead of `Default` (`RateLimitConfig`, `ApiVersions::allow_next`, shared limiter backend URL).
5. **Secret handling**: `_FILE` variants everywhere (worker and server), a common `Secret` type in a shared crate instead of per-binary copies, rotation strategy for HMAC secrets (webhook signing is per-hook, but session/token HMAC keys are global).
6. **Settings for new subsystems** as they arrive: SMTP/email transport, search backend URL, Redis/memcached, webhook TLS (CA bundle, proxy), scheduler intervals, feature flag source.
7. **Inventory**: map the 1,152 distinct legacy ENV names and ~1,100 `GitVault.*` accessors to: needed / out of scope (Copilot, Codespaces, Azure, Spark, analytics sidecars) / constant. Most are infrastructure for services the rewrite will not run.
8. **Lint** the env-read ban (fundamental 11 decision 2), container builds, rendered manifests.

## 4. Dependencies

- Persistent store adapters exist for most domains (`crates/adapters/gitvault-store-mysql-*`), so server wiring is mostly composition work; blocked items are the stores still missing (README "Not yet built").
- feature-flags.md (flag source config), caching.md (Redis/memcached endpoints), rate-limiting.md, email.md, webhook-delivery.md (TLS settings), search-indexing.md.
