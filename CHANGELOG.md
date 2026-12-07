# Changelog

All notable changes to GitVault are recorded here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow [Semantic Versioning](https://semver.org/). Before 1.0, minor versions may contain breaking changes.

## [0.1.1] - 2026-12-07

### Added

- `gitvault-admin create-admin <login> <email>` prints a one-time password for the new admin, so a fresh install can sign in without email or the development seed. It is set only when the account has no password yet, and is hashed with the server's pepper (`GITVAULT_PASSWORD_PEPPER_FILE`, now also read by `gitvault-admin`).

### Fixed

- On MySQL, `gitvault-admin create-admin` failed with "the user store does not persist site_admin". Site admin is now stored (`users.gh_role = 'staff'`).
- Repository responses report `open_issues_count` and `open_issues` (open issues and pull requests) instead of 0 on `GET /repos/{owner}/{repo}` and other single-repository responses. Repository lists still report 0.
- Issue and pull request lists: while a new filter loads, the list is marked busy (`aria-busy`). Screen readers and automated tests no longer read the previous, unfiltered rows as the result.

### Documentation

- The 0.1.0 notes said GitVault could not send email. It can: with SMTP configured (`GITVAULT_SMTP_HOST` and related settings), password reset and other account mail are sent. The install guide now covers SMTP and `create-admin`.

## [0.1.0] - 2026-12-07

First pre-release of the Rust rewrite. It is meant for evaluation and testing, not for production data.

### Added

- **API server** (`gitvault-server`): an HTTP API compatible with the legacy REST API, covering repositories, contents, branches and tags, issues, labels, milestones, pull requests with reviews and merges, branch protection and rulesets, collaborators and teams, organizations, webhooks, deploy keys, autolinks, releases with assets, environments, secrets and variables, search, and rate limits.
- **Git hosting:** clone, fetch and push over HTTP and SSH, with Git LFS (batch API, objects and locks).
- **Web interface:** a React interface on Primer for the dashboard, repositories, code browsing, issues, pull requests (with inline review comments), settings, organizations and search.
- **Sign-in:** passwords (Argon2id), web sessions, two-factor authentication, passkeys, personal access tokens (classic and fine-grained), and SAML and OIDC single sign-on for organizations.
- **MySQL storage:** accounts, organizations, repositories, issues, pull requests, sign-in, webhooks and their deliveries, releases, checks, commit comments, notifications, repository settings and admin, LFS, SSO and Pages history. The connection uses TLS (`GITVAULT_MYSQL_CA_FILE`).
- **Webhook delivery:** a queue with retries and a delivery log, sent by the server in-process or by `gitvault-worker`. Hook secrets are encrypted with a deployment key ring.
- **Engines:**
  - **Pages:** builds a site from a branch and serves it with a sandboxing CSP.
  - **Actions:** a runner service compatible with the official Actions runner. Workflow runs, jobs, logs with secrets masked, and fork pull requests kept from secrets and variables.
  - **Code scanning:** SARIF upload, analyses, alerts with fix, dismiss and reopen, and pull request check runs.
- **Admin tool** (`gitvault-admin`): database migrations and key ring management (`secrets keygen`, `secrets reencrypt`).

### Known limitations

- **Some data is still kept only in memory** and is lost on restart: apps, gists, Actions runs and runners, and code scanning results. At startup the server lists which domains are stored in MySQL and which are not.
- **First admin:** on a new install, the first admin comes from `gitvault-admin create-admin` (a one-time password from 0.1.1 on) or the development seed. Account mail needs SMTP (see [docs/install.md](docs/install.md)).
- **One host only:** the API, web interface and git are served from one deployment. Separate hosts come later.
- **No GraphQL API yet.**
- **Part of the legacy API is not served yet.** The unserved routes are listed in [`tools/legacy-routes/unserved.tsv`](tools/legacy-routes/unserved.tsv).
- **Actions:**
  - Steps run as shell commands. `uses:` actions, containers, artifacts, caches, concurrency groups and schedules are not supported yet.
  - Logs arrive when a step finishes, not live.
- **Code scanning** accepts uploaded SARIF only; GitVault runs no analysis tool.
- **Packaging:** Linux x86_64 binaries only. No container images or distribution packages yet.

See the [roadmap](docs/roadmap/remaining-work.md) for what comes next.

[0.1.1]: https://github.com/affinepoly/gitvault/releases/tag/v0.1.1
[0.1.0]: https://github.com/affinepoly/gitvault/releases/tag/v0.1.0
