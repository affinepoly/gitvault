# 11. Deployment, configuration, and secrets

Status: Proposed
Source analyzed: `/work/decoded/config/moda/` (76 files: per-environment `configuration/` for about 15 environments, and `secrets/` for 20 files), `config/kustomize/` (`base/`, and 10 `overlays/`), `config/secrets.yml`, `config/resqued/` (34 files), `config/moda/build_options.yaml`, and about 690 `ENV[...]` reads plus 110 `ENV.fetch` reads in `app/`, `lib/`, and `config/`. The repo has no Dockerfiles; `docker/` contains only `gh-base-image`.

## What the current design does

- **Configuration is spread across three mechanisms.** Environment variables are read at about 800 call sites. Per-environment YAML lives in `config/moda/configuration/` (for example `production/env.yml`, `production/repos.yml`, `production/background_jobs.yml`). Kubernetes manifests are generated with Kustomize, and the README says to run a build and commit the output.
- **Secrets are declared in the repo but valued elsewhere.** Each `config/moda/secrets/<env>/<env>.yml` lists secrets with metadata only: `kind`, `type`, `owner`, `persist_in_env`, and `externally_usable`. The file has no value fields. In `prod-cus-01`, 455 entries have `kind: latest_at_deployment_start` and `persist_in_env: true`. Types include `HMAC` (97), `credentials` (86), `config` (27), `mysql` (14), and `encryption_key` (12).
- **Secret values are not in the snapshot.** The actual values come from a store outside the repo, which is the intended design.
- **Policy is enforced by conftest.** `build_options.yaml` lists rules to ignore, such as missing readiness probes, missing preStop hooks, and high resource counts. The rules that remain are enforced on generated manifests.
- **Worker topology is configured per queue.** `config/resqued/` has one file per worker class (about 34), each choosing a deployment target (`-kube` or `-aqueduct`).
- **Many environments.** Overlays exist for production, proxima, review-lab, shadow-lab, gitauth-lab, azure-lab, and others.

## Problems

1. **Three sources for one setting.** A value can come from an environment variable, a YAML file, or a Kustomize patch, and the precedence is not written down in one place.
2. **About 800 raw environment reads.** Missing or misspelled variables fail at runtime, not at startup.
3. **Generated manifests are committed.** Reviewing a change means reviewing a large generated diff, and a hand edit to generated output is easy to lose.
4. **Secret metadata drifts from reality.** A secret can be removed from the store while its declaration remains, or the reverse, and nothing checks the two against each other.
5. **Overlay sprawl.** Ten overlays make it hard to know which configuration a given environment actually runs.
6. **No container build in the repo.** Image construction is outside the snapshot, so the Rust services need a build definition of their own.

## Decision

1. **One typed configuration per service.** Each Rust service has a `Config` struct, parsed once at startup from environment variables and an optional file, with the precedence written in the code. The loader fails fast: a missing or invalid value stops the process before it accepts traffic.
2. **No raw environment reads outside `Config`.** A lint (fundamental 05's `disallowed_methods` mechanism) bans `std::env::var` outside the config module.
3. **Secrets are references, not values.** Config holds a secret reference (name and version). The value is fetched at startup, or on rotation, from the external store. Values never appear in config files, environment dumps, logs (fundamental 09), or test fixtures.
4. **Secret declarations are checked against the store.** CI compares each service's declared secrets (its `secrets/<env>.yml`) with the store's inventory. A declared secret with no store entry fails the build. A store entry with no declaration is reported as drift.
5. **Secrets are rotated by version.** A secret reference carries a version or "latest at start". Rotation is a new version, and services pick it up on restart. Rust services support a reload signal for `HMAC` and `credentials` secrets so rotation does not need a deploy.
6. **Generated manifests are not committed.** Manifests are rendered in CI from the source configuration and applied from the rendered artifact. Reviewers review the source. The rendered output is attached to the build for audit, not checked in.
7. **Few environments, one template.** One base and a small number of overlays: `production`, `staging`, `shadow`, and `review`. Each overlay is a diff from the base, and the effective configuration of any environment is printed by a command.
8. **Each service ships its own container build.** One Dockerfile per service, from a minimal base, built in CI, with the binary statically linked where possible. The image has no shell and runs as a non-root user.
9. **Policy checks run on the rendered manifests.** The conftest rules from `build_options.yaml` are kept, and the ignore list is reviewed. A rule is only ignored with an owner and a reason.
10. **Strangler proxy deployment.** The proxy from fundamental 06 is deployed as its own service with a routing table in version control. Route changes are deployments, rolled out gradually with per-route traffic percentages, and rolled back by reverting the table.
11. **Rollout and rollback per service.** Each deploy is a canary by traffic percentage, gated on the error and latency signals from fundamental 09. A failing canary reverts automatically. Database migrations (fundamental 03) are deployed before the code that needs them, and are never rolled back.

## Consequences

- A misconfigured service refuses to start, instead of failing on the first request that reads a bad value.
- Rotation without a deploy is possible for some secret types, which needs the reload path tested (fundamental 10).
- Rendering manifests in CI moves the failure point earlier, but a bad render blocks every environment, so the renderer needs its own tests.
- Fewer overlays means some environment-specific behavior moves into config values, which must be typed and documented.
- Dropping the committed manifests removes a reviewable artifact, so the rendered output must be kept for audit.

## Open questions

1. **Which secret store?** The snapshot does not show it. The store decides how versions, reload, and the inventory check work.
2. **Which secrets are `latest_at_deployment_start`, and which need reload?** The 455 entries in `prod-cus-01` should be split by type before the policy in decision 5 is set.
3. **Overlay consolidation.** Ten overlays map to four environments in decision 7. Each overlay's purpose needs an owner to confirm the mapping.
4. **Ownership of the image build.** The `gh-base-image` in `docker/` may be shared. Confirm whether the Rust images use it or their own base.

## Depends on

- 03. Storage engine (migration ordering in deploys).
- 05. Concurrency (graceful shutdown during rollout).
- 06. API surface (strangler routing table).
- 09. Observability (canary gates).
- 10. Testing (reload and rollout tests).

## Next fundamental

12. Legacy adoption plan (how the existing repository is brought under the new process: what is kept, what is generated, and how the Ruby test suite becomes the parity oracle).
