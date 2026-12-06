# 04. Error model and layer boundaries

Status: Proposed
Source analyzed: `/work/decoded` error handling. Counts come from grep over `app/` and `lib/`: about 5,600 `rescue` sites, 770 broad rescues (`rescue StandardError`, `rescue Exception`, `rescue => e`), and about 710 error classes. Examples: `lib/git_signing.rb` (`Error < StandardError`), `lib/github/rate_limited_request.rb`, `app/platform` (about 2,600 `raise`/`rescue` lines). Deadlock handling is in `lib/github/prioritizable.rb` and `config/database.yml` (`deadlock_retries: 3`).

## What the current design does

- Error classes are created ad hoc, roughly 710 of them, each close to the feature that raises it. There is no shared taxonomy.
- Rescue is used as control flow. Broad rescues catch everything, including bugs, so a failed database write and a programming error look the same to the caller.
- Retry is scattered. Deadlock retry is a database setting, and callers add their own retry on top. It is unclear which operations are safe to repeat.
- Errors cross layers without translation. A storage error can surface in a GraphQL response, and a git daemon error can surface as a 500 with its raw message.
- Stale state after a failed transaction is a known problem. The comment in `prioritizable.rb` says ActiveRecord keeps attribute values that MySQL has rolled back.

## Problems

1. **No way to tell retryable from fatal.** A deadlock, a CAS conflict (fundamental 01), a missing repository, and a bug all arrive as exceptions.
2. **Broad rescues hide defects.** Catching everything means a nil dereference becomes a silent fallback.
3. **Internal detail leaks to users.** Raw storage and git messages reach responses.
4. **Retry is unsafe by default.** Without an idempotency rule, a retried push can apply twice.

## Decision

1. **Each layer has its own closed error enum.** There is no shared catch-all. The layers are:
   - `DomainError`: rule violations such as an invalid ref name or a protected branch. It is data, and it is expected.
   - `StorageError`: database failures. Variants are `Conflict` (unique or CAS), `Deadlock`, `Unavailable`, `Other`.
   - `GitError`: daemon failures. Variants are `RefMoved` (CAS failed), `Unreachable`, `Protocol`, `Other`.
   - `ServiceError`: the application-level result. It wraps the three above and adds `Unauthorized` and `NotFound`.
2. **Every error has a kind, and the kind decides behavior.** Each enum implements `kind() -> ErrorKind`, where `ErrorKind` is one of `Client` (4xx), `Conflict` (409), `NotFound` (404), `Retryable` (503), or `Internal` (500). The API layer maps `ErrorKind` to a response. Nothing else maps errors to status codes.
3. **No broad catches.** A `From` conversion may only map a specific source error. Code cannot catch "anything" and continue. Panics are not used for control flow and are caught only at the process boundary, where they become `Internal`.
4. **Retry is explicit and limited to idempotent commands.** Only the storage layer retries `Deadlock`, with bounded backoff. Git writes are retried only through the compare-and-swap in fundamental 01, because the CAS makes a repeated write safe. A `RefMoved` error is never retried automatically: the caller must re-read and decide.
5. **Errors carry context, not text.** Each variant holds typed fields (the repo id, ref name, and expected and actual oid). Messages are built for logs. Callers never match on strings.
6. **Internal detail never leaves the server.** `Internal` and `Retryable` responses carry a generic message and a request id. The full error goes to tracing with the `RepoId` and the operation name.
7. **Transactions own their rollback.** A failed transaction discards its handle. The Rust service never keeps state from a rolled-back transaction, which removes the stale-attribute problem by construction.

## Illustration

```rust
pub enum StorageError {
    Conflict { table: &'static str },
    Deadlock,
    Unavailable,
    Other(String), // logged, never returned to clients
}

pub enum ServiceError {
    Domain(DomainError),
    Storage(StorageError),
    Git(GitError),
    NotFound,
    Unauthorized,
}

impl ServiceError {
    pub fn kind(&self) -> ErrorKind { /* exhaustive match */ }
}
```

The `match` must be exhaustive, so adding a variant forces a decision about its `kind`.

## Consequences

- A caller can tell in one match whether to retry, re-read, or report.
- Adding an error requires choosing its kind. That is intended.
- Some extra conversion code at layer boundaries. This is the cost of translation.
- Fewer error classes. Most of the roughly 710 existing classes collapse into the four enums above.

## Open questions

1. Use the `thiserror` crate for the enums, or write them by hand to keep the core dependency-free?
2. Backoff policy for `Deadlock`: how many attempts and what base delay? Current config is 3 retries.
3. Should `GitError::RefMoved` carry the actual current oid so the caller can re-read without another round trip?

## Depends on

- 01. Ref update is the single transaction boundary (CAS and retry rules).
- 03. Storage engine and schema ownership (the `StorageError` source).

## Next fundamental

05. Concurrency and async runtime boundaries (where tasks run, what can block, and how cancellation interacts with transactions).
