# 09. Observability and tracing

Status: Proposed
Source analyzed: `/work/decoded` telemetry code. Counts from grep: about 1,400 files reference Datadog or DogStatsD, about 4,460 `stats.increment`, `stats.time`, `stats.gauge`, or histogram calls, about 2,340 `logger` calls, about 280 `puts` or `p` calls in `app/` and `lib/`. Other references: `Gemfile` and `config/application.rb` (OpenTelemetry), `lib/otel_pure_ruby_encoder.rb`, `lib/otel_exporter_monkey_patch.rb`, `env.development.opentelemetry` (OTLP to `localhost:4318`), `config/instrumentation/*.rb` (about 50 instrumentation modules), `lib/github/faraday_middleware/request_id.rb` and `driftwood_request_id.rb` (two request-id middlewares for the same header `X-GitVault-Request-Id`), and `config/application.rb` (`filter_parameters` with `GitVault.filtered_params`).

## What the current design does

- **Three telemetry systems.** Metrics go out through DogStatsD calls. Traces go through OpenTelemetry, with a patched exporter. Logs go through the Rails logger, with some stray `puts`.
- **Metric names are free-form strings.** About 4,460 call sites pick their own names and tags. Examples include `billing_platform.api.status`, `auth.oauth`, `git_ref`, and `repo`. Nothing checks names or label sets.
- **Request ids have two middlewares.** Both set the same header, so a request can carry one id from one middleware and a second from the other, depending on the path it takes.
- **Redaction is a list.** Filtering is configured through `filter_parameters`. It works on parameter names, not on values, so a secret that appears in a log message or a URL is not covered.
- **Instrumentation is per-module.** Each integration adds its own instrumentation, so coverage and naming vary by team.

## Problems

1. **Cardinality is uncontrolled.** Free-form tags such as repository name or user id can create unbounded metric series, which is costly and hides real trends.
2. **Three systems means three ways to be wrong.** A request can be visible in traces and absent from metrics, or the reverse, and no single id joins them.
3. **Request ids are unreliable.** Two middlewares for one header means the id can change within a request.
4. **Redaction by name misses secrets in values.** A token in a log message is written in full.
5. **Naming drift.** Dashboards and alerts depend on strings that are easy to rename by accident.
6. **Unstructured logs.** `puts` and interpolated strings cannot be queried reliably.

## Decision

1. **One telemetry crate, `gitvault-telemetry`.** It is the only place that configures tracing, metrics, and logs. Services depend on it and nothing else. It is built on the `tracing` ecosystem, exporting OpenTelemetry (OTLP), which matches the existing `OTEL_EXPORTER_OTLP_TRACES_ENDPOINT` setting.
2. **Metrics are a closed enum.** Each metric is a variant of `Metric` with a fixed name, unit, and allowed label set. A call site cannot invent a name or a label. Adding a metric is a code change with review.
3. **Labels are bounded.** Allowed labels are `operation`, `outcome`, `error_kind` (fundamental 04), `shard`, `service`, and `route`. `RepoId`, user ids, ref names, and oids are never metric labels. A CI check rejects them.
4. **One request id, one middleware.** The edge generates `X-GitVault-Request-Id` when the client does not send one, and echoes it on every response. Internal calls forward it. There is a single middleware in `gitvault-telemetry`. The id is also stored as the trace's root span attribute, so logs, traces, and responses join on it.
5. **W3C trace context propagates across services.** `traceparent` is forwarded on every internal call, including the outbox relay (fundamental 08), so a push can be followed from request to consumer.
6. **Structured logs only.** Logs are JSON with a fixed field set: `timestamp`, `level`, `service`, `request_id`, `trace_id`, `operation`, `outcome`, `error_kind`. Domain identifiers `repo_id` and `job_key` are allowed in logs. `println!` and `dbg!` are banned by a lint.
7. **Redaction by type, not by name.** Secret-bearing types (tokens, keys, passwords, session cookies) do not implement `Display` or `Debug` with their content. They print as `[redacted]`. Log fields take typed values, so a secret cannot reach a log through interpolation. Repository names and file paths are not logged by default, because private repository names are sensitive. Logs carry `repo_id` and the operation instead.
8. **Sampling.** Errors, slow requests above a per-route threshold, and all denials from fundamental 07 are always kept. Other traces are head-sampled at a configured rate. Metrics are never sampled.
9. **Standard signals per service.** Every service exports request rate, error rate by `error_kind`, latency histograms, and queue depth. The outbox relay additionally exports lag and dead-letter depth (fundamental 08). Alerts are defined on these, not on ad hoc metric names.
10. **Authorization decisions are observable.** Each `Decision` from fundamental 07 increments a counter labeled by action and outcome, and denials carry the reason. Shadow-evaluation disagreements during migration are a dedicated metric with an alert.
11. **Migration keeps old names until dashboards move.** Old DogStatsD names are mapped to the new enum in a table. Both are emitted for one migration window, then the old ones are removed.

## Consequences

- Metric cost is bounded by design, and a new label requires a review.
- A single request id joins logs, traces, and responses, so an incident starts from one identifier.
- Redaction by type is stronger than by name, but it requires every secret to be wrapped in a type. That work is part of each domain's port.
- Losing free-form metrics means some ad hoc dashboards need rebuilding. The mapping table makes that a checklist.
- Structured logs cost more to write than strings, which is acceptable at the volumes involved.

## Open questions

1. Backend: is the existing Datadog setup kept as the OTLP destination, or does the Rust rollout also change vendor? The decision changes the exporter config, not the design.
2. Log retention and access control per field, especially for `repo_id`, which is sensitive when joined with a repository name held elsewhere.
3. Sampling rates and slow-request thresholds per route. These need traffic data from the Ruby system.
4. Whether the `Metric` enum lives in `gitvault-telemetry` or in each domain crate, so domains can add metrics without touching the shared crate.

## Depends on

- 04. Error model (`error_kind` is a label).
- 05. Concurrency (request id and deadline live in the same request context).
- 06. API surface (the request id is returned on every response).
- 07. Authorization (decisions are observable).
- 08. Background jobs (`job_key` in logs and relay metrics).

## Next fundamental

10. Testing strategy and the parity oracle (how recorded Ruby behavior, property tests for the fundamentals, and migration tests fit together).
