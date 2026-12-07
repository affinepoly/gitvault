# Actions: self-hosted runners and job execution

The run engine behind the Actions API. The official open-source
[actions/runner](https://github.com/actions/runner) registers against a
GitVault instance, takes jobs from repository workflows, runs them,
uploads logs and reports results. Runs, jobs and steps are visible
through the REST endpoints of `gitvault-api-actions`.

Hosted runners, larger runners and runner scale sets are out of scope.

## Crates

| crate | role |
|---|---|
| `crates/domain/gitvault-workflows` | Workflow files without I/O: bounded YAML reader (no anchors or aliases, size, depth and node limits), `on:` triggers and filters, the expression language, matrix expansion, `permissions`, and the template tokens and step JSON the runner reads. |
| `crates/domain/gitvault-actions-engine` | The engine: runs, jobs and steps; runner registration, OAuth and broker sessions; job offers limited by labels and runner groups; job messages; job runtime tokens, job tokens (`GITHUB_TOKEN`) and OIDC ID tokens; logs; environment gates; cancel, re-run and approval; the run planner; secrets decryption keys. Ports: `EngineStore` (rows), `LogStore` (log blobs), `EngineHost` (the application). |
| `crates/api/gitvault-actions-service` | The HTTP endpoints the runner calls, and the path classifier the application dispatches on. |

## Protocol subset

The runner uses the "runner admin" flow (the server answers
`use_v2_flow: true`), the broker and the run service; logs go to the
results service. The legacy VSS pipelines APIs are not served.

| runner step | endpoint | credential |
|---|---|---|
| `config.sh`: tenant check | `POST /api/v3/actions/runner-registration` | `RemoteAuth` registration (or removal) token |
| `config.sh`: groups, name lookup | `GET /api/v3/{repos/<o>/<r>,orgs/<org>}/actions/{runner-groups,runners?name=}` | `RemoteAuth` registration token |
| `config.sh`: register | `POST /api/v3/actions/runners/register` (RSA public key, labels, group) | `RemoteAuth` registration token |
| `config.sh remove` | `DELETE /api/v3/.../actions/runners/<id>` | `RemoteAuth` removal token |
| access token | `POST /_services/actions/oauth2/token` (client assertion JWT, PS256 or RS256, signed by the runner's key) | the assertion |
| sessions, messages | `POST,DELETE /_services/actions/broker/session`, `GET .../broker/message` (50 s long poll), `POST .../broker/acknowledge` | runner access token (1 h) |
| jobs | `POST /_services/actions/run/{acquirejob,renewjob,completejob}` | runner access token |
| logs, step state | `POST /_services/actions/results/twirp/...` (signed blob URLs, metadata, step updates), `PUT /_services/actions/blobs/<path>?se=&sig=` | job runtime token; HMAC-signed URL for the blob |
| OIDC | `GET /_services/actions/oidc/token?api-version=2.0&audience=` | job runtime token |
| OIDC discovery | `GET /_services/token/.well-known/{openid-configuration,jwks}` | none |

The runner builds its API URLs from the host of the configured URL
without the port, so the instance must be reachable on the default port
of its scheme (or behind a proxy on it). `GITVAULT_ACTIONS_SERVICE_URL`
sets the base URL handed to runners; every URL in a message is built
from it, never from request or workflow data.

## Runs and jobs

- Workflow files are read from `.gitvault/workflows/` and
  `.github/workflows/` at the pushed commit (`*.yml`, `*.yaml`, not
  nested).
- Triggers: `push`, `pull_request` (and `pull_request_target`),
  `workflow_dispatch` with typed inputs. Branch, tag and path filters as
  GitHub documents them. `schedule` is parsed and validated but nothing
  schedules runs.
- Status follows the legacy check suite / check run values: a run is
  `queued`, then `in_progress` once a job starts, `waiting` while only
  environment gates hold it, `completed` with `success`, `failure`,
  `cancelled`, `skipped`, `timed_out` or `startup_failure` (an invalid
  workflow file on push). Fork pull request runs that need approval are
  `completed` / `action_required` until approved.
- `needs` with the GitHub `needs.<job>.result` / `outputs` semantics;
  `strategy.matrix` (include, exclude, `fromJSON` over server contexts)
  up to the matrix limit; `continue-on-error` and `timeout-minutes` at
  job level.
- Job `if:` is evaluated by the server with the `github`, `inputs`,
  `vars` and `needs` contexts and the status functions (`success()`,
  `failure()`, `always()`, `cancelled()`). Everything inside a job is the
  runner's: step `if:`, `env`, `run`, step names, `hashFiles`, job
  `outputs`, and the `steps`, `job`, `runner`, `env` and `secrets`
  contexts are sent as template tokens.
- Steps: `run:` steps. `uses:` steps, reusable workflows, job containers
  and service containers fail the job with a clear reason (action
  resolution needs a launch service this build does not have).
- A runner gets a job when it has every `runs-on` label (case
  insensitive) and may serve the repository: a repository runner serves
  only its repository; an organization runner serves the organization's
  repositories its runner group is visible to (selected repositories,
  public repositories only when the group allows them). Repository
  runners disabled by the organization get nothing.
- Offers lapse after 60 s if not acquired; a job whose runner stops
  renewing its lock (10 min) fails; a sweep runs every 15 s.
- Cancel tells the runner (`JobCancel`); force-cancel ends jobs at once.
  Re-run creates a new attempt; re-running failed jobs keeps the results
  of the others. Fork run approval releases a held run.

## Credentials

Every credential is an opaque random token stored only as a SHA-256
digest, with one purpose and an expiry:

| credential | lifetime | accepted for |
|---|---|---|
| registration token | 1 h | `RemoteAuth` registration endpoints of its owner |
| removal token | 1 h | `RemoteAuth` runner deletion of its owner |
| runner access token | 1 h | broker and run service, for that runner; revoked when the runner is deleted or an ephemeral runner finishes its job |
| job runtime token | until the job ends (bounded by its timeout, at most 24 h) | results service and OIDC requests of that job; revoked when the job ends |
| job token (`GITHUB_TOKEN`) | as the runtime token | the REST API and git for that one repository, with the job's permissions; issued through the application's token store and revoked when the job ends |

- Job permissions: the job's `permissions`, else the workflow's, else the
  repository default (restricted or permissive, GitHub's documented
  table). Runs from fork pull requests are capped at `read` and get no
  `id-token`, unless a non-public repository allows write tokens for
  forks.
- Secrets: repository, organization (visible to the repository) and
  environment secrets are opened only to build the message of a job that
  may receive them, and are sent as secret variables so the runner masks
  them. Runs from fork pull requests get none (public repositories never;
  other repositories only when they allow it). Fork pull requests from
  users without write access wait for approval before anything runs.
- OIDC ID tokens: ES256, key generated on first use and kept sealed with
  the secrets keyring; `sub` follows the repository's (or organization's)
  claim template; claims as GitHub documents them plus
  `runner_environment: self-hosted`. Issued only to jobs with
  `id-token: write`, for 5 minutes.
- Errors never contain token or secret values.

## Environments

Before a job with `environment:` starts: branch and tag policies (a
policy list that names nothing allows nothing; `protected_branches`
follows branch protection; `pull_request` runs, which run on the merge
ref, never pass a branch policy), wait timers, and required reviewers (with
self-review prevention). Reviews go through
`POST .../actions/runs/{run_id}/pending_deployments`; a rejection fails
the job. Environment secrets reach only jobs that passed the gates.

## Logs

Step and job logs are written through signed URLs to the `LogStore`:
files under `GITVAULT_ACTIONS_ROOT` (`jobs/<job>/job.log`,
`jobs/<job>/steps/<step>.log`; names come from ids only), or memory.
Blobs are capped at 64 MiB. The run logs download is a ZIP of the job and
step logs.

## Store ports for the MySQL adapter

`EngineStore` (`crates/domain/gitvault-actions-engine/src/store.rs`)
needs these tables; every save of a mutable row is a compare-and-swap on
its `version` column (`UPDATE ... WHERE id = ? AND version = ?`):

| table | rows |
|---|---|
| `actions_engine_workflows` | workflow id, repository, path (unique per repository), name, timestamps |
| `actions_engine_runs` | `RunRecord`: ids, repository, workflow, run number (per-workflow sequence), attempt, event, refs and shas, actors, status, conclusion, timestamps, pull request facts, trust flags, approval hold, plan id, event payload and inputs (JSON), failure reason, version |
| `actions_engine_jobs` | `JobRecord`: one row per job per attempt; plan, steps, outputs, gate and labels as JSON columns; runner reference; protocol ids (external id unique); assignment; lock; job token handle; version |
| `actions_engine_runners`, `actions_engine_runner_labels` | `RunnerRecord`: owner, group, OS, architecture, version, flags, RSA public key, OAuth client id (unique), last seen, busy job, version; name unique per owner (case-insensitive) |
| `actions_engine_runner_groups` | `RunnerGroup` per owner (the default group, id 1, is implied until edited) |
| `actions_engine_sessions` | one broker session per runner |
| `actions_engine_credentials` | digest (primary key), kind and subject, issuing user, expiry, revoked; never the token |
| `actions_engine_approvals` | deployment reviews per run |
| `actions_engine_keys` | name, sealed key (OIDC signing key, secrets decryption keys) sealed with the secrets keyring |
| sequences | run, job, runner, label, group, request and workflow ids; run numbers per workflow |

`LogStore` has a filesystem adapter already; an object-store adapter can
replace it.

## Not supported yet

- `uses:` actions (needs action resolution and download), reusable
  workflows, job and service containers.
- `concurrency` groups (parsed, not enforced), `schedule`,
  `workflow_run`, `repository_dispatch` and other events.
- Artifacts and caches written by jobs (the runner's artifact and cache
  services are not served).
- Step summaries are stored but not shown; annotations are not stored.
- Custom deployment protection rules (GitVault Apps) do not hold jobs.
- Live log streaming; logs are visible once uploaded.
- JIT runner configuration.
