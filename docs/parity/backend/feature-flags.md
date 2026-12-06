# Feature flags

Scope: runtime feature gating in legacy (the Vexi-based `FeatureFlag` system, actors, caching, management) and how the Rust rewrite represents flag-dependent behaviour. API "previews"/media-type gating and GraphQL schema previews (`config/graphql_previews*.yml`) are related but separate; deployment-mode switches (`GitVault.enterprise?`) are in configuration.md.

## 1. Legacy

### 1.1 Engine

- Client gems: `vexi` 1.11.7 and `vexi_management` 0.3.3 (`Gemfile:517-518`).
- Entry point: `FeatureFlag.vexi` (`lib/feature_flag/vexi.rb`) returns the `Vexi::Client` from `FeatureFlag::Config` (`lib/feature_flag/config.rb`); `FeatureFlag.vexi_management` for writes. Thread-local overrides (`add_vexi_override`, `clear_vexi_overrides`, `vexi.rb:47-54`) and middleware `lib/feature_flag/middleware/{memoizer,overrider}.rb` (per-request memoisation and overrides).
- Data source: adapters in `lib/feature_flag/adapters/` (`fm_lite_adapter.rb`, `in_memory_adapter.rb`, `test_adapter.rb`). Production reads flag data from a feature management service; development runs the `fm-lite` sidecar (`Procfile`: `fm-lite: script/fm-lite-server`; `FeatureManagementLiteAdapter` requires `GitVault.feature_management_feature_flag_hub_url`). Client code for the service: `lib/feature_management/` (data client, management client, `PercentageOfActors`, `PercentageOfCalls`, `CustomGates`), config `lib/github/config/feature_management.rb` and `features.rb`.
- Caching: `lib/feature_flag/cache/` (memcached client with/without failover, LZ4 + MsgPack codecs, instrumentation), `org_cache.rb`, `team_cache.rb` (membership lookups used for org/team-targeted flags). 27 Ruby files under `lib/feature_flag/`.
- Actors: models implement `FeatureFlag::IFeatureTarget` (`lib/feature_flag/i_feature_target.rb`: `feature_flag_enabled_or_raise?` etc.); 84 files include `VexiActor`/`GitVault::VexiActor`, so flags can target much more than users and repos: process role (`GitVault::FlipperRole`, `lib/github/flipper_role.rb`), site, host, IP address, JA3 hash (`lib/github/flipper_{site,host,ip_address,ja3_hash}.rb`), kube cluster, email domain, request id, controller/route/mutation/job class (`job_class_actor.rb`).
- Rollout: percentage of actors / of calls, custom gates, segments (`FFMV4::SegmentMembersClient` in the fm-lite adapter); per-actor enablement for user, org, repo, business, team, role, host, site.

### 1.2 Usage volume

- `FeatureFlag.vexi.enabled?(:flag, actor)`: 3,621 call sites (3,567 `FeatureFlag.vexi` + 54 `::FeatureFlag.vexi`), 2,092 distinct flag names (grep of `.enabled?(:name` across `app`, `lib`, `packages`).
- Helper wrappers on models/controllers: `feature_enabled?` 155, `feature_enabled_for_source?` 74, `feature_enabled_or_raise?` 51, `feature_enabled_globally_or_for_user?` 37, `feature_enabled_for_repo_or_owner?` 21, `user_feature_enabled?` 18, plus domain wrappers (`codespaces_feature_enabled?` 44, out of scope). `FeatureFlagHelper` in `app/helpers/feature_flag_helper.rb`.
- REST API (`app/api`): 331 distinct flags checked in 233 files. Actor argument breakdown for these calls: `default` 208 (a global check), `current_user` 96, `repo`/`repository` 64, `biz`/`enterprise` 34, `user` 13, `repository.owner` 13.
- Examples of high-use flags: `owner_scoped_gitvault_apps` (30 call sites), `repos_by_id_lib` (28), `enterprise_primitives_domain_isolation_calls` (28), `archive_pull_request` (25).

### 1.3 Management and user-facing previews

- Staff UI: `app/controllers/devtools/feature_flags_controller.rb`, `toggleable_features_controller.rb`, `integration_features_controller.rb` (devtools area, via `FeatureManagement::Models::DevtoolsFeature`).
- User-enrollable previews: `Feature` and `FeatureEnrollment` models (`packages/management_tools/app/models/feature.rb`, `feature_enrollment.rb`) with `feature_flag_name`, `enrolled_by_default`, polymorphic `enrollee`; exposed in GraphQL as `app/platform/objects/toggleable_feature.rb`. Changes are audit-logged (`AUDIT_LOG_UPDATE_FIELDS`).
- Webhook events can be declared behind a flag (`feature_flag` in the event declarations; mirrored in Rust, below).

## 2. Rust

There is no feature flag system. The rewrite's convention is: port the behaviour of the legacy default, and where a flag changes rules, model it as a plain-data struct or boolean passed in by the caller, documented with the legacy flag name.

| What | Location | Notes |
|---|---|---|
| `TimelineFlags` | `crates/domain/gitvault-timeline/src/timeline.rs:106-109` | flags that change which issue timeline event types load |
| `RunFlags` | `crates/domain/gitvault-actions/src/run.rs:229-231`; used by `plan_approval`, `decide_cancel`, `cancel_failure` (`:411`, `:439`, `:475`) | "Defaults match legacy defaults" |
| `run_flags(&self, repo)` port | `crates/api/gitvault-api-actions/src/lib.rs:79-80` | always returns `RunFlags::default()` (per-repo lookup point, no source) |
| `PagesFlags` | `crates/domain/gitvault-pages/src/settings.rs:96-98` | module doc (`:1-3`) says legacy evaluates `FeatureFlag.vexi`; here "plain data handed in by the caller" |
| `ApiVersions::allow_next` | `crates/api/gitvault-api/src/platform/versioning.rs:46` (default `false` at `:69`) | legacy flag `api_versioning_allowed_next` |
| `restrict_pr_comment_editing_to_authors` | `crates/api/gitvault-api-commit-comments/src/lib.rs:94-104`; `crates/api/gitvault-api-review-comments/src/handlers.rs:491` | setting, off by default |
| Status per-sha cap | `crates/domain/gitvault-checks/src/status.rs:98` | legacy behind two flags; doc comment only |
| Webhook hook limit | `crates/domain/gitvault-webhooks/src/hook.rs:18-24` | `INCREASED_HOOK_LIMIT = 30` behind legacy `increased_webhook_limit`; constant present, no flag lookup |
| Feature-flagged webhook events | `crates/domain/gitvault-webhooks/src/events.rs:72-83` (`EventSpec.feature_flagged`), `hook.rs:181-183` | flagged events need explicit subscription, never via wildcard (legacy rule ported; flag state itself not evaluated) |
| Apps events | `crates/domain/gitvault-apps/src/events.rs:4`, `lib.rs:19` | feature-flagged and internal events not ported |
| Explicitly not ported flag branches | e.g. `crates/api/gitvault-api-apps/src/handlers.rs:501`, `crates/api/gitvault-api-protection/src/schema.rs:7,248` (only fields visible without flags), `crates/api/gitvault-api-timeline/src/json.rs:435`, `crates/domain/gitvault-issues/src/permissions.rs:11`, `crates/domain/gitvault-billing-usage/src/budget.rs:499`, `crates/api/gitvault-api/src/rewrite/rules.rs:10` | |

`vexi` appears in Rust only as a reserved login in `crates/domain/gitvault-users/src/denylist.rs:691`.

Effect: every Rust code path behaves like legacy with all flags at their default (usually off), and there is no way to change that at runtime, per actor, or per deployment.

## 3. What is needed

1. **Decide the policy** (needs a decision record, fundamental 13): which legacy flags are permanent product switches (keep), which are finished rollouts (bake in the winning branch), which gate out-of-scope features (drop). With 2,092 names, most should be baked in or dropped; the API-relevant set is 331.
2. **Audit the defaults**: for each REST flag in `app/api`, confirm the Rust port's behaviour matches the value the flag has in the target deployment (a flag that is `default`-checked and fully rolled out in production means the Rust "default off" port is wrong). This needs flag state export from the legacy feature management service, not just code.
3. **A small flag port** for the flags that must stay dynamic: `trait FeatureFlags { fn enabled(&self, flag: Flag, actor: Actor) -> bool }` with actor kinds user/org/repo/business/global, an in-memory adapter, and a config- or DB-backed adapter. Typed `Flag` enum instead of strings so dead flags are found by the compiler.
4. **Wire existing flag structs** (`TimelineFlags`, `RunFlags`, `PagesFlags`, `allow_next`, comment-editing restriction, `increased_webhook_limit`) to that port in the API layer (`run_flags` at `gitvault-api-actions/src/lib.rs:79` is the template).
5. **Per-request memoisation** (legacy `memoizer.rb`) if flags are checked in hot paths; cache in-process with short TTL rather than memcached.
6. **Admin surface**: a `gitvault-admin` subcommand or stafftools endpoint to toggle flags, audit-logged (legacy audit-logs flag changes and `Feature` edits).
7. **User previews** (`Feature`/`FeatureEnrollment`) only if the GraphQL/web layer needs `toggleable_feature`; otherwise drop.

## 4. Dependencies

- configuration.md (flag source settings), audit-log.md (flag change audit events), enterprise-admin.md (toggle UI), caching.md (flag cache if any).
- GraphQL (`toggleable_feature` object) if previews are kept.
