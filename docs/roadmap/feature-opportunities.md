# Feature opportunities beyond parity

Status: Proposed (roadmap input, not scheduled)
Written: 2026-12-06, against `main` at `74b2b9d`.
Scope: new features worth building once the parity work in [`docs/parity/roadmap.md`](../parity/roadmap.md) makes the server real. Each idea is grounded in the legacy code (`/work/decoded`, `/work/frontend`), the rewrite's architecture (`docs/fundamentals/`), or both.
Out of scope (user decision): Copilot and every AI/LLM feature, Codespaces and cloud development environments, Spark. Nothing here proposes them.
Related: [ClickHouse analytics](clickhouse-analytics.md) already covers insights, traffic, audit search and streaming, security trends, the webhook delivery log, per-token API usage, Actions metering and package download stats. This document does not repeat those ideas. Where an idea touches them, it links there.

## How to read this

- **Evidence** cites legacy `file:line` (relative to `/work/decoded` or `/work/frontend`) and rewrite paths (relative to this repository).
- **Speculative** marks ideas that rest mainly on general product knowledge, not on code evidence.
- **Effort** uses the parity roadmap's scale for one engineer who knows the codebase:
  - S: up to 3 days
  - M: 1 to 2 weeks
  - L: 3 to 6 weeks
  - XL: more than 6 weeks
- Effort counts only the feature itself. It assumes the parity work it depends on is done: persistence wiring (parity 2.1), the action catalogue (1.1) and mounted endpoint crates (2.4).
- Legacy flag names are given so that whoever ports a domain can see where legacy stopped. The flags themselves are not ported (see `docs/parity/backend/feature-flags.md`).

## Summary: top 10 recommendations

| # | Feature | User value | Effort | Depends on | Why now |
|---|---|---|---|---|---|
| 1 | [Atomic multi-ref updates (`UpdateRefs`)](#21-atomic-multi-ref-updates) | `git push --atomic`, merges and stacks update several refs all-or-nothing. A batch ref API for tooling. | M | parity 2.1 | `push.rs` applies the refs of an atomic push one at a time. Legacy's batch ref service was left as stubs. This is the enabler for #6 and the merge queue. Cheapest to add while `UpdateRefService` has a single caller pattern. |
| 2 | [Compare-and-swap ref writes over the API](#22-compare-and-swap-writes-over-the-api) | Tools can say "move `main` only if it is still at X" and avoid lost updates. | S | none | The service already does CAS internally. The API reads the current oid itself and throws the client's intent away. Legacy explicitly rejects `If-Match` on writes. |
| 3 | [Ref history and recovery](#25-ref-history-and-recovery) | Restore a deleted branch or undo a force push from the UI, API or CLI, with an audit trail. | M | parity 2.1, schema change | `ref_history` is written in the same transaction as every ref move, so the data is already complete. Legacy has a UI-only restore for deletions and nothing for force pushes. |
| 4 | [Resumable repository event stream](#61-resumable-repository-event-stream) | Integrations and the web UI follow a repository in order, resume after a disconnect, and never miss an event. | M | parity 2.1, outbox producers for more domains | The outbox already has per-repository ordering and stable event ids. Legacy's Events API is capped at 300 events and polling. |
| 5 | [Reliable webhooks: ordering, retries, replay](#62-reliable-webhooks-ordering-retries-and-replay) | Receivers get events in order per repository, failed deliveries retry on their own, and an outage can be replayed from a point in time. | M | TLS sender (parity 3.2) | The webhook consumer already runs on the outbox. Failed HTTP attempts are only recorded today, as in legacy's "redeliver by hand" contract. |
| 6 | [Rule what-if and impact preview](#24-rule-what-if-and-impact-preview) | Before a ruleset is enabled, see which recent pushes it would have blocked, and ask "would this push pass?" from CI. | S (endpoint) to M (replay) | parity 2.4 (protection crate) | `UpdateRefService::evaluate_rules` and the push dry run already exist. Rulesets are pure functions over facts. |
| 7 | [First-class stacked pull requests](#11-first-class-stacked-pull-requests) | Review and merge a chain of dependent PRs. Merging the bottom PR retargets and rebases the rest. | L | #1, pulls persistence | Legacy shipped stacks as a gated preview with TODOs at the merge, auto-merge and rebase steps. The rewrite's single write path removes the hardest part. |
| 8 | [Single-binary appliance mode](#41-single-binary-appliance-mode) | One process, one container and one config give a working self-hosted instance: API, git HTTP/SSH, worker and migrations. | L | parity 2.1, 3.1 | Legacy needs about 56 Procfile services and external daemons. The rewrite is already Rust with typed config, so packaging is the remaining step. |
| 9 | [Generic OpenID Connect sign-in](#36-generic-openid-connect-sign-in) | Self-hosted instances sign in through Keycloak, Okta, Entra, Google or Authentik without SAML. | M | users/sessions persistence | Legacy instance auth offers only built-in, LDAP, SAML and CAS. Its enterprise OIDC provider is limited to one vendor. |
| 10 | [Workload identity federation](#31-workload-identity-federation) | CI systems and clouds exchange their own OIDC token for a short-lived, narrowed GitVault token, with no stored secrets. | M to L | parity 1.1, apps persistence | Legacy started this (trust policies, a settings page) but the evaluation raises `NotImplementedError`. The rewrite's "credentials only narrow" rule (fundamental 07) is exactly the model it needs. |

---

## 1. Code review and pull requests

### 1.1 First-class stacked pull requests

**Problem.** Teams that split work into small dependent PRs (A on `main`, B on A, C on B) have to retarget and rebase by hand after each merge. When one does it wrong, a review is lost, or B is merged into A's branch instead of `main`.

**Proposal.**
- **Data model.**
  - `pull_request_stacks (repository_id, id, number, base_ref, created_by, created_at)`.
  - `pull_request_stack_entries (repository_id, stack_id, pull_request_id, position)`.
  - The repository id is the shard key (fundamental 02).
- **Endpoints.** Keep legacy's shapes so clients that used the preview keep working:
  - `GET/POST /repos/{owner}/{repo}/stacks`
  - `GET /repos/{owner}/{repo}/stacks/{number}`
  - `POST .../stacks/{number}/add`
  - `POST .../stacks/{number}/unstack`
- **Endpoints legacy never had:**
  - `POST .../stacks/{number}/rebase`: restack every entry onto its new parent with `git merge-tree`/`replay`.
  - `POST .../stacks/{number}/merge`: merge the stack up to entry N as one operation.
- **Merge semantics.**
  - Merging the stack up to entry N is one `UpdateRefs` command (2.1). It moves the base branch, then retargets and rebases the remaining heads.
  - It is all-or-nothing: if any CAS or rule fails, nothing moves.
  - Each PR gets its own rule evaluation (`WriteOrigin::PullRequestMerge` per entry) before the batch is attempted.
- **UI.**
  - A stack navigator on the PR page: the entries, each entry's review state, and "merge up to here".
  - Interdiffs per entry (see 1.2).

**Evidence.**
- The REST API is gated twice:
  - `app/api/pull_request_stacks.rb:14` returns 404 unless `PullRequests::Stacks.rest_api_enabled?`;
  - that requires the `pull_request_stacks_rest_api` flag, default false (`packages/pull_requests/app/models/pull_requests/stacks.rb:55`).
- Enablement is tied to merge-queue cohort flags (`stacks.rb:60-74`: `pull_request_stacks_mq_allowlist`, `_mq_squash`, `_mq_no_squash`).
- Unfinished merge path:
  - `packages/pull_requests/app/lib/pull_requests/stacks/merging/perform_merge.rb:288`: "TODO: Implement per-PR rule suite finalization".
  - `stacks/merging/add_to_auto_merge.rb:87`: "Migrate ... once the data model supports stacks".
  - `app/jobs/auto_merge_job.rb:185` and `controllers/pull_requests/page_data/mutations_controller.rb:153`: "TODO: make stack aware".
  - `merge/rules.rb:177`: "update to return correct merge method for stacked PRs".
- No rebase API:
  - `app/api/app/stacked_pull_requests_helper.rb:29`: "TODO: Reference the stacks rebase API when we introduce one";
  - instead the helper blocks synchronous merges and branch updates of stacked PRs (`:9-11`, `:16-17`).
- Rewrite: the 5 stack routes are listed as missing in `docs/parity/rest/pulls-reviews.md:46-50`.

**Architecture fit.**
- `gitvault-pulls` gains a `stacks` module with a port and an in-memory adapter.
- Merging goes through `UpdateRefs` (2.1), so the stack merge is one git transaction and one database transaction. History and outbox rows are written for every ref.
- Rebase uses the `gitvault-git` `merge` adapter, which already drives `merge-tree`.
- Outbox: one `ref.updated` row per moved ref, plus a new `pull_request.stack_changed` event for notifications and webhooks.

**Effort.** L.

**Risks.**
- Rebase conflicts in the middle of a stack need a clear partial state: stop at the first conflict and leave the entries above it untouched.
- Squash merges change the oids that upper entries are based on. Restacking must use `--onto` semantics.
- Legacy entangled stacks with the merge queue. Ship stacks without the queue first.

**Open questions.**
- Should a stack be an explicit object (as in legacy) or derived from base/head chains? Explicit is easier to reason about and matches the legacy API.
- Do reviews carry over to an entry after a restack whose range-diff is empty (1.2)?

### 1.2 Range-diff review: "what changed since my last review"

**Problem.** After a rebase or force push, a PR's "compare" link shows old head to new head. That diff includes every upstream change pulled in by the rebase. Reviewers re-read the whole PR or miss the real change.

**Proposal.**
- `GET /repos/{owner}/{repo}/pulls/{n}/interdiff?from={old_head}&to={new_head}` returns the output of `git range-diff old_base..old_head new_base..new_head`. It is grouped per commit pair (matched, added, dropped, modified), with a per-file diff of the patch changes.
- The PR timeline's force-push event links to it.
- The review page offers "changes since your last review", using legacy's last-seen revision record.
- If a range-diff shows no patch changes, the UI can mark the force push as a "pure rebase".

**Evidence.**
- Legacy keeps per-user last-seen revisions: `packages/pull_requests/app/models/last_seen_pull_request_revision.rb`.
- Even the ahead/behind view for force pushes is behind a flag that defaults to false:
  - `pushes_forced_ahead_behind` (`app/controllers/concerns/repos/activity_view_dependency.rb:132`).
  - The activity types already distinguish `force_push` (`:42`).
- The legacy PR composer shows a "Change diffs are coming soon." placeholder (`/work/frontend/packages/pull-request-composer/ComposerTabs.tsx:31`).
- Speculative on demand: no legacy code computes a range-diff.

**Architecture fit.**
- `gitvault-git` shells out to the git CLI already (`compare.rs`, `merge.rs`), so `git range-diff` is one more adapter function behind a `RangeDiff` port, run on the blocking pool (fundamental 05).
- The `before` oid of every force push is in the `ref.updated` outbox payload and in `ref_history`, so old heads are never lost.

**Effort.** M.

**Risks.**
- `range-diff` cost grows with commit count. Cap the number of commits and fall back to a plain compare.
- Old heads can be garbage collected unless kept alive. Keep `refs/pull/{n}/heads/{seq}` hidden refs, which is also what 2.5 needs.

**Open questions.** Should hidden revision refs be kept for the life of the PR, or for N days after close?

### 1.3 Push to review (create or update a PR from `git push`)

**Problem.** Opening a PR needs a browser or a separate CLI. Gerrit and AGit-style workflows (`git push origin HEAD:refs/for/main -o topic=x`) let a developer open or update a review with nothing but git.

**Proposal.**
- Advertise the `push-options` capability.
- Support these options:
  - `-o pr.create`, `-o pr.title=...`, `-o pr.draft`, `-o pr.base=main` on a normal branch push;
  - `-o pr.merge_when_ready` (auto-merge);
  - `-o ci.skip`, passed through to check suites.
- Optionally support a magic namespace, `refs/for/<base>[/<topic>]`, that never creates a real ref. The server creates or updates `refs/heads/<user>/<topic>` (configurable), then the PR.
- The `report-status` remote message prints the PR URL.

**Evidence.**
- The rewrite parses push options but does not advertise them:
  - `crates/adapters/gitvault-git-transport/src/transport.rs:45-48`: "Push options are not advertised: nothing consumes them yet";
  - parsing is in `receive.rs:96-135`.
- Legacy forwards push options only into analytics events:
  - `lib/git_auth/commit_refs.rb:274`;
  - `packages/repositories/app/jobs/hydro_repositories_on_push_job.rb:212`;
  - `packages/gists/app/jobs/gist_push_job.rb:20`, where the argument is ignored as `_push_options`.

**Architecture fit.**
- `gitvault-git-http` `push.rs` already runs every ref through `UpdateRefService` with a dry run.
- Push options become a field on the push request. After the ref commits, a `PushOptions` value goes into the `ref.updated` outbox payload as an optional field, which is allowed without a schema version bump (`gitvault-core/src/outbox.rs:21-26`).
- A `pulls` outbox consumer creates or updates the PR. That keeps PR creation out of the push transaction, and it is retried idempotently by event id.

**Effort.** M. Advertising options and carrying them in the outbox is S.

**Risks.**
- PR creation happens after the push succeeds, so the PR URL in the push output must come from a synchronous path or be a "will be created" link. Prefer a synchronous create for `pr.create` and keep the consumer for retries.

**Open questions.**
- Should `refs/for/*` exist at all, or only options on normal pushes? It is a familiar Gerrit/AGit convention, but it adds a ref namespace rule.

---

## 2. Merge, refs and CI

### 2.1 Atomic multi-ref updates

**Problem.** Several flows must move more than one ref together:
- `git push --atomic`;
- PR merge with branch deletion;
- stack merges (1.1);
- merge queue batches (2.3);
- release tooling that moves a branch and creates a tag.

Today each ref is a separate `UpdateRef`. A failure in the middle leaves some refs moved.

**Proposal.**
- **Core command.** `UpdateRefs { repo, updates: Vec<RefChange>, origin }`.
- **Authorization and rules.** Authorize and evaluate rules per ref, then run pre-receive hooks once for the batch.
- **Git write.** Apply all changes in one `git update-ref --stdin` transaction (`start` / `prepare` / `commit`, every line with its expected old value).
- **Database write.** Write every history row and outbox row in one transaction.
- **API.**
  - `POST /repos/{owner}/{repo}/git/refs/batch` takes `{updates: [{ref, sha, expected_sha?}], atomic: true}`.
  - It returns per-ref results, or one 409 naming the ref that moved.
- **Push path.** `gitvault-git-http` uses `UpdateRefs` for atomic pushes.

**Evidence.**
- Rewrite: `crates/api/gitvault-git-http/src/push.rs:1-21` dry-runs every ref and refuses an atomic push if any ref is denied. Step 6 then applies each update through its own `UpdateRefService` call, so a CAS failure on ref 3 of 5 cannot roll back refs 1-2.
- Legacy started a batch ref service and left it unfinished:
  - `packages/pull_requests/app/lib/pull_requests/batch_ref_update/command.rb:19, 25, 55`: "TODO: Implement me." on mark-processing, delete-processing and failure dispatch;
  - `:31`: "TODO: Bot actor for these ref updates";
  - `git_systems/batch_write_refs/failure_reason.rb:10`: "will become exhaustive once we build out the batch ref updating service";
  - `merge_commit/batch_ref_updates/processor.rb:132`: "how can we ensure it's idempotent against already updated refs?".

**Architecture fit.**
- This is fundamental 01 generalized from one ref to N refs in one repository. It stays one transaction on one shard, because all refs share the `RepoId` (fundamental 02, decision 4).
- The per-repository push lock (fundamental 05, decision 5) already serializes writers, and the reconciler handles a failed DB commit after the git commit exactly as it does for one ref.
- `RefStore` gains `compare_and_swap_many`. The in-memory adapter implements it, so service tests stay database-free (fundamental 10).

**Effort.** M.

**Risks.**
- Hook and rule semantics for a batch: legacy runs hooks per ref. Keep per-ref decisions and one combined refusal message.
- Large batches (thousands of tags) need a cap and streaming history inserts.

**Open questions.** Should the outbox gain a `batch_id` so consumers can treat a batch as one event? It would help notifications. Webhooks can stay per ref for compatibility.

### 2.2 Compare-and-swap writes over the API

**Problem.** `PATCH /repos/{owner}/{repo}/git/refs/{ref}` takes `{sha, force}`. A tool that read `main` at X and wants to move it to Y cannot say "only if it is still X". Two bots racing on a release branch can silently overwrite each other with `force: true`.

The same gap exists for issue and PR bodies: two editors overwrite each other.

**Proposal.**
- **Refs.**
  - Accept an optional `expected_sha` in the body, or `If-Match: "<sha>"`, on ref update and delete.
  - A mismatch returns `409 Conflict` with the current sha.
  - Without the field, behaviour is unchanged (legacy parity).
- **Later: other resources.** Accept `If-Match` with the resource ETag on `PATCH` of issues, PR bodies, comments and release notes. A mismatch returns `412 Precondition Failed`.

**Evidence.**
- The rewrite's update handler reads the current ref and passes that as `expected_old` (`crates/api/gitvault-api/src/refs.rs:285-321`). The CAS protects only the window inside the server. A `RefMoved` error becomes a generic 422 "Reference cannot be updated".
- Legacy rejects conditional headers on every unsafe request: `app/api/middleware/conditional_request_header.rb:26` checks `HTTP_IF_MATCH`, and `:37` returns "Conditional request headers are not allowed in unsafe requests unless supported by the endpoint". No endpoint opted in.
- The rewrite ported that middleware (`crates/api/gitvault-api/src/platform/conditional.rs`, `reject_unsafe_conditionals`). It needs an allow-list per route.

**Architecture fit.**
- `UpdateRef.expected_old` already exists (`crates/core/gitvault-core/src/refs.rs:148-157`). The handler passes the client's value instead of the value it read.
- `GitError::RefMoved` maps to `ErrorKind::Conflict` (fundamental 04), so the 409 needs no new error type.

**Effort.** S for refs. M for issues/PRs/comments, which need ETags computed from `updated_at` plus a version column.

**Risks.** Few. Keep the legacy 422 for requests without the new field, so the parity tests stay green.

**Open questions.** Should the header form (`If-Match`) or the body field be canonical? Supporting both is cheap.

### 2.3 Native merge queue, with the modes legacy never finished

**Problem.** Busy branches with required checks spend CI and human time on "update branch, wait, someone else merged, repeat". Legacy has a merge queue. The rewrite fails it closed: the `merge_queue` rule always refuses.

**Proposal.**
- **Part of parity.** Build the queue on the rewrite's primitives: a queue table per (repository, branch), and speculative merge groups as hidden refs (`refs/heads/gitvault-mq/...`). Checks run on the group refs, and `UpdateRefs` (2.1) fast-forwards the base branch to the group tip under CAS.
- **New beyond legacy.**
  1. A fast-forward mode that keeps PR commits unchanged on the base branch.
  2. A deploy-then-merge mode: the group must reach a successful deployment before the base moves.
  3. An emergency "jump the queue" path with a mandatory audit reason.
  4. Queue lag and throughput on the ops console (4.2).
- **API.** `GET/POST/DELETE /repos/{owner}/{repo}/merge-queue/{branch}/entries`. The webhook `merge_group` event keeps the legacy shape.

**Evidence.**
- The rewrite fails closed:
  - `crates/core/gitvault-core/src/rulesets/mod.rs:641` ("Fail closed: no merge queue data");
  - `crates/domain/gitvault-pulls/src/mergeability.rs:99-102,132`.
- In legacy, the modes this proposes were still behind flags:
  - `merge_queue_fast_forward` (`packages/pull_requests/app/models/merge_queues/decision_engine.rb:534`);
  - `merge_queue_deploy_then_merge`, default false (`packages/branch_protections/app/models/protected_branch.rb:1538`);
  - experiments such as `merge_queue_squash_commit_experiment` and `merge_queue_parallel_merge_commit_base_fallback`;
  - and a `merge_queue_emergency_shut_off` switch.

**Architecture fit.**
- The queue is a domain state machine in `gitvault-pulls`, a pure decision engine with ports.
- Group creation and the final move are `UpdateRefs` calls. Check results arrive through the existing `StatusCheckOracle` (`gitvault-checks`).
- Queue progress is driven by outbox events (`check_suite.completed`, `ref.updated`), with no polling job.
- Per-repository ordering on the outbox (fundamental 08, decision 3) gives the queue a consistent view of events.

**Effort.** L for the parity queue. The fast-forward and deploy-then-merge modes are M on top.

**Risks.**
- The queue is a classic place for subtle races. Write it as a pure state machine with property tests over event orderings (fundamental 10).
- Billing gates it in legacy (`crates/domain/gitvault-billing/src/plan.rs:95,127`). Decide the self-hosted entitlement.

**Open questions.** Should parity cover only the legacy modes first, or ship fast-forward from day one? It is simpler than the merge-commit mode.

### 2.4 Rule what-if and impact preview

**Problem.** Admins enable rulesets blind. Legacy's "evaluate" enforcement records results only for future pushes, so it takes days to learn whether a rule would break the release process. CI cannot ask "would this ref update be allowed?" without trying it.

**Proposal.**
1. **`POST /repos/{owner}/{repo}/rules/evaluate`** takes `{ref, before, after, actor?}`. It returns the rule suite: every ruleset and classic protection, the rules that failed, the bypass that applies, and messages. This uses the server's facts (ancestry, merge commits, commit metadata).
   - An admin may evaluate as another actor.
   - Anyone may evaluate as themselves.
2. **Retroactive preview.** `POST /repos/{owner}/{repo}/rulesets/preview` takes a candidate ruleset body (not saved) and a window (for example 30 days). It replays `ref_history` rows in the window through the pure rule evaluation and returns which pushes it would have blocked, by actor and rule. Org and enterprise rulesets fan out over their target repositories as a background job with a result page.

**Evidence.**
- Rewrite:
  - `UpdateRefService::evaluate_rules` (`crates/core/gitvault-core/src/service.rs:195`) evaluates without writing, and pull request mergeability already uses it.
  - The push path runs a full dry run through `UpdateRefService` before migrating objects (`crates/api/gitvault-git-http/src/push.rs:7-11`).
  - Rule evaluation reads only the git facts it needs (`service.rs:219-230`, `rulesets::needed_facts`).
- Legacy has evaluate mode (`packages/rule_engine/app/public/rule_engine/ruleset_base.rb:18`) and rule insights (`rule_engine/results/supports_insights.rb`), both forward-looking only. Legacy has no hypothetical endpoint.

**Architecture fit.**
- Rules are a pure function of (ruleset, facts, actor) in `gitvault-core::rulesets`, so replay is a loop.
- `ref_history` holds `before`/`after` for every move (`schemas/repositories_pushes/0001_ref_history_and_outbox.sql`). It needs the actor (see 2.5) to replay bypass decisions correctly.

**Effort.** S for the single-update endpoint. M for the retroactive preview with the org fan-out job.

**Risks.**
- Replaying commit-metadata rules over a long window is git-heavy. Cap the commits per push and the window.
- The preview must be clearly labelled as approximate when facts have changed since the push (for example, a status check result that came later).

**Open questions.** Should a preview result be attached to the ruleset's audit entry when the admin then enables it?

### 2.5 Ref history and recovery

**Problem.** A deleted branch or a force push that drops someone's commits is a common, stressful support ticket. Legacy's repository activity page can recreate a deleted branch, but only in the web UI, only for deletions, and only while the objects survive. Nothing undoes a force push, and there is no API.

**Proposal.**
- **API.**
  - `GET /repos/{owner}/{repo}/activity/refs?ref=&actor=&type=force_push|deletion|creation|update` returns paged `ref_history` entries with actor, origin (push, API, PR merge, queue) and before/after.
  - `POST /repos/{owner}/{repo}/activity/refs/{id}/restore` moves the ref back to `before` through `UpdateRefService`, with `expected_old = after` (2.2). It recreates the ref if it was deleted.
- **Object retention.** Every forced or deleting update writes a hidden keep-alive ref, `refs/gitvault/restore/{history_id}`, in the same `UpdateRefs` batch. A retention job (configurable, default 30 days) removes these refs after the window, so maintenance can reclaim the objects.
- **UI.** An activity page with a "Restore" action on deletions and force pushes, plus a CLI subcommand for admins.

**Evidence.**
- Legacy UI-only restore:
  - `app/controllers/concerns/repos/activity_view_dependency.rb:146-149` builds a `restore_url` that is a create-branch POST;
  - `:166-182` finds restore oids only for deleted refs.
- The PR "restore head branch" mutation covers one special case: `app/platform/mutations/restore_pull_request_head_ref.rb`.
- Rewrite: `ref_history` is written in the same transaction as each move (fundamental 01, decision 3). Its schema lacks the actor and the origin: `schemas/repositories_pushes/0001_ref_history_and_outbox.sql:5-14`.

**Architecture fit.**
- Restore is an ordinary `UpdateRef`, so authorization, rulesets (a restore onto a protected branch still needs bypass), hooks, history and outbox all apply with no special path.
- Keep-alive refs are part of the same atomic batch (2.1), so a forced update can never commit without its recovery ref.

**Effort.** M. There is an S prerequisite: add `actor_id` and `origin` to `ref_history`.

**Risks.**
- Keep-alive refs hold objects longer. Count them in the repository's disk usage and exclude them from advertisement (`hiderefs`).
- Restore after a later push must not clobber newer work. The CAS on `after` makes the restore fail with 409 instead.

**Open questions.** Should a restore be allowed for non-admins on their own branches? A safe default is anyone with write access on unprotected refs.

### 2.6 Preview deployments for pull requests (speculative)

**Problem.** Reviewing a docs or front-end change means checking out the branch locally.

**Proposal.**
- Pages (and Actions environments) can publish a per-PR preview at `pr-{n}.{repo}.pages.{host}`.
- A `deployment` record with `environment = "preview/pr-{n}"` and a status link on the PR.
- The preview is torn down when the PR closes, from the `pull_request.closed` outbox event.

**Evidence.**
- Legacy started this behind `pages_preview_deployments` (`app/api/repository_pages.rb:529, 676, 744`), which accepts a `preview` field only when the flag is on.
- The rewrite ports Pages with `PagesFlags` as caller-provided data (`crates/domain/gitvault-pages/src/settings.rs:96-98`).

**Architecture fit.** It needs the Pages serving path (not built yet) and the deployments domain in `gitvault-checks`. Teardown is an outbox consumer.

**Effort.** M once Pages serving exists. Marked speculative because the serving infrastructure is not designed yet.

**Risks.** Hosting untrusted PR content on a shared domain. Previews from forks must be opt-in and isolated on their own origin.

---

## 3. Security and identity

### 3.1 Workload identity federation

**Problem.** CI systems, clouds and internal services that call GitVault keep long-lived PATs or app private keys as secrets. Those secrets leak and are rarely rotated.

**Proposal.**
- **Trust policies.** An app (or org) defines policies: issuer, audience, and claim conditions with operators `eq`, `matches`, `any_of`, `all_of` over the claims `iss`, `aud`, `sub`, `repository`, `ref` and so on. Each policy also names the permissions to grant, which can only be a subset of the app installation's permissions.
- **Endpoint.** `POST /apps/{app}/installations/{id}/federated-token` takes `{subject_token, subject_token_type}`.
  - The server checks the token against the issuer's JWKS (cached).
  - It evaluates the policy.
  - It issues an installation token that lives at most 1 hour, narrowed to the policy's repositories and permissions.
- **UI.** The legacy settings page shape: policy list, editor and test-a-token dry run.
- **Audit.** Every exchange is audited with the policy id and a hash of the subject.

**Evidence.**
- Legacy has the model and rule shapes: `packages/apps/app/models/federated_credential/trust_policy.rb`, and `trust_policy_claims_rule.rb:17-25` (allowed operators per claim).
- Evaluation is not built: `trust_policy_claims_rule.rb:39` raises `NotImplementedError, "TrustPolicyClaimsRule evaluation is not yet implemented"`.
- The settings controller is gated by `integration_wif` and returns placeholder payloads: `app/controllers/orgs/workload_federation_policies_controller.rb:6,26` (`{ someField: "" }`).
- Routes: `config/routes.rb:3686-3688`.

**Architecture fit.**
- This is fundamental 07, decision 5, made into a product: the effective permission is the installation grant ∩ the policy grant ∩ request constraints. `CredentialAuthorizer` already computes intersections (`crates/core/gitvault-core/src/auth.rs:320+`).
- Policies are pure data evaluated by a pure function, so they are property-testable: a policy never widens access.
- `gitvault-apps` already mints installation tokens. Exchange is another constructor for the same principal type.
- JWKS fetching needs the TLS client from parity 3.2.

**Effort.** M for the exchange and policy evaluation. L with the UI and a JWKS cache that respects key rotation.

**Risks.**
- Claim-matching mistakes, such as a `repository` pattern that matches too much, grant access to other tenants' workloads. Require an exact `iss` and `aud`, offer a dry-run tester, and refuse wildcard-only patterns.
- An issuer outage blocks token exchange. Cache JWKS with a bounded staleness.

**Open questions.**
- Org-level policies, or app-level only (as in legacy)? App-level is simpler and matches the installation model.
- Should GitVault Actions OIDC tokens be accepted by a GitVault instance itself, for cross-repository automation?

### 3.2 Ref-scoped credentials

**Problem.** A deploy key or a CI token that only needs to push tags `v*`, or one release branch, today gets write access to every ref in the repository. Rulesets with bypass lists can approximate this, but they are configured per repository by admins, not per credential.

**Proposal.**
- Fine-grained tokens, deploy keys and installation tokens can carry an optional `ref_patterns` restriction, for example `["refs/tags/v*", "refs/heads/release/*"]`.
- The restriction applies to `WriteRef` only. Reads stay repository-wide.
- **UI.** A "Limit to refs" field when creating a token or deploy key.
- **API.** A `ref_patterns` field on token and deploy key create, shown in the token's metadata.

**Evidence.**
- Speculative on demand: no legacy code scopes a credential to refs.
- The rewrite makes it cheap. Every ref write passes through one function that has the ref name (`UpdateRefService::update_ref`, `crates/core/gitvault-core/src/service.rs:87`), and the grant is on the principal (`principal.grant()`, `:157`).
- Today `Authorizer::decide(principal, action, repo)` has no ref argument (`auth.rs:283`).

**Architecture fit.**
- Add a narrowing step after `authorize` in `update_ref`: if the grant has `ref_patterns`, the ref must match one of them. Because credentials only narrow, this is a pure extra deny.
- `gitvault-git-http` push already routes every ref through the service, so pushes get the check for free.

**Effort.** M (data model in `gitvault-auth` and `gitvault-keys`, UI and API fields, tests).

**Risks.** Users may expect it to restrict reads too. The UI must say "write only".

**Open questions.** Should the pattern syntax be the same as ruleset `ref_name` conditions (fnmatch with `~DEFAULT_BRANCH`)? Reusing it avoids a second dialect.

### 3.3 Access explainer

**Problem.** "Why can't this bot push?" and "Why can this contractor see that repository?" are hard to answer. In legacy the answer is spread over many authorizers, abilities, team inheritance, token scopes, SSO and IP allow lists.

**Proposal.**
- `GET /repos/{owner}/{repo}/access/explain?actor={login|app}&action={action}` (admin only) returns:
  - the decision;
  - each layer's contribution: user role and its source (direct, team, org base role, enterprise), credential grant, SSO, IP allow list, ruleset or protection for ref actions;
  - the first layer that denied.
- `GET /user/access/explain?...` lets users explain their own current token.
- **UI.** A "Check access" panel in repository settings, people view.

**Evidence.**
- Fundamental 07, decision 1 specifies `Decision::Deny { reason }`. The code has a bare `Deny` (`crates/core/gitvault-core/src/auth.rs:276-279`).
- Legacy exposes only the user layer: GraphQL `PermissionSource` (`app/platform/objects/permission_source.rb`). It has no credential or constraint layers, because those live in separate authorizers (fundamental 07, "What the current design does").

**Architecture fit.**
- `authorize` is pure, so an explain mode is the same function returning a trace instead of a bit.
- The decision audit in fundamental 07, decision 11 needs the same reasons. Build them once.

**Effort.** M. Adding `DenyReason` to `Decision` is S, and is listed in the quick wins.

**Risks.** Explaining private-resource denials to non-admins can leak existence. Keep fundamental 07, decision 9 (`NotFound` masking) for anyone who cannot see the resource.

**Open questions.** Should explain cover org and enterprise actions in the first version, or repositories only?

### 3.4 Least-privilege advisor for tokens and apps

**Problem.** Tokens and apps are created with broad permissions "to be safe", and nobody narrows them later.

**Proposal.**
- Record, per credential, the set of `(action, repository)` pairs that were actually allowed or denied over a rolling window.
- The token settings page shows "used in the last 30 days: contents:read on 3 repositories; never used: issues:write, administration:write", with a one-click "narrow to used permissions" that creates the reduced grant.
- The same view per app installation, for org admins.

**Evidence.**
- Fundamental 07, decision 11 already requires each decision to be recorded with principal, action and subject (allows sampled, denies complete).
- Fundamental 09, decision 10 counts decisions by action and outcome.
- Speculative on demand: legacy has nothing comparable.

**Architecture fit.**
- A small per-credential bitmap table updated from the decision stream (`credential_id, action, repo_id, last_used_at`), written asynchronously from a bounded buffer, never in the request path.
- This differs from ClickHouse feature 8 (API usage per token), which counts requests and errors. This one needs only the distinct action set and works on MySQL alone.

**Effort.** M.

**Risks.**
- Sampling allows hides rarely used permissions. Record the first use of each (action, repo) per day without sampling.
- "Narrow" must create a new grant version, not edit the token in place.

### 3.5 Asymmetric webhook signatures

**Problem.** HMAC webhook signatures need a shared secret per hook. Receivers must store it, rotating it is manual, and a receiver can forge deliveries to itself.

**Proposal.**
- Sign every delivery with an instance-wide Ed25519 key as well: `X-GitVault-Signature-Ed25519: keyid=...,sig=...` over the timestamp and the body.
- Publish the public keys at `GET /meta/webhook-keys`, with overlapping rotation.
- Keep HMAC as the default for compatibility.

**Evidence.**
- Legacy started public-key signing behind `public_key_webhook_signing`, default false (`packages/webhooks/app/models/hook/delivery_system.rb:929-937`). It threads `needs_public_key_signature` through redelivery (`docs/parity/backend/webhook-delivery.md`, the `redeliver` description).
- The rewrite has `crates/domain/gitvault-webhooks/src/signature.rs` for HMAC.

**Architecture fit.**
- Signing is a pure function in `gitvault-webhooks`. The private key is a secret reference (fundamental 11, decision 3) with reload on rotation (decision 5).
- `/meta` is already a crate (`gitvault-api-meta`).

**Effort.** S to M.

**Risks.** Key compromise affects all hooks at once. Keep the rotation tooling ready before launch.

### 3.6 Generic OpenID Connect sign-in

**Problem.** Self-hosted operators increasingly run an OIDC identity provider (Keycloak, Authentik, Okta, Entra, Google Workspace) and do not want SAML or LDAP.

**Proposal.**
- An instance auth mode `oidc`: authorization code flow with PKCE, discovery from the issuer URL, and configurable claim mapping (login, email, display name, groups).
- Optional just-in-time provisioning, and group-to-team sync through the existing SSO group model.
- Configured through typed config (fundamental 11), with the client secret as a secret reference.
- The same provider can back enterprise SSO for the multi-tenant case.

**Evidence.**
- Legacy instance auth modes are `default`, `ldap`, `saml`, `cas` and the GitVault OAuth connector (`lib/github/authentication/{default,ldap,saml,cas,github_oauth}.rb`), with no generic OIDC.
- The enterprise OIDC provider allows one vendor: `packages/external_identities/app/models/business/oidc_provider.rb:18-20` (`enum :oidc_provider, { azure: 1 }`).
- The rewrite's `gitvault-sso` covers SAML only (`crates/domain/gitvault-sso/src/provider.rs:1-11`).

**Architecture fit.**
- A new authenticator that produces the same `Principal`. Fundamental 07, decision 4 says adding a credential type means adding an authenticator.
- Group sync reuses `gitvault-sso` `group.rs` and `provisioning.rs`.

**Effort.** M.

**Risks.** Account linking by email can take over accounts if the IdP does not verify emails. Link by `(iss, sub)`, and require `email_verified` for the first link.

**Open questions.** Should OIDC replace LDAP as the recommended mode for new installs?

---

## 4. Administration and self-hosting

### 4.1 Single-binary appliance mode

**Problem.**
- Legacy runs as about 56 Procfile services plus vendored daemons (babeld, gitrpcd, spokesd, lfs-server, hookshot-go, fm-lite) and Kustomize overlays. Self-hosting it is an appliance project.
- The rewrite already has `gitvault-server`, `gitvault-worker` and `gitvault-admin`, but each is a separate binary, and the git transports are not mounted.

**Proposal.**
- **One command.** `gitvault serve --all` runs, in one process with supervised task sets:
  - the API;
  - smart HTTP and SSH git (an embedded SSH server);
  - the outbox relay and consumers;
  - the reconciler;
  - a scheduler (maintenance, retention);
  - and embedded migrations on startup.
- **Web assets.** The web UI's static assets are embedded too.
- **Images.** One container image (static binary, non-root, no shell; fundamental 11, decision 8) and one config file.
- **Scaling out.** The same binary scales out by role, `gitvault serve --role=api,git` and `--role=worker`, so a small install and a large install run the same code.
- **First run.** A setup wizard: create the admin, set the hostname and TLS, and check MySQL.

**Evidence.**
- Fundamental 12 counts 56 Procfile services.
- `docs/parity/backend/git-transports.md` lists the vendored git daemons.
- Fundamental 11 lists about 800 raw env reads and 10 overlays.
- Rewrite: `README.md` "crates/api" describes three binaries. The worker refuses some consumers until adapters exist.
- Fundamental 05, decision 10 keeps the relay as its own service for isolation, which the role flag preserves.

**Architecture fit.**
- Everything is Tokio tasks already.
- Per-role concurrency limits (fundamental 05, decision 6) keep a slow consumer from starving requests in one process.
- The outbox in MySQL (fundamental 08) means no extra broker is needed for small installs.

**Effort.** L (embedded SSH, role supervisor, asset embedding, wizard). It depends on parity 2.1 and 3.1.

**Risks.**
- One process means one blast radius. Keep the role split documented and tested, and run the commit path in shielded tasks (fundamental 05, decision 4).
- A pure-Rust SSH server is a security-sensitive dependency. Choose a maintained crate and fuzz the packet layer.

**Open questions.** Should MySQL be bundled for single-node installs (a sidecar container), or always external? SQLite is not recommended (see "Not recommended").

### 4.2 Operations console: outbox, dead letters, reconciler

**Problem.** When webhooks stop or search lags, operators need to see the relay, find the stuck repository and replay. Legacy spread this over aqueduct, hookshot and Failbot.

**Proposal.**
- Admin API and pages:
  - `GET /admin/ops/outbox`: lag per consumer, oldest unpublished event, top repositories by backlog.
  - `GET /admin/ops/dead-letters?consumer=&kind=`, with `POST .../replay` (supports `dry_run`) and `POST .../discard`, which requires a reason and is audited.
  - `GET /admin/ops/reconcile`: pending repairs.
  - Webhook hooks auto-disabled for failures, with re-enable.
- The same actions as `gitvault-admin ops ...` subcommands for headless installs.

**Evidence.**
- Fundamental 08, decision 9 promises a DLQ replay tool with dry run; it is not built (no replay command in `crates/api/gitvault-admin/src/main.rs` or `gitvault-worker`).
- Decision 11 asks for lag and DLQ depth per kind and shard.
- `gitvault-jobs` already keeps attempt counts and dead letters (`README.md` "crates/core").

**Architecture fit.**
- Read-only queries over `schemas/jobs` and the outbox table.
- Replay re-marks rows for one consumer, and idempotent consumers (`ProcessedLog`) make replay safe by construction.
- This differs from ClickHouse feature 7: that is a long-term delivery history, while this is live operational control and needs no ClickHouse.

**Effort.** M.

**Risks.** Replaying a large backlog can flood receivers. Add rate-limited replay and per-hook throttles.

### 4.3 Consistent backup, restore and restore drills

**Problem.** Self-hosted operators need a backup that is consistent between git and the database, and proof that it restores.

**Proposal.**
- `gitvault-admin backup` takes a MySQL snapshot (consistent read), records the outbox high-water mark, then snapshots git repositories (bundles or reflinked copies).
- `gitvault-admin restore`: after restore, the reconciler compares each repository's refs with `ref_history`. Git is the source of truth for refs (fundamental 01, decision 1), so history is repaired forward and the outbox replays from the high-water mark.
- `gitvault-admin backup verify` restores into a scratch directory and runs the consistency check, as a scheduled drill.

**Evidence.**
- Legacy has backup code (`lib/github/backups.rb`) and relies on external backup tooling. It does not show a git-to-database consistency check.
- Rewrite: the reconciler already repairs ref history from git after a failed commit (`crates/core/gitvault-jobs/src/reconcile.rs`, fundamental 01, decision 6). That is the same operation a restore needs.

**Architecture fit.** The reconcile queue (`gitvault-store-mysql::jobs`) and `RefReader` are reused. Backups are an admin CLI concern, not a server feature.

**Effort.** L. Moderate evidence: the need is general self-hosting knowledge, and the mechanism is rewrite-specific.

**Risks.** Large installs need incremental git backups. Start with full backups and document the limits.

### 4.4 Typed instance settings and runtime switches

**Problem.** Self-hosted admins need to change behaviour without redeploying: the webhook limit, the comment-editing restriction, Pages, enabling Actions. Legacy did this with about 2,092 dynamic flags and a staff UI. The rewrite fixes every flag at its legacy default.

**Proposal.**
- A typed `Setting` enum (name, type, default, scope: instance / enterprise / org / repo) stored in one table.
- `GET/PATCH /admin/settings`, and org and repository settings pages for the scoped ones.
- Every change is audited.
- The existing flag structs (`TimelineFlags`, `RunFlags`, `PagesFlags`, `ApiVersions::allow_next`, `restrict_pr_comment_editing_to_authors`, `INCREASED_HOOK_LIMIT`) read from it through one port.
- No percentage rollouts or actor targeting: this is configuration, not experimentation.

**Evidence.**
- `docs/parity/backend/feature-flags.md` §2 (the flag structs and their locations) and §3 items 3, 4 and 6.
- The `run_flags` port that always returns defaults: `crates/api/gitvault-api-actions/src/lib.rs:79-80`.

**Architecture fit.**
- A typed enum means dead settings are found by the compiler (feature-flags.md §3.3).
- Read through a cached port with a short TTL, invalidated by a `setting.changed` outbox event.

**Effort.** M.

**Risks.** It can grow into a second flag system. Allow only settings with a documented owner and a product meaning.

---

## 5. Performance and scale

### 5.1 Self-hostable code search

**Problem.**
- Code search in legacy depends on an external search service (Blackbird) that self-hosted installs cannot run.
- The rewrite has no code search: the web page is a stub, and indexing is "none".

**Proposal.**
- An embedded code search engine as a `CodeSearch` port:
  - a trigram or n-gram index per repository's default branch (and optionally other branches);
  - built incrementally from `ref.updated` outbox events by diffing `before..after`;
  - stored on local disk next to the git data;
  - queried with the existing search query language (`gitvault-search`), with permission filtering in the query (fundamental 07, decision 8).
- **Endpoints.** `GET /search/code` (legacy shape) plus the web UI's code search page.
- **Scale-out.** A large install can swap in an external engine behind the same port.

**Evidence.**
- `docs/parity/backend/search-indexing.md`: "no code search", Blackbird reached through a Twirp client.
- `web/FEATURES.md`: "Code search | needs backend | stub page".

**Architecture fit.**
- The indexer is an outbox consumer keyed by `RepoId`, so per-repository ordering means index updates apply in commit order.
- The consumer is idempotent by event id, and rebuildable from git.
- Rust has mature building blocks for inverted indexes.

**Effort.** XL.

**Risks.**
- Index size and memory on large monorepos.
- Regex search performance.
- Start with the default branch only and literal or simple-regex queries.

**Open questions.**
- Index all branches or the default only?
- One index per repository, or a shared index with a repository column (better for org-wide search)?

### 5.2 Clone offload for CI clone storms (speculative)

**Problem.** CI fleets cloning the same repository hundreds of times an hour dominate git CPU.

**Proposal.**
- Serve bundle URIs (`bundle-uri` protocol capability) that point at pre-built bundles in the blob store, refreshed from `ref.updated` events on the default branch, so clients fetch only the delta from the server.
- Combined with partial clone filters, which legacy already allows (`config/gitconfig:48-59`: `allowFilter`, `uploadpackfilter`).

**Evidence.**
- Speculative on demand.
- The rewrite's smart HTTP buffers whole requests in memory (`docs/parity/backend/git-transports.md`), which must be fixed first anyway.
- `gitvault-blobs` already gives a content-addressed store (`crates/domain/gitvault-blobs/src/lib.rs`).

**Architecture fit.** A bundle-refresh outbox consumer, plus the `BlobStore` port. It needs a streaming transport.

**Effort.** M after the transport streams.

**Risks.** Client support for bundle URIs varies by git version, so it must stay an optional optimization.

---

## 6. Developer experience and API

### 6.1 Resumable repository event stream

**Problem.**
- Integrations poll the Events API, which returns at most 300 events and tells clients how long to wait between polls. A busy repository loses events between polls.
- Webhooks need a public HTTPS endpoint, which local tools, firewalled CI and desktop apps do not have.

**Proposal.**
- **Endpoint.** `GET /repos/{owner}/{repo}/events/stream` as Server-Sent Events, with `Last-Event-ID` or `?after={cursor}` to resume. An org-level stream merges the org's repositories, ordered per repository but not across them.
- **Events.** A public, versioned event schema, derived from outbox events by an allow-list projection: `push`, `create`, `delete`, `issues`, `issue_comment`, `pull_request`, `check_run` and so on. The shapes match webhook payloads where they exist.
- **Retention.** A configurable window, for example 7 days. Past it, the server returns `410` with a hint to resync from REST.
- **Authorization.** Checked at connect time and re-checked periodically. Events for resources the principal cannot see are filtered out.
- **Web UI.** The web UI uses the same stream for live updates on repository, PR and issue pages.

**Evidence.**
- Legacy: `app/api/events.rb:8-10` (`MAX_EVENTS = 300 # 10 pages of 30`, `MAX_AGE = 300`); `:526` (`set_poll_interval_header!`).
- Rewrite: the outbox envelope is partitioned by `RepoId` with "ordering holds per repository" (`crates/core/gitvault-core/src/outbox.rs:57-66`), and has a stable `EventId` (`:40-42`).
- Fundamental 08, decision 3 (per-repository ordering), decision 4 (unique ids), and open question 2 (outbox retention).

**Architecture fit.**
- A `StreamProjection` outbox consumer writes the public events into `repo_events (repository_id, seq, type, payload, created_at)`.
- `seq` is a per-repository sequence assigned under the repository lock, inside the producing transaction or by the consumer, which processes one partition in order.
- The SSE endpoint tails that table.
- No external broker for small installs. A large install can put the stream behind a bus.
- The ClickHouse ingest stays a separate consumer.

**Effort.** M.

**Risks.**
- **Cursor gaps.** The outbox `id` is `AUTO_INCREMENT`, so a lower id can commit after a higher one is read. Use the per-repository `seq`, not the global id, as the public cursor.
- **Connection count.** Thousands of idle SSE connections per node. Use a shared tail per repository and backpressure (drop the connection, and the client resumes).
- **Privacy.** The projection allow-list must exclude bodies of private content for principals without access. Use the same per-field allow-list rule as `clickhouse-analytics.md` "Retention and privacy".

**Open questions.**
- SSE only, or WebSocket too? SSE is simpler, proxy-friendly and resumable by design.
- Should the stream include events from before the feature existed (backfill), or start empty?

### 6.2 Reliable webhooks: ordering, retries and replay

**Problem.**
- Webhook deliveries can arrive out of order (a `pull_request.closed` before its `synchronize`).
- Failed deliveries are not retried automatically.
- After a receiver outage, the operator has to redeliver deliveries one by one.

**Proposal.** Opt-in per hook, with legacy behaviour as the default:
1. **Ordered delivery per repository.** A hook's deliveries for one repository are sent one at a time in outbox order. A failing delivery blocks only that (hook, repository) lane, up to a timeout, after which it is skipped and recorded.
2. **Automatic retries** with capped exponential backoff and jitter (default 5 attempts over about 1 hour). The same `X-GitVault-Delivery` GUID is used on every attempt.
3. **Replay since a time or cursor.** `POST /repos/{owner}/{repo}/hooks/{id}/replay` takes `{since: timestamp | cursor, dry_run}`. It re-sends every matching event in order, flagged `redelivery: true`.
4. **Auto-disable** after N consecutive days of failures, with an email to admins and re-enable from the ops console (4.2).

**Evidence.**
- Rewrite: `crates/domain/gitvault-webhooks/src/consumer.rs:158-167,190`. Delivery failures are only recorded, not retried. GUIDs are already derived from event id plus position, so retries reuse them (`DerivedGuids`, `:55`).
- Legacy: retries exist only for enqueueing (`app/jobs/enqueue_to_hookshot_job.rb`, `retry_on(Exception, attempts: 5)`). The public contract is manual redelivery (`docs/parity/backend/webhook-delivery.md` item 8).

**Architecture fit.**
- The consumer already runs per repository partition in order on `OutboxWorker`, so ordered lanes are a property of the existing relay, not new infrastructure.
- Retries use `gitvault-jobs`' backoff and dead-letter machinery.
- Replay reads the event projection from 6.1. The delivery log stays in MySQL for recent deliveries, with long-term history in ClickHouse feature 7.

**Effort.** M (after the TLS sender, parity 3.2).

**Risks.**
- Ordered lanes amplify one slow receiver. Use per-lane timeouts and isolate lanes so one hook cannot block others.
- Replay volume needs a rate limit.

### 6.3 Idempotency keys for create endpoints

**Problem.**
- A client that times out on `POST /repos/{owner}/{repo}/issues`, `.../pulls`, `.../releases` or `.../git/refs` does not know whether the create happened.
- Retrying creates duplicates. Duplicate issues from flaky CI bots are a common annoyance.

**Proposal.**
- Accept `Idempotency-Key: <uuid>` on POST create endpoints.
- The server stores `(principal_id, route, key) -> (request hash, response status, response body or resource id)` for 24 hours.
- A replay with the same request returns the stored response. A different body with the same key returns 422.

**Evidence.**
- No legacy endpoint accepts an idempotency key (a grep of `app/api` and `lib` finds none).
- Fundamental 08, decision 6 already makes job identity explicit (`JobKey`). This extends the same discipline to the API edge.

**Architecture fit.**
- A `platform` middleware in `gitvault-api` (next to `conditional.rs` and `rate_limit.rs`) with an `IdempotencyStore` port.
- The key row is written in the same transaction as the created resource where the domain store allows it. Otherwise, it is written as a reservation first and completed after.

**Effort.** M.

**Risks.** Storage growth. Use a TTL and a cap per principal.

### 6.4 Ephemeral test server for integrators

**Problem.** People who build integrations, SDKs and CI tooling test against production or mock the API by hand.

**Proposal.**
- `gitvault serve --ephemeral --fixtures=fixtures.yaml` starts the real API with in-memory stores, real git under a temporary directory, seeded users, orgs, repositories and tokens, and a printed token. Everything is lost on exit, by design and loudly labelled.
- Admin-only test endpoints: `POST /_test/reset`, and `POST /_test/faults` to inject 5xx, latency or rate-limit responses on chosen routes.
- Published as a container image for CI.

**Evidence.**
- Every domain crate already ships in-memory adapters (`README.md`, "crates/domain": "each with ports and in-memory adapters").
- `gitvault-server` already runs on in-memory stores with a dev seed (`crates/api/gitvault-server/src/dev_seed.rs`).
- Parity roadmap 0.2 asks to make the in-memory server explicit instead of accidental. This feature is that explicit mode, made useful.

**Architecture fit.** The flag selects adapters at startup. There is no new domain code. The fault injection reuses the fundamental 10 fault-injection hooks.

**Effort.** S to M.

**Risks.** It must never be confused with a real deployment. Refuse non-loopback binds without an explicit flag, and print a banner on every response header (`X-GitVault-Ephemeral: true`).

### 6.5 OpenAPI description generated from the Rust routes (enabler)

**Problem.**
- Legacy maintains OpenAPI descriptions as separate YAML per product version (`app/api/description/api.github.com.yaml`, `ghes-3.*.yaml`, with `bin/openapi*` tooling).
- The rewrite's route tables and handlers are the real contract, but nothing describes them.

**Proposal.**
- Generate the OpenAPI document from the Rust route definitions and request/response types at build time.
- Diff it against the legacy description in CI (additive, deprecation, breaking; fundamental 06, decision 4).
- Publish it at `/meta/openapi.json` for SDK generation.

**Evidence.**
- Legacy description and tooling: `app/api/description/`, `bin/openapi`, `bin/openapi-version-check`.
- The rewrite's route parity test covers 40 routes in one direction (`docs/parity/review-findings.md` §4). Generation makes the parity check two-way for free.

**Architecture fit.** Fits fundamental 06, decisions 4 and 6, and the `tools/legacy-routes` fixture.

**Effort.** M. An enabler more than a user feature. Third-party SDKs benefit.

**Risks.** Schema derivation through many hand-written JSON encoders (`encode.rs`, per-crate `json.rs`) may need annotations. Start with paths and parameters, then add bodies.

---

## 7. Notifications and collaboration

### 7.1 Label and path subscriptions

**Problem.**
- Watching a repository is all or nothing (or by event type).
- Maintainers of one area of a monorepo want "issues labelled `area/storage`" or "PRs that touch `crates/core/**`", without CODEOWNERS review requests.

**Proposal.**
- Subscription rules per user and repository:
  - `labels: [..]` for issues and PRs;
  - `paths: [globs]` for PRs (matched on the PR's changed files at open and synchronize).
- Delivered through the normal notification reasons, with a new reason `subscribed_label` / `subscribed_path`.
- **API.** `GET/PUT /repos/{owner}/{repo}/subscription/rules`.
- **UI.** A "Custom" option in the watch menu.

**Evidence.**
- Legacy label subscriptions exist behind `notifyd_label_subscriptions`, default false:
  - `packages/notifications/app/models/notifyd/subscriptions.rb:81,133`;
  - `notifyd/flags.rb:120`.
- Path subscriptions have no legacy evidence (speculative extension).

**Architecture fit.**
- `gitvault-notify` already resolves recipients from outbox events (`consumer.rs`, `recipients.rs`).
- Label rules match on `IssueEvent` payloads.
- Path rules need the changed-file list, which the pulls consumer can compute from the `ref.updated` event on the PR head with the `compare` adapter.

**Effort.** M (labels S, paths M).

**Risks.** Path matching on every PR synchronize in a busy monorepo. Compute the changed files once per event and share them between consumers.

---

## 8. Migration and interoperability

### 8.1 User-facing repository mirroring (pull and push)

**Problem.**
- Teams moving to GitVault, or keeping a copy elsewhere, need pull mirrors (follow an upstream) and push mirrors (replicate to another host).
- Legacy mirrors are staff-only, poll every 10 minutes in a fixed-size batch, accept only unauthenticated `git://` or `http(s)://` URLs, and do not push.

**Proposal.**
- **Pull mirror.**
  - `PUT /repos/{owner}/{repo}/mirror` takes `{url, credentials_ref, interval, refs: ["refs/heads/*", "refs/tags/*"], prune}`.
  - It fetches into a quarantine and applies ref changes through `UpdateRefs` (2.1) with a dedicated `WriteOrigin::Mirror`. History, outbox, webhooks and rules all apply, and a mirror can be read-only for users.
  - A sync can be triggered immediately by an upstream webhook: `POST .../mirror/sync`.
- **Push mirror.**
  - `POST /repos/{owner}/{repo}/push-mirrors` takes `{url, credentials_ref, refs, only_protected}`.
  - An outbox consumer of `ref.updated` pushes each change in order, with retries and a status per mirror.
- Credentials are stored as encrypted secrets (the same codec work as parity 2.5).

**Evidence.**
- `packages/repositories/app/models/mirror.rb:13-23` (URL schemes) and `:39-46` ("Called from timerd every 10 minutes", `schedule_pending(count)`).
- Created only from stafftools: `app/controllers/stafftools/mirrors_controller.rb:9`.

**Architecture fit.**
- Pull mirrors are just another writer through the single write path, so nothing downstream needs to know about mirroring.
- Push mirrors are an outbox consumer with per-repository ordering, which gives in-order replication without extra locking.

**Effort.** M for each direction.

**Risks.**
- **Divergence.** A pull mirror whose ref was also changed locally. Default to refusing local writes on mirrored refs (a ruleset-like guard keyed on origin).
- **Stored credentials for third-party hosts.** Scope them per mirror, and never return them in API responses.

### 8.2 Importers from other forges, with incremental cutover

**Problem.**
- Moving from GitLab, Gitea/Forgejo or Bitbucket means losing issues, PRs and review history, or using a one-shot tool with a long freeze window.
- Legacy deprecated its source-import REST API with no API replacement. Its Bitbucket Server path stayed a waitlisted beta, and incremental migrations stayed experimental.

**Proposal.**
- **Importers as adapters.** Each importer runs as a worker job that translates the source forge's API into the rewrite's existing migration archive format (`gitvault-migrations` `import`), then runs the existing import pipeline: user mapping to mannequins, URL rewriting and conflict detection.
- **Incremental mode.**
  1. The first run imports everything and creates a pull mirror (8.1).
  2. Later runs import only items changed since the last cursor (source `updated_at`).
  3. A final "cutover" run locks the source (where its API allows) and does the last delta.
- **API.** `POST /orgs/{org}/imports` takes `{source: gitlab|gitea|bitbucket_server, url, token_ref, repositories, mode: one_shot|incremental}`, with progress and per-item error reports.

**Evidence.**
- `app/api/porter.rb:13-20`: deprecated and sunset; it returns 404 pointing to a UI tool.
- `packages/import_export/app/models/bitbucket_server_migrations/beta.rb` (a private beta waitlist).
- `octoshift_experimental_incremental_migrations`, default false (`lib/github/migrator.rb:459`; `app/api/internal/twirp/octoshift/imports/v1/import_repository_api_handler.rb:343`).
- Rewrite: `crates/domain/gitvault-migrations/src/lib.rs:1-19` (archive, import preparation, mannequins, an `ImportExecutor` port).

**Architecture fit.**
- Source adapters are new `adapters/` crates behind a `SourceForge` port, with an in-memory fake for tests.
- Repository data goes through 8.1. Issues and PRs go through the domain services, so outbox events fire, and the event stream and notifications behave as for native data. Imported events must be flagged to suppress notification storms.

**Effort.** L for the first source (GitLab), then M per extra source. Incremental mode adds M.

**Risks.**
- Source APIs differ widely, and rate limits make large imports slow.
- Faithful review-comment positioning across diff formats is hard. Import comments as outdated when a position cannot be mapped.

**Open questions.** Which source first? GitLab is the most likely origin for self-hosted users; Gitea/Forgejo is the simplest API.

---

## Quick wins

These are small (S), high value, and can ship within one wave once their parity dependency is in place:

1. **`expected_sha` / `If-Match` on ref update and delete** (2.2). Pass the client's value as `expected_old` and map `RefMoved` to 409. Allow-list `If-Match` for these two routes in `reject_unsafe_conditionals`.
2. **`POST /repos/{owner}/{repo}/rules/evaluate`** (2.4, first half). A thin handler over `UpdateRefService::evaluate_rules`.
3. **Add `actor_id` and `origin` to `ref_history`** (prerequisite for 2.5 and the 2.4 replay). One forward migration in `schemas/repositories_pushes/` and two fields in `PushRecord`.
4. **`DenyReason` on `Decision`** (prerequisite for 3.3, and fundamental 07, decision 1 as written). The callers that only need a bit ignore it.
5. **Dead-letter list and replay in `gitvault-admin`** (4.2, CLI half; fundamental 08, decision 9), with `--dry-run`.
6. **Advertise push options and carry them in the `ref.updated` payload** (1.3, first half). An optional field, so no outbox schema bump. This unlocks `ci.skip` and later push-to-review.
7. **Ephemeral server mode** (6.4) built from the existing in-memory wiring. It is also the cleanest answer to parity roadmap 0.2.
8. **Ed25519 webhook signature header and `/meta/webhook-keys`** (3.5), alongside HMAC.

## Not recommended

| Idea | Why not |
|---|---|
| **SQLite (or any second SQL dialect) for small installs** | Schemas are MySQL baselines owned per domain (fundamental 03) with Vitess-shaped sharding (fundamental 02), and the adapters use MySQL-specific locking (`SELECT ... FOR UPDATE SKIP LOCKED` in `gitvault-store-mysql::jobs`). A second dialect doubles the adapter and test matrix for a deployment size the single-binary mode (4.1) already serves with one MySQL container. |
| **Requiring Kafka (or another broker) for the outbox** | The MySQL outbox with per-partition leases already gives ordering and at-least-once delivery (fundamental 08). A broker should stay an optional relay target for very large installs (fundamental 08, open question 1), never a dependency of the self-hosted product. |
| **Exposing the raw outbox to customers** | The envelope is an internal schema that may carry private bodies (`CommentCreated.body`, `IssueEvent.previous_body` in `outbox.rs:69-93`). Customer-facing streams must go through a versioned, permission-filtered projection (6.1). |
| **In-process plugin system (dynamic libraries or embedded scripting)** | It would bypass `Authorized<C>` and the single write path (fundamentals 01 and 07), and Rust has no stable ABI. Extension points should stay out of process: apps, webhooks, the event stream, pre-receive hooks (`ScriptHooks`), and rulesets. |
| **WASM pre-receive hooks, for now** | Attractive for sandboxing, but rulesets already cover most push policy (legacy has file path, extension, size and path-length rules to port first), and `ScriptHooks` covers the rest. Revisit after the legacy push rules are ported, if operators still ask for custom logic. |
| **Federation between forges (ActivityPub / ForgeFed)** | The protocols and ecosystem are immature. Federation conflicts with `NotFound` masking of private resources (fundamental 07, decision 9) and with per-repository authorization, and it would add a large unauthenticated surface. Mirroring (8.1) and importers (8.2) give most of the interoperability value. |
| **Real-time collaborative document editing** | Legacy has a Yjs-based `packages/collab_docs` and `packages/workstreams`. That is a separate product with its own CRDT service and storage, and low value for a code host relative to its cost. |
| **New features GraphQL-first** | GraphQL scope is undecided (parity roadmap 4.4), and fundamental 06, decision 7 requires REST and GraphQL to share one domain layer. New features should land in the domain and REST first, so GraphQL can expose them later at no extra cost. |
| **A separate CI engine** | Actions is a legacy feature being ported (parity roadmap 4.1). A second CI model would split the checks, deployments and merge queue integrations. |
| **A first-party `gh`-style CLI now** | The API is the product surface. Push options (1.3) and the event stream (6.1) remove most reasons for a custom CLI. Revisit after the REST surface is mounted. |
| **Splitting into microservices before parity** | The role flag in 4.1 gives the operational split (API, git, worker) without network boundaries inside the commit path. Splitting further would reintroduce the dual-write and ordering problems fundamentals 01 and 08 removed. |
