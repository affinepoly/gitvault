# Contributing to GitVault

Thanks for helping. This guide covers how to report problems, propose changes, and get a pull request merged.

> [!IMPORTANT]
> **Security vulnerabilities:** don't open an issue. Report them privately, as described in [SECURITY.md](SECURITY.md).

## Ways to help

- **Report a bug:** use the [bug report form](https://github.com/affinepoly/gitvault/issues/new?template=bug_report.yml). Steps to reproduce, the version or commit, and whether you run on MySQL or in memory help most.
- **Report an API difference:** GitVault aims to match the legacy REST API. A route that answers differently (status code, JSON shape, missing field) is a bug: use the [API compatibility form](https://github.com/affinepoly/gitvault/issues/new?template=api_compatibility.yml). Check [`tools/legacy-routes/unserved.tsv`](tools/legacy-routes/unserved.tsv) first; routes listed there are known to be missing.
- **Suggest a feature:** use the [feature request form](https://github.com/affinepoly/gitvault/issues/new?template=feature_request.yml). Work follows the [roadmap](docs/roadmap/remaining-work.md), so say where your idea fits in it.
- **Send a pull request:** for anything larger than a small fix, open an issue first, so we can agree on the approach before you spend time on it.

## Scope

GitVault ports the legacy platform; it doesn't invent new product surface. Before proposing a feature, check:

- the [roadmap](docs/roadmap/remaining-work.md), which sets the order of the remaining work;
- the [out-of-scope list](docs/README.md#out-of-scope): Copilot and the AI/model features (Spark included), Codespaces, and the legacy web frontend are not ported;
- that GitVault has no hosted CI: run the checks below locally.

## Set up

Follow [Try it in five minutes](README.md#try-it-in-five-minutes) in the README. You need Rust 1.100+, git 2.40+, Node.js 22+ with npm, Python 3 and libxmlsec1. MySQL 8.4 is optional, for the storage tests.

## Before you open a pull request

Run the same checks maintainers run:

```sh
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings

cd web
npm run typecheck && npm run lint && npm test
```

And, when your change needs them:

- **Storage changes:** the MySQL suites against a disposable database (they create and drop tables):
  ```sh
  GITVAULT_TEST_MYSQL_URL=mysql://user:pass@127.0.0.1:3306/gitvault_test cargo test --workspace -- --ignored
  ```
- **Web interface changes:** the end-to-end browser tests ([web/e2e/README.md](web/e2e/README.md)), and before and after screenshots in the pull request.
- **New or changed routes:** the route parity test (`cargo test -p gitvault-app --test route_parity`). If a route becomes served, remove it from `tools/legacy-routes/unserved.tsv`.

## Code guidelines

### Rust

- **Structs and impls:** put logic on a `pub struct` with an `impl`. Free functions are for `main` and a few small helpers.
- **Documentation:** document public items with rustdoc. Start with a one-line summary, then the sections that apply:
  ```rust
  /// Sets a random password for `user` unless one is already stored.
  ///
  /// # Parameters:
  /// - `store`: the sign-in store the server reads.
  /// - `user`: the user id.
  ///
  /// # Note
  /// Never replaces a password the user chose.
  ///
  /// # Returns
  /// The new password, to show once; `None` when the user already had one.
  ///
  /// # Errors
  /// When the store cannot be read or written.
  ```
- **Crate layout:** crates live in their layer's folder (`crates/core`, `crates/domain`, `crates/adapters`, `crates/api`). Storage goes in the single `gitvault-store-mysql` crate, one folder per domain.
- **New crates:** declare `license.workspace = true`.
- **Dependencies:** must be compatible with the AGPL-3.0-or-later.
- **Legacy behaviour:** match the legacy behaviour, and cite the legacy file and lines in a comment when the reason isn't obvious.
- **Secrets:** never log or echo secrets, tokens or connection URLs, including in error messages.

### Web interface

- **Primer:** use [Primer](https://primer.style) React components, and match the legacy interface.
- **Accessibility:** keep pages accessible. Label controls, use landmarks and headings, and mark loading regions with `aria-busy`.

### Tests

- **Bug fixes:** come with a test that fails without the fix.
- **Storage code:** gets a MySQL integration test. Mark it `#[ignore]`, as the existing ones are, so it only runs with a database.

## Commits and pull requests

- **Commits:** keep each one focused, with a message that says what changed and why. An imperative summary line works well, for example `Pulls: a merged pull request is never reopened by a stale write`.
- **Size:** keep pull requests reviewable. Split large work into steps that each build and pass the tests.
- **Changelog:** add user-visible changes under `## [Unreleased]` in [CHANGELOG.md](CHANGELOG.md).
- **Review:** describe what you tested in the pull request. A maintainer reviews it, and may ask for changes before merging.

## License of contributions

GitVault is licensed under the [GNU AGPL v3 or later](LICENSE). By contributing, you agree that your contribution is licensed under the same terms.
