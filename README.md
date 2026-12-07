# GitVault

**Self-hosted code hosting, written in Rust.** Git repositories over HTTP and SSH with LFS, issues, pull requests with reviews, branch protection, webhooks, Actions runners, Pages and code scanning, behind a REST API compatible with the legacy GitVault API and a React web interface built on [Primer](https://primer.style).

[![Latest release](https://img.shields.io/github/v/release/affinepoly/gitvault?include_prereleases&label=release)](https://github.com/affinepoly/gitvault/releases)
[![License: AGPL v3+](https://img.shields.io/badge/license-AGPL--3.0--or--later-blue)](LICENSE)

![A merged pull request in the GitVault web interface](docs/images/pull-request.png)

> [!WARNING]
> GitVault is **pre-release software** ([v0.1.1](https://github.com/affinepoly/gitvault/releases/tag/v0.1.1)), meant for evaluation and testing. Don't trust it with data you can't lose yet. The [changelog](CHANGELOG.md) lists the known limitations, and the [roadmap](docs/roadmap/remaining-work.md) shows what comes next.

## Contents

- [Features](#features)
- [Try it in five minutes](#try-it-in-five-minutes)
- [Install a release](#install-a-release)
- [Keep data with MySQL](#keep-data-with-mysql)
- [Git, SSH and LFS](#git-ssh-and-lfs)
- [The REST API](#the-rest-api)
- [How it fits together](#how-it-fits-together)
- [Development](#development)
- [Documentation](#documentation)
- [Contributing](CONTRIBUTING.md) · [Security](#security) · [License](#license)

## Features

| Area | What works today |
| --- | --- |
| **Git hosting** | Clone, fetch and push over smart HTTP and SSH; Git LFS objects and locks; branches, tags, contents, archives, releases with assets |
| **Collaboration** | Issues, labels, milestones; pull requests with reviews, inline comments and merges; timelines, reactions, notifications, search |
| **Policy** | Branch protection, rulesets, collaborators and teams, organizations, deploy keys, autolinks, environments |
| **Automation** | Webhooks with a retrying delivery queue; an Actions runner service that works with the official Actions runner; Pages sites built from a branch; code scanning from uploaded SARIF |
| **Accounts and security** | Passwords (Argon2id), sessions, two-factor authentication, passkeys, classic and fine-grained tokens, SAML and OIDC single sign-on, secrets encrypted at rest with a rotating key ring |
| **Storage** | MySQL 8.4 over TLS for accounts, repositories, issues, pull requests, sign-in, webhooks, releases, checks and more; the git data stays in plain bare repositories on disk |

**Not there yet:** GraphQL; separate API, web and git hosts; container images; `uses:` steps, containers and caches in Actions. Apps, gists, Actions runs and code scanning results are still kept in memory, so they're lost on restart.

## Try it in five minutes

This runs everything in memory, with sample data. Nothing is kept when you stop it.

**You need** Rust 1.100+, git 2.40+, Node.js 22+ with npm, and Python 3. SAML support links against libxmlsec1: on Debian or Ubuntu, `apt install libxmlsec1-dev libxml2-dev pkg-config`. To build without SAML, add `--no-default-features`; SAML responses are then refused.

**1. Start the API server** on port 8080, with a sample user, organization and repository:

```sh
cargo build --release -p gitvault-server
mkdir -p /tmp/gitvault/repos

GITVAULT_BIND=127.0.0.1:8080 \
GITVAULT_API_BASE=http://127.0.0.1:5173/api \
GITVAULT_WEB_BASE=http://127.0.0.1:5173 \
GITVAULT_GIT_ROOT=/tmp/gitvault/repos \
GITVAULT_DEV_SEED_TOKEN_FILE=/tmp/gitvault/dev-token.txt \
GITVAULT_DEV_SEED_PASSWORD_FILE=/tmp/gitvault/dev-password.txt \
GITVAULT_ALLOW_EPHEMERAL_WRITES=true \
  ./target/release/gitvault-server
```

**2. Serve the web interface** on port 5173, in a second terminal:

```sh
cd web && npm ci && npm run build
python3 dev_server.py --port 5173 --upstream http://127.0.0.1:8080
```

**3. Sign in** at <http://127.0.0.1:5173> as **`dev`**, with the password from `/tmp/gitvault/dev-password.txt`. Then open `dev/hello` from the dashboard.

Good to know:
- The seed creates the user `dev`, the organization `devorg` and the repository `dev/hello`, with issues, a pull request and a release. Its two files must not exist before the first start.
- `GITVAULT_ALLOW_EPHEMERAL_WRITES=true` accepts writes that only live in memory. Without it, an in-memory server is read-only.
- If you reach the web server through a port forward on another address, add `--public-base http://<that address>` to `dev_server.py`.
- Every server setting is documented in [`crates/api/gitvault-server/src/config.rs`](crates/api/gitvault-server/src/config.rs).

## Install a release

Each [release](https://github.com/affinepoly/gitvault/releases) has prebuilt **Linux x86_64** binaries (`gitvault-server`, `gitvault-worker`, `gitvault-admin`), the built web interface and SHA-256 checksums. They need glibc 2.34+ (Debian 12, Ubuntu 22.04 or newer), git and libxmlsec1.

[docs/install.md](docs/install.md) walks through it: the database, the key ring, migrations, creating the first admin with `gitvault-admin create-admin`, SMTP for account mail, and serving the web interface.

## Keep data with MySQL

Point the server at a MySQL 8.4 database to keep data across restarts. The connection URL goes in a file only you can read:

```sh
GITVAULT_MYSQL_URL_FILE=/path/to/mysql.url \
GITVAULT_MYSQL_CA_FILE=/path/to/mysql-ca.pem \
GITVAULT_ENV=development GITVAULT_MIGRATE_ON_START=true \
  ./target/release/gitvault-server   # plus the settings above, without GITVAULT_ALLOW_EPHEMERAL_WRITES
```

- `GITVAULT_MIGRATE_ON_START=true` applies `schemas/` at startup, in development and test only. Elsewhere, run `gitvault-admin migrate` first.
- At startup the server logs which data is stored in MySQL and which is still in memory.
- On MySQL, the development seed runs only on an empty database.

## Git, SSH and LFS

Repositories are served at `{web base}/{owner}/{repo}.git`, including through the development web server:

```sh
git clone http://127.0.0.1:5173/dev/hello.git
```

- **HTTPS pushes:** use any user name, and a token as the password. The seed writes one to `/tmp/gitvault/dev-token.txt`.
- **SSH:**
  1. Start the server with `GITVAULT_SSH_BIND=127.0.0.1:2222` and `GITVAULT_SSH_HOST_KEY=/tmp/gitvault/ssh_host_ed25519`. In development, add `GITVAULT_SSH_GENERATE_HOST_KEY=true` to create the host key.
  2. Add your public key with `POST /user/keys`. The account needs an email first: `POST /user/emails`.
  3. Clone `ssh://git@127.0.0.1:2222/dev/hello.git`.
- **LFS:** set `GITVAULT_LFS_ROOT` to an existing directory.

## The REST API

The API follows the legacy GitVault REST API: the same paths, JSON shapes and status codes, so existing clients and scripts should work against it.

```sh
TOKEN=$(cat /tmp/gitvault/dev-token.txt)
curl -H "Authorization: Bearer $TOKEN" http://127.0.0.1:8080/repos/dev/hello
curl -H "Authorization: Bearer $TOKEN" http://127.0.0.1:8080/repos/dev/hello/pulls/3
```

Some legacy routes are not served yet. Each one is listed in [`tools/legacy-routes/unserved.tsv`](tools/legacy-routes/unserved.tsv), which a test keeps current.

## How it fits together

```mermaid
flowchart LR
  browser[Browser] --> web["Web interface<br/>(React + Primer)"]
  web -- "/api" --> server
  gitclient[git client] -- "HTTP / SSH / LFS" --> server
  runner[Actions runner] --> server
  server["gitvault-server<br/>REST API, git, SSH, sign-in"] --> mysql[(MySQL 8.4)]
  server --> repos[(Bare git repositories)]
  worker["gitvault-worker<br/>webhooks, background jobs"] --> mysql
  admin["gitvault-admin<br/>migrations, admins, key ring"] --> mysql
```

- **`gitvault-server`** serves the REST API, git over HTTP and SSH, LFS, web sign-in and the Actions runner protocol. It can also deliver webhooks itself, with `GITVAULT_IN_PROCESS_DELIVERY=true`.
- **`gitvault-worker`** runs background consumers, such as webhook delivery, from the same database.
- **`gitvault-admin`** applies migrations, creates admins and manages the secrets key ring.
- Every ref update, from a push or the API, goes through one path in `gitvault-core`, so protection rules and hooks apply the same way everywhere.

## Development

| Task | Command |
| --- | --- |
| Backend tests | `cargo test --workspace` |
| Lints | `cargo clippy --workspace --all-targets -- -D warnings` |
| Web type check, lints and unit tests | `cd web && npm run typecheck && npm run lint && npm test` |
| Web app with live reload | `cd web && npm run dev` |
| Web app on sample data, without a server | `cd web && VITE_GITVAULT_MOCK=1 npm run dev` |
| End-to-end browser tests | `cd web && npm run e2e` (see [web/e2e/README.md](web/e2e/README.md)) |
| MySQL integration tests | `GITVAULT_TEST_MYSQL_URL=mysql://user:pass@127.0.0.1:3306/gitvault_test cargo test --workspace -- --ignored` |

The MySQL tests create and drop tables, so give them a disposable database.

### Repository layout

| Path | Contents |
| --- | --- |
| `crates/core` | shared types, authorization, setup, and the single path for every ref update |
| `crates/domain` | domain logic: users, organizations, repositories, issues, pull requests, Actions, code scanning, search and more |
| `crates/adapters` | git, MySQL, SAML and outbound adapters |
| `crates/api` | the HTTP API crates, the assembled application (`gitvault-app`), and the server, worker and admin binaries |
| `crates/testing` | seeded fuzz and property tests ([fuzzing](docs/testing/fuzzing.md)) |
| `schemas` | MySQL schema migrations, one folder per database |
| `web` | the React web interface |
| `docs` | design decisions, parity notes, install guide and roadmap |
| `tools` | route parity tools and other helpers |

## Documentation

- [Install guide](docs/install.md): running a release
- [Changelog](CHANGELOG.md): what changed, and the known limitations
- [Roadmap](docs/roadmap/remaining-work.md): the remaining work, in priority order
- [Workspace guide](docs/README.md): the crates in detail, and what is in and out of scope
- [Design decisions](docs/fundamentals/) and [parity with the legacy system](docs/parity/)
- [Web interface](web/README.md)
- [Contributing](CONTRIBUTING.md): how to report bugs, propose changes and send pull requests

## Security

Please report vulnerabilities **privately**, through GitHub's private vulnerability reporting, as described in [SECURITY.md](SECURITY.md). Don't open public issues for them.

## License

GitVault is free software: you can redistribute it and/or modify it under the terms of the [GNU Affero General Public License](LICENSE), version 3 or (at your option) any later version. If you run a modified GitVault as a network service, the AGPL requires you to offer its source code to the service's users.
