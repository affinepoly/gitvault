# Parity: classic branch protections and pre-receive hooks

Legacy sources (`/work/decoded`):

- `packages/branch_protections/app/models/rule_engine/rule_providers/protected_branch_rule_provider.rb` (which protection applies, creation filter, bypass levels)
- `packages/branch_protections/app/models/protected_branch.rb` (`generate_rules`, pattern matching)
- `packages/branch_protections/app/models/rule_engine/rules/*.rb` (each rule and its message)
- `packages/rule_engine/app/public/rule_engine/i_rule_suite.rb` (`message`: failed runs joined by `" "`)
- `packages/refs/app/models/git/ref.rb` (`check_rules`)
- `packages/refs/app/models/repository/refs_dependency.rb` (`Repository#check_custom_hooks`)
- `packages/branch_protections/app/models/rule_engine/pull_request_review_rule.rb` (`check`, `check_reviews`: the `pull_request` rule for classic protections and rulesets alike; `protected_branch.rb:292` builds the classic config with `rule_type: "pull_request"`)
- `.../rule_engine/rules/pull_request_rule.rb:33-83` (`bulk_evaluate`: a failed policy decision's `reason.message` is the run message)
- `.../rule_engine/rules/required_status_checks_rule.rb`, `.../rule_engine/status_check_evaluator.rb` (status check verdicts and messages)
- `.../rule_engine/rules/thread_resolution_rule.rb:16-50` (a pull request's threads, or the open pull requests on the pushed commit)
- `packages/pull_requests/app/models/pull_request/merge_state.rb` (`failed_rule_types`, `can_bypass_rule_type?`)

Rust:

- `crates/core/gitvault-core/src/protection.rs`: rule selection and evaluation.
- `crates/core/gitvault-core/src/service.rs`: where the checks sit in the write path.
- `crates/core/gitvault-core/src/ports.rs`: `ProtectionStore`, `PreReceiveHooks`, `HookOutcome`, the git facts on `RefReader` (`is_ancestor`, `contains_merge_commit`, `commit_info`), and `StatusCheckOracle`.
- `crates/core/gitvault-core/src/refs.rs`: `WriteOrigin` on `UpdateRef` (`Direct` or `PullRequestMerge`).
- `crates/domain/gitvault-checks/src/oracle.rs`: `ChecksStatusOracle`, the `StatusCheckOracle` over statuses and check runs.
- `crates/domain/gitvault-pulls/src/service.rs`: `merge` passes `merge_origin(pull, review, threads_resolved)`.
- `crates/adapters/gitvault-git/src/hooks.rs`: `ScriptHooks`, the hook adapter.

## Write path order

Following legacy `Git::Ref#update` and `#write_ref` (`service.rs`):

1. authorize (no write)
2. branch protection rules (`check_rules`)
3. name guards, skipped for deletions (`write_ref`)
4. custom pre-receive hooks (`check_custom_hooks`)
5. git compare-and-swap
6. one database transaction: history and outbox

A protection or hook rejection happens before anything is written.

## Selecting the protection

- Only `refs/heads/*` refs are protected.
- A pattern is a branch name without `refs/heads/`. It matches like Ruby `File.fnmatch?("refs/heads/#{pattern}", ref, File::FNM_PATHNAME)`: `*` and `?` do not cross `/`, `[...]` classes (`!` or `^` negates), `\` escapes, `**/` matches zero or more directories, and a leading `.` in a component is only matched literally.
- A pattern is a wildcard if it contains `*`, `?`, `\`, or `[` (legacy `CONTAINS_WILDCARD`).
- Exact patterns win over wildcards; ties go to the lowest id. Only one protection applies.
- Creation filter: when the ref does not exist yet, rules apply only if the protection has `create_protected`.
- The service looks up git facts only when a rule needs them: the ancestry check only for an update with force pushes blocked, the merge-commit scan only for a non-deletion with linear history required (on creation, all of `new`; otherwise `new` minus `old`).

## Rules

Evaluated in the legacy `generate_rules` order. "Admin bypass" means the rule has enforcement `NonAdmins` and the actor is a repository admin (`Action::AdminRepo` allowed).

| Rule | Applies to | Rejects when | Message | Bypass |
|---|---|---|---|---|
| required linear history | create, update | pushed range has a merge commit | `This branch must not contain merge commits.` | admin |
| merge queue | create, update | always (fails closed) | `Changes must be made through the merge queue` | admin |
| review thread resolution | update | not a pull request merge with every thread resolved (direct writes fail closed) | `All comments must be resolved.` | admin |
| required deployments | create, update | environments listed (fails closed) | `Missing successful active {envs} deployment.` (`deployments.` for more than one; `envs` joined like Ruby `to_sentence`) | admin |
| required signatures | create, update | always (fails closed) | `Commits must have verified signatures.` | admin |
| pull request | update | a direct write; a pull request merge whose review decision is not fulfilled | direct: `Changes must be made through a pull request.`; merge: the review decision's message (for example `At least 2 approving reviews are required by reviewers with write access.`) | actor in allowances, or admin |
| required status checks | create, update | the `StatusCheckOracle` says the checks are not met; no verdict (no oracle data or no commit data) fails closed | the evaluator's legacy message (`Required status check "ci" is failing.`, `2 of 3 required status checks have not succeeded: ...`, `... was not set by the expected GitVault app.`); fail closed: `Required status check "{context}" is expected.` or `{n} of {n} required status checks are expected.` | admin |
| block force pushes | update | not a fast-forward | `Cannot force-push to this branch` | actor in force-push allowances only (not admins) |
| block deletions | delete | always | `Cannot delete this branch` | never |
| lock branch | all | always | `Cannot change this locked branch` | admin |
| push restrictions | all | actor not in the authorized set | `You're not authorized to push to this branch. Visit {about_protected_branches_url} for more information.` | never (admins are not exempt) |

The write is allowed if no rule failed or every failed rule is bypassable by this actor. Otherwise it is rejected, and the message is every failed rule's message, bypassable ones included, joined by a single space (legacy `RuleSuite#message`).

`{about_protected_branches_url}` is a placeholder (`AUTHORIZATION_DOCS_PLACEHOLDER`) that the API layer must replace with the configured docs URL for `repositories/about-protected-branches` (legacy `DocsUrlConfig.url_for`).

## Data-dependent rules

The service gathers what these rules need before evaluating (`UpdateRefService::evaluate_rules`) and passes it as `RuleData`:

**Required status checks.** For each `required_status_checks` configuration that applies (the classic one, with `strict_required_status_checks_policy` and each context's `integration_id`, and every ruleset one), the service asks `UpdateRefService::status_checks` (a `StatusCheckOracle`). The commit graph comes from `RefReader::commit_info` (tree and parents; `GitCli` runs `git cat-file commit`): the new commit and its tree, each parent with its tree, and the old value. For a pull request merge the parents are the base tip and the pull request head, standing in for legacy's test merge commit (`Git::Branch::Update#rule_commit`), so squash and rebase merges are judged on the head's checks like legacy. `has_merge_queue` is set when the classic protection or an applicable ruleset configures a merge queue. `gitvault-checks` implements the port as `ChecksStatusOracle`: it loads statuses and check runs for `commits_to_check` and runs `required::evaluate`; `Decision::message` is the run message. When the reader cannot describe the commits, or the caller passes `FailClosedStatusChecks` (the API does, until checks have a persistent store), every required check is "expected".

**Pull request merges.** `UpdateRef::origin` is `WriteOrigin::Direct` unless trusted domain code sets `WriteOrigin::PullRequestMerge { number, head, review, threads_resolved }`. HTTP input must never set it. `gitvault-pulls` builds it in `merge` from `MergeRequest::review` (a `reviews::ReviewDecision`, from `evaluate_review_policy` over `ReviewPolicy::most_restrictive`, or `decision_without_policy`) and `MergeRequest::threads_resolved`. The `pull_request` rule (classic and ruleset) then passes when the decision is fulfilled and otherwise fails with the decision's message, as `pull_request_rule.rb:77-79` reports `policy_decision.reason.message`. The `pull_request` ruleset bypass mode applies to these merges. The thread resolution rule passes for a merge whose threads are resolved.

**Failed rule types.** `evaluate_rules` returns a `RuleSuite`: the ruleset runs and the failed classic runs, each with its legacy rule type (`required_linear_history`, `merge_queue`, `required_review_thread_resolution`, `required_deployments`, `required_signatures`, `pull_request`, `required_status_checks`, `non_fast_forward`, `deletion`, `lock_branch`, `authorization`). `failed_rule_types()` lists every failed type, bypassable ones included, like legacy `failed_rule_types`; `can_bypass_rule_type()` mirrors `can_bypass_rule_type?`. `mergeability::ProtectionResult::from_rule_suite` feeds `mergeability::derive`. `combined()` yields the same messages as before.

## What still fails closed, and why

These rules need data the rewrite does not have yet, so they reject with the legacy message for the no-data case whenever they apply:

- **Merge queue**: no merge queue data.
- **Signatures**: no signature verification.
- **Deployments**: no deployment data.
- **Review thread resolution on direct writes**: legacy checks the open pull requests whose head is the pushed commit (and passes when there are none); there is no pull request lookup by head sha in core.
- **Pull request rule on direct writes**: legacy also accepts a direct push of a commit that is the head of an open, approved pull request (`check_commit` looks reviews up by head sha), and with `required_approving_review_count > 0` reports the approvals message rather than `Changes must be made through a pull request.`. Core does not look pull requests up by head sha or know the policy parameters, so a direct write always fails with `Changes must be made through a pull request.`.
- **Status checks without data**: API writes use `FailClosedStatusChecks` until the API backend is given an oracle (statuses and check runs have only in-memory stores); a `RefReader` without `commit_info` also fails them closed.
- **Ruleset commit metadata patterns, regex patterns and unsupported rule types** (see `rulesets`).

Admins (and pull request allowances) can still bypass them where legacy allows. This never allows a write legacy would block, but it can block writes legacy would allow.

Deviations in the wired rules:

- The review decision is computed once by `gitvault-pulls` over the most restrictive policy; legacy evaluates each rule configuration and reports each failing one. With several `pull_request` configurations the message appears once per failing configuration in legacy and once per configuration here (all share the decision).
- The pull request merge rule commit is the real merge, squash or rebase commit, not the test merge commit, so checks reported only on the test merge commit (`refs/pull/N/merge`) are not seen. Checks on the head are.
- `out_of_date_cached_merge` is always false (no cached test merges).
- Merge-method restrictions of the `pull_request` rule (`allowed_merge_methods`), required reviewers, Copilot and SOC2 rules are not ported.

## Pre-receive hooks

Legacy `Repository#check_custom_hooks` sends `"<old> <new> <ref>"` to the configured hooks through gitrpc; a non-zero exit fails the write with the hook's stdout followed by stderr.

`ScriptHooks` runs the executable regular files in `<root>/<repo_id>/`, in name order. No directory means no hooks. The first failure stops the run and its stdout then stderr becomes the rejection output.

Deliberate deviations (`hooks.rs` module doc):

- Exit status 127 **rejects** the write. Legacy treats 127 as a pass (a workaround for tests); rejecting is the safe direction.
- The input line ends with `\n`, as git's own pre-receive input does.
- A hook that runs past the timeout is killed and the write rejected with `pre-receive hook timed out after {n} seconds`.
- Hooks get a minimal environment: `PATH`, `LC_ALL=C`, `GIT_DIR`, `GITVAULT_REPO_ID`, and `GITVAULT_ACTOR_ID` when the actor is known. The legacy sockstat variables are not reproduced.
- Output is capped at 64 KiB (`MAX_OUTPUT`) and decoded lossily as UTF-8.

## HTTP mapping

All of these are 422.

| Rejection | Message | `documentation_url` |
|---|---|---|
| `ProtectedBranch` on create | `Reference update failed` (legacy `git_refs.rb` create has no protected-branch rescue) | default |
| `ProtectedBranch` on update or delete | the rule suite message above | `{docs_base}/articles/about-protected-branches` |
| `HookFailed` on create | `Could not create ref because a Git pre-receive hook failed.\n\n{out}` | default |
| `HookFailed` on update or delete | `Custom Hook Failed:\n\n{out}` | default |
| `InvalidName` | the guard message | default |

On create, the existence check, name guards and `refs/heads/HEAD` check (`Sorry, branches named 'HEAD' are not allowed.`) run before protection rules and hooks, as in legacy `Ref#create`.

## Known gaps

1. **Repository rulesets: partial.** Ported in `gitvault_core::rulesets` (branch and tag rulesets, conditions, bypass modes, ref rules, the "Repository rule violations found" message). Both providers run as one suite, rulesets first. Push rulesets never apply on this path. Team, app, deploy-key and org-role bypass actors, organization repository conditions, the `regex` operator and a persistent store are missing; data-dependent rules fail closed. When both providers fail, the classic part of the message still includes bypassable runs.
2. **No persistent `ProtectionStore`.** There is no MySQL adapter yet, so protections only come from in-memory adapters. Writes must not be exposed publicly until one exists.
3. **Fail-closed rules** (above) block some writes legacy allows. Required status checks and pull request merges are wired in through `StatusCheckOracle` and `WriteOrigin`, but the API still passes `FailClosedStatusChecks`.
4. **Exit status 127** from a hook rejects; legacy passes it. Not reproduced on purpose.
5. **Hook transport**: local executables instead of gitrpc; the environment differs (above).

## How parity was checked

By reading the legacy code, as for `git-refs.md`. No response was compared against a live legacy server.
