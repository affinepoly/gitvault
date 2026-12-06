# Fuzzing and property tests

The parsers of untrusted input have seeded fuzz/property targets in the dev-only crate `crates/testing/gitvault-fuzz`. No fuzzing crate (proptest, arbitrary, libfuzzer-sys) is in the offline registry and `cargo fuzz` and a nightly toolchain are not installed, so inputs come from a small deterministic generator (`src/gen.rs`, xorshift) and the targets run under plain `cargo test`.

Each target has a `check(&[u8])` harness that panics when a property fails, and a `generate(&mut Rng)` input generator (`src/targets/*.rs`). The harnesses take raw bytes, so a libFuzzer target can call them unchanged once `cargo fuzz` is available.

## Targets

| Test (`cargo test -p gitvault-fuzz --test ...`) | Code under test | Properties |
|---|---|---|
| `markdown` | `gitvault-api-meta` markdown renderer and sanitizer, both modes | no panic; bounded time and allocation; output elements, attributes, URL schemes, classes and styles are on the allow-list (independent copy, checked on the re-parsed tree and by a tokenizer-style scan of the text); `id`/`name` carry `user-content-`; time grows linearly on deep and wide nesting |
| `archive` | `gitvault-migrations` `read_tar_gz_limited` | no panic; entry, size and ratio limits hold; allocation bounded by the limits; returned paths are relative and canonical (no `..`, empty, `.` or NUL segment); links and directories dropped |
| `keys` | `gitvault-keys` SSH public keys and `SSHSIG` (plus the deploy-key parser in `gitvault-repo-admin`) | no panic on truncated or malformed input; bounded time and allocation (including the weak-key checks); parsed keys and signatures re-encode to the same value |
| `uri` | `gitvault-oauth` `uri.rs` and `redirect.rs` | no panic; normalisation is idempotent; strict matching never accepts another scheme, userinfo, host, port (localhost aside), path, query or fragment, also judged by a WHATWG parser (`url` crate); permissive matching stays on the host or its subdomains; with fragment rejection no accepted URL has a fragment |
| `git_protocol` | `gitvault-git-transport` pkt-line reader, `ReceiveRequest::parse`, `Report::encode`; `gitvault-git-http` credential and `Git-Protocol` header parsing | no panic; the reader advances and never yields a packet over `LARGE_PACKET_MAX`; the pack is the tail of the body; any report encodes into well-formed packets |
| `http_json` | `POST /lfs/.../objects/batch` over `MemLfs`; the issues, pulls, contents and repository PATCH endpoints of `gitvault_app::app` | structurally random JSON bodies get a 4xx (or 2xx), never a 5xx or a panic; each case gets a fresh in-memory app |

GPG keys and signatures are not fuzzed: they are decoded by the external gpgverify service, so the Rust code has no OpenPGP packet parser. The upload-pack request body is piped to `git upload-pack` unparsed.

The frontend job-log pipeline (`buildStepLog`, `lineRuns`, `ansiInlineStyle`) has a seeded property test in `web/src/views/actions/log-fuzz.test.ts`: nothing throws, every rendered section is text taken from the line in order (no markup can appear), links are http(s) URLs from the line, styles are palette tokens or `rgb()` triples, and time is linear on long lines.

## Short mode

`cargo test --workspace` runs every target with a small default case count (a few seconds each):

    cargo test -p gitvault-fuzz
    cd web && npm test

## Long mode

Raise the case count with `GITVAULT_FUZZ_ITERS`, and pick another base seed with `GITVAULT_FUZZ_SEED` to explore new inputs. Use `--release` for long Rust runs (time limits are set for unoptimised builds, so they only get easier) and `--nocapture` to see the per-target summary:

    GITVAULT_FUZZ_ITERS=1000000 cargo test --release -p gitvault-fuzz --test uri -- --nocapture
    GITVAULT_FUZZ_ITERS=50000 GITVAULT_FUZZ_SEED=7 cargo test --release -p gitvault-fuzz --test markdown -- --nocapture
    cd web && GITVAULT_FUZZ_ITERS=20000 npx vitest run src/views/actions/log-fuzz.test.ts

## Failures

A failing case panics with its seed and saves its input under `target/fuzz-artifacts/<target>/` (`crash-`, `slow-` or `oom-<seed>.bin`). Reproduce it with the printed seed, or replay saved inputs (a file or a directory):

    GITVAULT_FUZZ_SEED=<seed> GITVAULT_FUZZ_ITERS=1 cargo test -p gitvault-fuzz --test <target>
    GITVAULT_FUZZ_INPUT=target/fuzz-artifacts/<target> cargo test -p gitvault-fuzz --test <target>

Turn every finding into a named regression test next to the code it fixes (see the `Found by the gitvault-fuzz ...` tests), with the smallest input that still fails.

Scratch files (the HTTP targets' git repositories) go to `target/fuzz-tmp/`, never the system temp directory.
