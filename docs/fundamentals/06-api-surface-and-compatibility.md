# 06. API surface and compatibility

Status: Proposed
Source analyzed: `/work/decoded/config/routes.rb` (about 3,670 route lines), `app/api/` (about 1,100 Ruby files), `app/api/selected_version.rb` (`X-GitVault-Api-Version` header), `config/schema.public.graphql` (about 97k lines, about 2,400 types, about 920 inputs), `config/schema.internal.graphql` (about 171k lines), `config/schema.federation.*.graphqls`, `config/graphql_upcoming_changes.*.yml`, `config/graphql_previews.yml`.

## What the current design does

- **Three client surfaces in one app.** HTML pages (about 3,080 controllers, mostly rendering views), a REST API under `app/api/`, and GraphQL with separate public and internal schemas. Federation schemas exist too.
- **Versioning by header.** Clients pick an API version with `X-GitVault-Api-Version`. The server reads it in `selected_version.rb` and passes it to serializers. The default version is implicit.
- **GraphQL is the contract, and it is checked in.** The schema files are committed, so changes show up in diffs.
- **Deprecation is a list.** `graphql_upcoming_changes.public.yml` records each removal with a reason, date, criticality, and owner. Previews are opt-in through `graphql_previews.yml`.
- **Mixed contracts on one host.** Public, internal, and enterprise schemas share a codebase, so internal changes can leak into public behavior.

## Problems

1. **The implicit default version.** Clients that send no header get whatever the server currently does. Any change can break them.
2. **Route sprawl.** About 3,670 route lines make it hard to tell what is public, internal, or legacy.
3. **Public and internal schemas drift.** Both are generated from the same resolvers. A field can be added to internal and become public by accident.
4. **Deprecation without enforcement.** The upcoming-changes list records intent, but nothing blocks a client from using a removed field before its date.
5. **Strangler risk.** While Rust services take over routes, the same path could be served by two implementations that disagree.

## Decision

1. **Every API request names its version.** There is no implicit default. A missing `X-GitVault-Api-Version` header on the Rust surface returns `400` with the list of supported versions. During migration, the Ruby behavior is frozen as version `2022-11-28` (or the current value; choose once), and the proxy adds the header for legacy clients.
2. **Paths are owned by one service.** A routing table maps each path prefix to exactly one backend: Ruby or a Rust service. A path is never served by both. The table lives in the repo and is tested.
3. **Public and internal are separate schemas with separate builds.** The public schema is generated from an explicit allowlist of types and fields, not by excluding internal ones. Adding a field to the public schema requires editing the allowlist.
4. **Schema snapshots are the contract, checked in CI.** The Rust GraphQL schema is diffed against `schema.public.graphql`. Any change is one of: additive (allowed), deprecation (must have an upcoming-changes entry), or breaking (blocked unless the version changes).
5. **Deprecations are enforced.** A deprecated field returns a warning in the response extensions. After its removal date, the field is removed in the next version and the upcoming-changes entry is closed. The date is a hard gate, not a suggestion.
6. **Compatibility is tested against Ruby.** Recorded request and response pairs from the Ruby app are replayed against the Rust service for each migrated route. Differences must be either fixed or listed as an approved change with an owner.
7. **REST and GraphQL share one domain layer.** Both surfaces call the same Rust services (fundamentals 01 to 05). Serialization is the only difference. A field is never computed differently in REST and GraphQL.
8. **Previews are time-boxed.** A preview header enables an unstable field. Each preview has an expiry date and an owner, and is removed or promoted at expiry.

## Consequences

- Clients that send no version header get a clear error instead of silent behavior changes. Legacy clients keep working through the proxy.
- The routing table is a single point of truth for migration progress: a route moves from Ruby to Rust by one edit.
- Maintaining the public schema allowlist adds work for each new field. That is the cost of keeping internal fields private.
- Recorded-response testing needs traffic capture, which must strip secrets and personal data before storage.

## Open questions

1. What is the current default API version the Ruby app serves when the header is missing? Confirm the exact value before freezing it.
2. Do we keep Ruby's federation gateway, or move federation into the Rust GraphQL layer?
3. How long is the deprecation window per criticality level? Current entries use dates from 2019 to 2020, which are long past. Decide whether to enforce removals for old entries now.

## Depends on

- 04. Error model (API maps `ErrorKind` to responses).
- 05. Concurrency model (deadlines apply to API requests).

## Next fundamental

07. Authorization model (how permissions are evaluated, where the check lives, and how it relates to the dual-write authorization tables found in fundamental 03).
