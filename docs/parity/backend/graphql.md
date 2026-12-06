# GraphQL API

Coverage in Rust: **none** (no GraphQL server, schema, or route; only shared helpers that GraphQL will also need).

## Legacy

### Entry points

| Surface | Location | Notes |
|---|---|---|
| Public API `POST/GET /graphql` | `app/api/graph_ql.rb:27`, `:70` (410 lines) | Sinatra route with `skip_rate_limit: true`: it opts out of the REST limiter and uses its own cost limiter. Calls `Platform.execute(query, target:, context:, variables:, operation_name:)`. |
| Internal schema for the web frontend | `config/routes.rb:6189-6190` → `app/controllers/internal_graphql_controller.rb` | `GET/POST /_graphql`, internal target |
| Persisted queries by name | `config/routes.rb:306-307` → `app/controllers/queries_controller.rb` | `/_graphql/:operation_name` |
| Execution core | `lib/platform.rb` (1,276 lines), `app/platform/schema.rb` (373 lines) | |
| Checked-in operations used by Rails views | `app/graphql_queries/` (7 `.graphql` files: projects, viewer id, jump-to, notifications) | |
| Twirp callers that execute GraphQL internally | `app/api/internal/twirp/scribe/monolith/v1/monolith_api_handler.rb`, `app/api/internal/twirp/octoshift/imports/v1/import_protected_branch_api_handler.rb`, `app/jobs/update_marketplace_order_preview_job.rb` | these grep hits for `Platform.execute` show that GraphQL is also an internal RPC layer |

### Schema (graphql-ruby, `app/platform/`)

`Platform::Schema < GraphQL::Schema` (`app/platform/schema.rb:7`):
- Apollo federation v2 (`schema.rb:9`); federation SDL is checked in at `config/schema.federation.{public,internal}.graphqls`.
- `GraphQL::Pro::OperationStore` for persisted queries, backed by the DB (`schema.rb:11`; tables `graphql_operations`, `graphql_clients`, `graphql_client_operations`, `graphql_index_*`, listed as deferred in `/work/rust/docs/parity/schema.md:537-541`).
- Roots: `query Platform::Objects::Query`, `mutation Platform::Objects::Mutation`, `subscription Platform::Objects::EventSubscription` (`schema.rb:286-288`), plus `use Platform::AliveSubscriptions` (`schema.rb:290`) for live updates over the Alive websocket service.
- Limits: `MAX_DEPTH = 25` (`schema.rb:30`, `:84`), validation error/timeout caps, default max page size.
- Masks for per-target visibility: `schema_runtime_mask.rb`, `schema_version_mask.rb`, `schema_docs_mask.rb` (public vs internal vs enterprise schemas from one Ruby definition).

Ruby definition files under `app/platform/` (`find -name '*.rb' | wc -l`):

| Kind | Dir | Files |
|---|---|---|
| Object types | `objects/` | 867 |
| Mutations | `mutations/` | 533 (incl. `base/`, `shared/`) |
| Enums | `enums/` | 477 |
| Input objects | `inputs/` | 232 |
| Interfaces | `interfaces/` | 93 |
| Unions | `unions/` | 86 |
| Scalars | `scalars/` | 16 |
| Subscriptions | `subscriptions/` | 9 (issue/PR/check/job status updates) |
| Dataloader loaders | `loaders/` | 234 |

No GraphQL types are defined under `packages/*` (`find packages -path '*/platform/objects/*'` returns nothing); the schema is centralized in `app/platform`.

Out-of-scope portion: 12 mutation files and 23 object files have `copilot|codespace|cloud_env|spark|model` in the name (by filename only; the real out-of-scope share is likely larger because fields on shared types reference these features).

Generated SDL (the compatibility contract), counted by `grep -c '^<kind> '`:

| | `config/schema.public.graphql` (97,118 lines) | `config/schema.internal.graphql` (171,391 lines) |
|---|---|---|
| `type` | 1,340 | 1,860 |
| `input` | 538 | 748 |
| `enum` | 345 | 479 |
| `interface` | 65 | 92 |
| `union` | 69 | 87 |
| `scalar` | 15 | 16 |
| `Query` root fields | 46 | 85 |
| `Mutation` root fields | 330 | 482 |

`Query` root is composed from 24 modules in `app/platform/objects/query/` (Actions, Apps, Advisories, CodeSearch, Discussions, Enterprise, Repositories, Search, Sponsors, User, ...; `objects/query.rb:25-48`). `objects/mutation.rb` (711 lines) registers 518 `field ..., mutation:` entries.

Also checked in: enterprise variants (`schema.public-enterprise.graphql`, `schema.internal-enterprise.graphql`), docs variants, `config/graphql_previews*.yml`, and `config/graphql_upcoming_changes.*.yml` (deprecation schedule).

Note: `/work/rust/docs/fundamentals/06-api-surface-and-compatibility.md:4` says "about 2,400 types, about 920 inputs" for the public schema; the line-anchored counts above are lower (1,340 / 538). The fundamentals figure likely counts all definition kinds or nested mentions; this should be corrected when the contract test is built.

### Cross-cutting machinery

- **Rate limiting by cost**: `app/platform/cost_limiter.rb` (uses `Api::ConfigThrottler`, Redis-backed points budget), `app/platform/analyzers/query_coster.rb` + `query_coster/` (cost of connection fields, estimated node count), `rate_limit_request.rb`, `rate_limit_error_response.rb`. Extra GraphQL-only limiters registered in `app/api/app.rb:79-95` (`GraphQLExcessiveDBCount`, `GraphQLAuthenticationFingerprint`, `GraphQLRepeatedTimeout`, elapsed-time-by-path for `/graphql`). See `rate-limiting.md`.
- **Analyzers**: `analyzers/` has `limit_alias_size`, `limit_introspection`, `minimum_accepted_scopes` (token scope checks per field), `query_complexity`, `query_depth`.
- **Authorization**: `app/platform/authorization/`, `authorization.rb`; per-field visibility, `spam_filter_check.rb`, `disabled_repository_filter_check.rb`.
- **Global node ids**: `objects/base/node.rb` (`async_global_id`), MessagePack + base64 ids, shared with REST `node_id` fields.
- **Errors/warnings**: `user_errors/`, `errors/`, `warnings/`, `runtime_errors.rb`.
- **Tracing/instrumentation**: `tracing/`, `instrumentation/`, `query_tracker.rb`, `tenant_tracker.rb`, `persisted_query_tracer.rb`.
- **Evolution**: `evolution/` (upcoming changes, previews).

## Rust

No GraphQL implementation:
- No GraphQL crate dependency (`grep -E 'async-graphql|juniper|graphql' Cargo.toml crates/*/*/Cargo.toml` returns nothing).
- No `/graphql` route in any router. The string appears only in platform helpers that mirror legacy REST behavior:
  - `crates/api/gitvault-api/src/platform/versioning.rs:28`: `/graphql` in `IGNORED_PATHS` (API version header ignored).
  - `crates/api/gitvault-api/src/platform/media_type.rs:27`: `semantic_version_for_path` returns `v4` for `/graphql`.
- Reusable pieces:
  - Global node ids: `crates/api/gitvault-api/src/shared/node_id.rs:72` (`node_id`), `:81` (`object_node_id`), `:90` (`repo_scoped_node_id`), ported from `objects/base/node.rb`; used from 24 files.
  - Domain crates already record GraphQL spellings: `gitvault-timeline/src/comment.rs:91` (`graphql_name`), `reaction.rs:60` (`ReactionContent`), `event.rs:123` (event type names), `timeline.rs:41,140` (timeline item type names and `item_types` filter), `association.rs:73`; `gitvault-pulls/src/mergeability.rs:13,222` (`MergeStateStatus`); `gitvault-billing/src/messages.rs:18`; `gitvault-review-comments/src/lib.rs:18` notes that resolving threads is GraphQL-only in legacy.
  - JSON variant `Graphql` for issue comment hashes: `crates/api/gitvault-api-timeline/src/json.rs:339-343` (the REST payload shape legacy builds through `graphql_issue_comment_hash`).
- Design intent only: fundamentals 06 decisions 4 and 7 (`docs/fundamentals/06-api-surface-and-compatibility.md:27`, `:30`): diff the Rust schema against `schema.public.graphql` in CI; REST and GraphQL share one domain layer. Open question on federation (`:43`).

## What is needed

1. **Pick the strategy** (fundamentals 06 leaves it open): keep Ruby GraphQL behind a strangler proxy and call Rust services from resolvers, or build a Rust GraphQL server (likely `async-graphql`, which supports federation v2 and dataloaders). Given 1,340 public types / 330 public mutations, a full port is the largest single API item.
2. **Schema contract test**: load `config/schema.public.graphql` (and internal, if the web frontend is kept) and diff against the Rust SDL; classify changes against `graphql_upcoming_changes.*.yml`.
3. **Endpoint**: `POST/GET /graphql` (public target), and `/_graphql` + `/_graphql/:operation_name` if the internal schema or persisted queries are kept.
4. **Persisted queries / operation store**: port `graphql_operations`, `graphql_clients`, `graphql_client_operations`, `graphql_index_*` (currently deferred in `docs/parity/schema.md`).
5. **Static analysis**: depth limit 25, alias-size limit, introspection limit, complexity, per-field minimum OAuth scopes (`minimum_accepted_scopes.rb`).
6. **Cost-based rate limiting**: query coster (connection `first/last` × nesting), points budget per actor shared with `rateLimit` query field and `X-RateLimit-*` headers with `resource: graphql`, plus the extra GraphQL limiters in `app/api/app.rb:79-95`.
7. **Node interface**: `node(id:)` / `nodes(ids:)` resolution over the existing `node_id` encoder (needs a decoder and a type registry).
8. **Relay connections**: cursor encoding compatible with legacy (`connections/`, `connection_wrappers/`, `edges/`), `totalCount`, `pageInfo`.
9. **Dataloaders**: batch loaders equivalent to the 234 in `app/platform/loaders/`, over the persistent stores.
10. **Errors**: GraphQL error shapes (`type`, `path`, `locations`), user errors for mutations, warnings extension.
11. **Subscriptions** (9 types) over Alive: needs a pub/sub transport; likely deferred.
12. **Mutations that exist only in GraphQL** must get domain support first, e.g. resolving/unresolving review threads, ProjectsV2, discussions polls, minimize comment, etc. (audit by diffing `Mutation` root fields against REST routes).

## Dependencies

- Persistent stores for all domains (README "Not yet built": issues, pulls, timeline, checks, notifications, ... are in-memory only); GraphQL cannot be served without them.
- Production authentication/authorization wiring (`CredentialAuthorizer`, installation tokens) for per-field scope and visibility checks.
- Rate-limit backend shared with REST (see `rate-limiting.md`); a Redis-like store for the points budget.
- Search (`search` and `code_search` query fields) depends on `search-indexing.md`.
- Feature flags (many resolvers and analyzers check flags, e.g. `query_coster.rb:35-38`), see `feature-flags.md`.
