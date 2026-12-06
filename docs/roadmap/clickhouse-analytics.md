# ClickHouse analytics store

Status: Proposed (roadmap, not scheduled)
Depends on: [08 background jobs and outbox](../fundamentals/08-background-jobs-and-outbox.md), [09 observability](../fundamentals/09-observability-and-tracing.md), [11 deployment, configuration and secrets](../fundamentals/11-deployment-configuration-and-secrets.md), MySQL wiring (parity roadmap, wave 9).
Legacy sources looked at:
- `app/api/repository_stats.rb`: contributors, commit activity, code frequency, punch card and participation are computed by `GitVault::RepoGraph`, cached, and answered with `202` while they are being computed.
- `app/api/traffic.rb`: referrers, paths, clones and views.
- `app/api/audit_log/`
- The hydro event pipeline, described in fundamental 08.

## Summary

Add ClickHouse as an **optional, read-only analytics store** next to MySQL:
- **Feed:** an ingest worker reads the existing outbox (`gitvault_core::outbox`) and other event sources, and writes append-only event tables.
- **Use:** product features query those tables for insights, traffic, audit search, security trends and usage metering.
- **Source of truth:** MySQL stays authoritative. The ClickHouse data can always be rebuilt by replaying events.
- **Optional:** without ClickHouse configured, the affected features fall back to legacy-style computation or are hidden.

## Problems this solves

- **Statistics are computed on demand from git history.** Legacy's `/stats/*` endpoints walk commits through `RepoGraph`, cache the result, and answer `202 Accepted` until it is ready. Clients must poll, large repositories are slow, and cold caches cause bursts of git work.
- **Traffic and activity data have short horizons.** Traffic covers a fixed recent window. There is no long-term trend view per repository, organization or enterprise.
- **Audit log search does not scale with history.** Searching years of events by actor, action, IP or repository on the transactional database is expensive.
- **Operational data is hard to see.** Admins cannot easily see these: webhook delivery history, API usage per token or app, rate-limit hits, and Actions usage for capacity planning.

## Features

**Insights and analytics**

1. **Instant repository insights.** Pulse, contributors, commit activity, code frequency, punch card and participation come from a `ref_events` / `commit_facts` table. The `/stats/*` endpoints answer `200` straight away. `202` remains only while a newly imported repository is being backfilled.
2. **Traffic analytics.** Views, unique visitors, clones and top paths and referrers, over any date range within the retention period. The legacy REST shapes stay as they are; the web UI can request longer ranges.
3. **Organization and enterprise dashboards.** Pushes, pull request lead time, time to first review, merge rate, issue age and contributor counts across all repositories, filterable by team.

**Audit and security**

4. **Audit log search and streaming.** Filter by actor, action, repository, IP or time in milliseconds, with CSV and JSON export. Streaming to a SIEM is an outbox consumer, independent of the search tables.
5. **Security trends.** Open and fixed alerts over time and mean time to remediate, per repository and organization. Covers Dependabot, code scanning and secret scanning.
6. **Anomaly signals.** Rule-based alerts for admins, such as clone spikes, token use from new networks, mass deletions or many failed sign-ins. The rules are SQL queries run on a schedule; there is no ML.

**Operations**

7. **Webhook delivery log.** Every delivery attempt with status, latency and response code, searchable for months, with redelivery from the UI.
8. **API usage per token and app.** Request counts, error rates, rate-limit hits and last-used network per token, app and installation. This helps find noisy integrations and revoked tokens that are still being tried.
9. **Actions usage and metering.** Minutes by runner type, storage and concurrency per organization and repository, for billing exports and capacity planning.
10. **Package download statistics.** Per package and version, over time.

## Architecture

```
command ──(same MySQL tx)──▶ outbox rows ──▶ Relay ──▶ handlers
                                                    ├── webhooks, notifications, … (existing)
                                                    └── AnalyticsIngest ──batch──▶ ClickHouse
request edge (traffic, API usage) ──▶ access-event buffer ──batch──▶ ClickHouse
features (stats, traffic, audit search, dashboards) ──read-only──▶ ClickHouse
```

- **`AnalyticsIngest` is an `OutboxHandler`.**
  - It batches records, by default 10,000 rows or 2 seconds, whichever comes first.
  - It writes with ClickHouse's native insert deduplication, keyed by `EventId`, so redelivery is harmless. Delivery is at-least-once (decision 4 of fundamental 08).
  - Unknown event types or versions go to dead letters, exactly as the relay already does.
- **Edge events (page views, clones, API calls)** are not domain changes, so they do not go through the MySQL outbox.
  - The API and git layers write them to a bounded in-process buffer, which a flusher sends in batches.
  - Under pressure the buffer drops events and counts the drops in a metric. Analytics must never slow down or fail a request.
- **Backfill.** A CLI command replays history into empty tables:
  - outbox archive or MySQL tables for domain events;
  - `git log` for commit facts of existing repositories.
- **New crates.** They follow the hexagonal layout:
  - `crates/domain/gitvault-analytics`: event schemas, queries as ports, and an in-memory adapter for tests.
  - `crates/adapters/gitvault-clickhouse`: HTTP client, batched inserts, migrations.
  - Feature crates depend only on the domain port.

## Data model (sketch)

All tables are append-only `MergeTree` family tables, partitioned by month, ordered for the main access path. The `repo` key matches the outbox partition key.

| Table | Order key | Main columns | Notes |
|---|---|---|---|
| `ref_events` | `(repo, occurred_at)` | event_id, actor, ref, before, after, forced, commits_count | from `ref.updated` |
| `commit_facts` | `(repo, committed_at, oid)` | author_id, additions, deletions, files_changed | default-branch commits; `ReplacingMergeTree` by oid |
| `issue_pr_events` | `(repo, occurred_at)` | number, kind, action, actor, labels | opened / closed / merged / reviewed |
| `audit_events` | `(business_id, occurred_at)` | action, actor_id, repo, org, ip_hash, country, user_agent_class, data JSON | mirrors `gitvault-audit` entries |
| `access_events` | `(repo, day, kind)` | visitor_hash, path, referrer_host, kind (view/clone/api) | edge events; aggregated by materialized views |
| `api_requests` | `(credential_id, ts)` | route_template, status, rate_limited, latency_ms, network_hash | route template, never the raw path |
| `webhook_deliveries` | `(hook_id, ts)` | event, status_code, latency_ms, attempt, delivery_guid | no payload bodies |
| `actions_usage` | `(owner_id, day)` | repo, runner_type, minutes, storage_bytes | billing export source |
| `package_downloads` | `(package_id, day)` | version, count | |

**Materialized views** keep the hot aggregates small:
- `traffic_daily` (repo, day, views, uniques, clones);
- `contributors_weekly` (repo, week, author, commits, additions, deletions);
- `api_usage_hourly`.

## Query side

- Each feature gets a port in `gitvault-analytics`, for example `ContributorStats::weekly(repo)` or `Traffic::daily(repo, range)`, with a ClickHouse adapter and an in-memory adapter.
- Every query is parameterized with server-side bound parameters, never string-built, and constrained by `repo`, `owner` or `business` before any other filter.
- **Authorization happens before the query,** in the API layer, exactly as for MySQL-backed endpoints. Analytics adapters never receive unscoped requests.
- Per-query limits: `max_execution_time`, `max_rows_to_read`, `max_result_rows`. A query that hits a limit returns the legacy "try again later" shape (`202` for stats), not an error page.

## Retention and privacy

| Data | Raw retention | Aggregates |
|---|---|---|
| Traffic / access events | 30 days | daily aggregates 2 years |
| API requests | 30 days | hourly aggregates 13 months |
| Audit events | per plan (legacy: 90 days / 180 days for enterprise; Git events 7 days) | n/a |
| Webhook deliveries | 90 days | n/a |
| Commit and ref facts | lifetime of the repository | n/a |

- **IP addresses and visitor identifiers** are stored only as keyed hashes (HMAC with a rotating key from the secret store). The raw address stays only in the audit table where legacy keeps it, and is removed when the retention period ends.
- **User agents** are reduced to a class (browser, git client, API client, bot).
- **No request or webhook bodies, tokens or secrets** are written to ClickHouse. The ingest code has an allow-list of fields per event type, and a unit test fails if a new event type has no allow-list entry.
- **Deleting a repository, organization or account** schedules `ALTER TABLE … DELETE WHERE repo = …` (or the owner equivalent) for the analytics tables, except audit events, which follow audit retention.

## Security

- ClickHouse is reachable only from the GitVault network. Inserts and reads use separate users: the ingest user can only insert, and the query user can only select from views and tables listed per feature.
- Credentials come from the secret store (fundamental 11). `GITVAULT_CLICKHOUSE_URL` holds the host only; the password is a separate secret file and is never logged.
- TLS is required outside development.
- A ClickHouse outage degrades features, never correctness. Ingest pauses and the outbox rows wait, because the analytics handler fails with `Retryable`. Feature endpoints fall back or hide.

## Configuration

| Variable | Default | Meaning |
|---|---|---|
| `GITVAULT_CLICKHOUSE_URL` | unset (feature off) | `https://host:8443` |
| `GITVAULT_CLICKHOUSE_DATABASE` | `gitvault` | |
| `GITVAULT_CLICKHOUSE_USER_FILE` / `_PASSWORD_FILE` | | ingest credentials |
| `GITVAULT_CLICKHOUSE_QUERY_USER_FILE` / `_PASSWORD_FILE` | | read credentials |
| `GITVAULT_ANALYTICS_BATCH_ROWS` / `_BATCH_MS` | `10000` / `2000` | ingest batching |
| `GITVAULT_ANALYTICS_HASH_KEY_FILE` | | HMAC key for IP and visitor hashing |

## Rollout

1. **Foundation.**
   - The `gitvault-analytics` domain crate with ports and the in-memory adapter.
   - The `gitvault-clickhouse` adapter with migrations.
   - The `AnalyticsIngest` handler for `ref.updated`.
   - A backfill CLI for commit facts.
   - Done when the contributors and commit-activity endpoints answer from ClickHouse with parity against the git-walk implementation on sample repositories.
2. **Traffic and API usage.** The edge buffer, `access_events` and `api_requests`, the traffic endpoints, and per-token usage in settings.
3. **Audit.** `audit_events` ingest, search endpoints and UI, CSV and JSON export, and SIEM streaming as a separate consumer.
4. **Dashboards and security trends.** Organization and enterprise dashboards, plus alert trend views.
5. **Operations.** The webhook delivery log, Actions metering, package downloads, and anomaly rules.

Each phase is behind its own feature setting, so a deployment can enable ClickHouse for audit search only, for example.

## Testing

- Every port has an in-memory adapter, so feature tests run without ClickHouse.
- An ignored-by-default integration suite (`GITVAULT_TEST_CLICKHOUSE_URL`) runs migrations, ingest, idempotent redelivery and the parity queries against a real server.
- Parity check: for sample repositories, the stats endpoints give identical results from ClickHouse and from the legacy-style git walk.
- A privacy test fails if any analytics table gains a column named or typed like a raw IP, token, secret or body.

## Open questions

- ClickHouse Cloud or self-hosted, and single node or a replicated cluster for enterprise installs?
- Should commit facts include per-file paths (larger tables, but enables "hot files" insights), or stay per commit?
- Does the audit log move fully to ClickHouse (MySQL keeps only recent entries), or stay duplicated?
- Retention defaults per plan: confirm against current product terms.
