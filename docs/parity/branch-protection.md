# Parity: classic branch protections and pre-receive hooks

Legacy sources (`/work/decoded`):

- `packages/branch_protections/app/models/rule_engine/rule_providers/protected_branch_rule_provider.rb` (which protection applies, creation filter, bypass levels)
- `packages/branch_protections/app/models/protected_branch.rb` (`generate_rules`, pattern matching)
- `packages/branch_protections/app/models/rule_engine/rules/*.rb` (each rule and its message)
- `packages/rule_engine/app/public/rule_engine/i_rule_suite.rb` (`message`: failed runs joined by `" "`)
- `packages/refs/app/models/git/ref.rb` (`check_rules`)
- `packages/refs/app/models/repository/refs_dependency.rb` (`Repository#check_custom_hooks`)

Rust:

- `crates/core/gitvault-core/src/protection.rs`: rule selection and evaluation.
- `crates/core/gitvault-core/src/service.rs`: where the checks sit in the write path.
- `crates/core/gitvault-core/src/ports.rs`: `ProtectionStore`, `PreReceiveHooks`, `HookOutcome`, and the git facts on `RefReader` (`is_ancestor`, `contains_merge_commit`).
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
| review thread resolution | update | always (fails closed) | `All comments must be resolved.` | admin |
| required deployments | create, update | environments listed (fails closed) | `Missing successful active {envs} deployment.` (`deployments.` for more than one; `envs` joined like Ruby `to_sentence`) | admin |
| required signatures | create, update | always (fails closed) | `Commits must have verified signatures.` | admin |
| pull request | update | always (fails closed) | `Changes must be made through a pull request.` | actor in allowances, or admin |
| required status checks | create, update | contexts listed (fails closed) | one: `Required status check "{context}" is expected.`; several: `{n} of {n} required status checks are expected.` | admin |
| block force pushes | update | not a fast-forward | `Cannot force-push to this branch` | actor in force-push allowances only (not admins) |
| block deletions | delete | always | `Cannot delete this branch` | never |
| lock branch | all | always | `Cannot change this locked branch` | admin |
| push restrictions | all | actor not in the authorized set | `You're not authorized to push to this branch. Visit {about_protected_branches_url} for more information.` | never (admins are not exempt) |

The write is allowed if no rule failed or every failed rule is bypassable by this actor. Otherwise it is rejected, and the message is every failed rule's message, bypassable ones included, joined by a single space (legacy `RuleSuite#message`).

`{about_protected_branches_url}` is a placeholder (`AUTHORIZATION_DOCS_PLACEHOLDER`) that the API layer must replace with the configured docs URL for `repositories/about-protected-branches` (legacy `DocsUrlConfig.url_for`).

## What fails closed, and why

These rules need data the rewrite does not have yet, so they reject with the legacy message for the no-data case whenever they apply:

- **Pull request**: commits merged through a pull request are not recognised; a direct ref update is never a pull request merge.
- **Status checks**: no commit statuses are known, so every required context is "expected" (missing).
- **Merge queue**: no merge queue data.
- **Signatures**: no signature verification.
- **Deployments**: no deployment data.
- **Review thread resolution**: no review thread data.

Admins (and pull request allowances) can still bypass them where legacy allows. This never allows a write legacy would block, but it can block writes legacy would allow.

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
3. **Fail-closed rules** (above) block some writes legacy allows.
4. **Exit status 127** from a hook rejects; legacy passes it. Not reproduced on purpose.
5. **Hook transport**: local executables instead of gitrpc; the environment differs (above).

## How parity was checked

By reading the legacy code, as for `git-refs.md`. No response was compared against a live legacy server.
