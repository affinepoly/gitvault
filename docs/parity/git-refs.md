# Parity: REST ref endpoints

Legacy source: `/work/decoded/app/api/git_refs.rb`, plus the helpers it calls (`app/api/app/error_dependency.rb`, `repositories_dependency.rb`, `input_dependency.rb`, `poll_interval_dependency.rb`), the serializer `app/api/serializer/git_data_dependency.rb#ref_hash`, and the global id code (`app/platform/objects/ref.rb`, `app/platform/objects/base/node.rb`).

Rust: `crates/gitvault-api` (`src/refs.rs`), tested end to end in `tests/refs_api.rs` against real bare repositories.

## Endpoints

| Operation id | Method and path | Status |
|---|---|---|
| `git/get-ref` | `GET /repositories/{id}/git/ref/*` | ported |
| `git/get-all-refs` | `GET /repositories/{id}/git/refs/*` | ported |
| `git/list-matching-refs` | `GET /repositories/{id}/git/matching-refs/*` | ported |
| deprecated list | `GET /repositories/{id}/git/refs` | ported |
| `git/create-ref` | `POST /repositories/{id}/git/refs` | ported, with gaps below |
| `git/update-ref` | `PATCH`, `POST`, `PUT /repositories/{id}/git/refs/*` | ported, with gaps below |
| `git/delete-ref` | `DELETE /repositories/{id}/git/refs/*` | ported, with gaps below |
| internal `extract-ref` | `GET /repositories/{id}/git/extract-ref/*` | ported (`gitvault_core::extract`). Gaps: no short-sha expansion, no `@{n}` reflog syntax, no `Last-Modified` |

## Reproduced exactly

- Response body shape and field order of `ref_hash`, including `node_id` (`REF_` + base64url of msgpack `[0, repository_id, qualified_name]`) and `LegacyEncode` URL escaping.
- Error body `{"message", "documentation_url", "status"}` with `status` as a string, and the legacy default messages per status.
- Every validation message in `git_refs.rb`, and the order of checks per endpoint (for example, create validates `sha` before the repository lookup).
- `X-Poll-Interval: 300` on reads.
- Exact match versus string-prefix match (`refs/heads/main` also matches `refs/heads/main2`, as the legacy regex does).
- Default branch protection on delete; fast-forward rule and `force` on update; branch targets must be commits; `refs/pull`, `refs/__gh__`, and (when enabled) `refs/gh/queue` are read-only.

## Known gaps

Ordered by risk. Each is a difference a client could observe.

1. **No repository rulesets or persistent protection store.** Classic branch protections and custom pre-receive hooks are now enforced on create, update, and delete (see [branch-protection.md](branch-protection.md)). Repository rulesets (`RepositoryRuleViolationError`, 422) are not ported, and there is no persistent `ProtectionStore` adapter yet. **Writes still must not be exposed publicly.**
2. **No scopes, integrations, or granular actors.** Legacy requires the `repo` OAuth scope and supports apps (`allow_integrations`, `allow_user_via_granular_actor`). Rust has a token-to-actor authenticator and a grant table only.
3. **Only `/repositories/{id}` paths.** The `/repos/{owner}/{repo}` rewrite at the edge is not ported.
4. **No `Last-Modified` header** (legacy `calc_last_modified`).
5. **Failure after the git write.** If the database commit fails after the ref moved, create returns 503 where legacy returns 422 "Reference update failed". This is deliberate (fundamental 01): the ref may exist, so "failed" would be wrong.
6. **Lock contention.** Update returns 503 (legacy: unhandled, 500). Delete returns 429 with our own message (legacy: 429 with the replication layer's message).
7. **Schema validation messages.** Only "`\"key\" wasn't supplied.`" and type errors are produced. The legacy JSON schema may produce other messages for other violations.
8. **Ref name validity.** Rust `RefName` implements a subset of git's rules; legacy uses libgit2 (`Rugged::Reference.valid_name?`). Edge cases can differ, such as one-level names.
9. **Pagination defaults** (30 per page, at most 100) follow the legacy convention seen in other files, not a confirmed read of the paginator. The `Link` header format is our own.
10. **Ref listing includes every ref.** The legacy feature-flagged path excludes `refs/__gh__/**`; the default path's filtering (`extended_refs`) was not traced.
11. **Repository checks.** Migration locks and size quotas (`ensure_repo_writable!`) are not modelled. Empty-repository detection uses "no refs", not the legacy `repo.empty?`.
12. **SHA-256 repositories.** `sha` must be 40 characters, as legacy enforces for SHA-1 repositories.
13. **Reflog and metrics.** Legacy writes request details into the reflog and emits `git_ref` metrics. Rust writes a fixed reflog message and no metrics yet.
14. **`node_id` for non-ASCII names** uses msgpack `bin`, inferred from Ruby string encoding rules, not observed.

## How parity was checked

By reading the legacy code. The legacy test suite is unavailable and the Ruby app was not run, so no response was compared against a live legacy server. Recorded traffic (fundamental 10) is still needed.
