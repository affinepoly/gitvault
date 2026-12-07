# GitVault

GitVault is a code hosting platform: repositories, issues, pull requests with reviews, branch protection and rulesets, Actions, webhooks, search and organizations. This repository contains a Rust rewrite of the backend, an HTTP API compatible with the legacy REST API, and a React web interface built on [Primer](https://primer.style).

![A merged pull request in the GitVault web interface](docs/images/pull-request.png)

> **Status:** pre-release ([v0.1.0](https://github.com/affinepoly/gitvault/releases/tag/v0.1.0)), for evaluation and testing. On MySQL most data survives restarts; a few domains (apps, gists, Actions runs, code scanning results) are still kept in memory. Git clone, fetch and push work over HTTP and SSH, with Git LFS. See the [changelog](CHANGELOG.md) for known limitations and the [roadmap](docs/roadmap/remaining-work.md) for what comes next.

## Install a release

Prebuilt Linux x86_64 binaries and the built web interface are attached to each [release](https://github.com/affinepoly/gitvault/releases). See [docs/install.md](docs/install.md).

## Requirements

- Rust 1.100 or later (`rustup`)
- git 2.40 or later (the server drives the git command line)
- Node.js 22 or later and npm, for the web interface
- Python 3, for the development web server
- Optional: MySQL 8.4, for the storage integration tests
- libxmlsec1 with its OpenSSL backend and libxml2, for SAML single sign-on
  (on by default in `gitvault-server`; build it with `--no-default-features`
  to leave SAML out, and every SAML response is then refused). Debian and
  Ubuntu: `apt install libxmlsec1-dev libxml2-dev pkg-config` to build;
  `libxmlsec1-openssl` (pulled in by `libxmlsec1-dev`) at run time

## Quick start

### 1. Build and run the API server

```sh
cargo build --release -p gitvault-server

mkdir -p /tmp/gitvault/repos
GITVAULT_BIND=127.0.0.1:8080 \
GITVAULT_API_BASE=http://127.0.0.1:5173/api \
GITVAULT_WEB_BASE=http://127.0.0.1:5173 \
GITVAULT_GIT_ROOT=/tmp/gitvault/repos \
GITVAULT_DEV_SEED_TOKEN_FILE=/tmp/gitvault/dev-token.txt \
GITVAULT_ALLOW_EPHEMERAL_WRITES=true \
  ./target/release/gitvault-server
```

- `GITVAULT_DEV_SEED_TOKEN_FILE` loads sample data: a user `dev`, an organization `devorg` and a repository `dev/hello` with issues and a pull request. The server writes a token for `dev` to that file. The file must not exist beforehand.
- `GITVAULT_ALLOW_EPHEMERAL_WRITES=true` accepts writes even though they are kept in memory. Leave it out for a read-only server.
- Every setting is listed in [`crates/api/gitvault-server/src/config.rs`](crates/api/gitvault-server/src/config.rs).

#### Run on MySQL

To keep data across restarts, point the server at a MySQL 8 database. Put the connection URL in a file that only you can read:

```sh
GITVAULT_MYSQL_URL_FILE=/path/to/mysql.url \
GITVAULT_ENV=development GITVAULT_MIGRATE_ON_START=true \
  ./target/release/gitvault-server   # plus the settings above
```

- `GITVAULT_MIGRATE_ON_START=true` applies `schemas/` at startup. It is accepted only in development and test. Elsewhere, run `gitvault-admin migrate` first.
- At startup the server lists which domains are stored in MySQL and which are still in memory. Writes are accepted without `GITVAULT_ALLOW_EPHEMERAL_WRITES`.
- On MySQL the development seed runs only on an empty database.

### 2. Build and serve the web interface

```sh
cd web
npm ci
npm run build
python3 dev_server.py --port 5173 --upstream http://127.0.0.1:8080
```

The development server serves the built app and forwards `/api/*`, `/avatars/*` and the git and LFS paths to the API server.

When you reach it through a port forward (socat, `ssh -L`) on a different address, add `--public-base http://127.0.0.1:5173`. The server's absolute URLs are then rewritten to the address your browser uses.

### 3. Sign in

Open <http://127.0.0.1:5173>. With `GITVAULT_DEV_SEED_PASSWORD_FILE=/tmp/gitvault/dev-password.txt` set on the server's first start, sign in as `dev` with the password from that file. Or open <http://127.0.0.1:5173/login/token> and paste the token from `/tmp/gitvault/dev-token.txt`. Then open `dev/hello` from the dashboard.

### Clone and push

Repositories are served to git at `{web base}/{owner}/{repo}.git`, through the development server too:

```sh
git clone http://127.0.0.1:5173/dev/hello.git
```

Pushes need a token: use any user name and the token as the password. For SSH, start the server with `GITVAULT_SSH_BIND=127.0.0.1:2222`, `GITVAULT_SSH_HOST_KEY=/tmp/gitvault/ssh_host_ed25519` and, in development, `GITVAULT_SSH_GENERATE_HOST_KEY=true`. Add your public key with `POST /user/keys` (the account needs an email first, `POST /user/emails`), then clone `ssh://git@127.0.0.1:2222/dev/hello.git`. Set `GITVAULT_LFS_ROOT` to an existing directory to enable Git LFS.

### Using the API directly

```sh
TOKEN=$(cat /tmp/gitvault/dev-token.txt)
curl -H "Authorization: Bearer $TOKEN" http://127.0.0.1:8080/repos/dev/hello
curl -H "Authorization: Bearer $TOKEN" http://127.0.0.1:8080/repos/dev/hello/pulls/3
```

## Development

| Task | Command |
|---|---|
| Backend tests | `cargo test --workspace` |
| Lints | `cargo clippy --workspace --all-targets -- -D warnings` |
| Web type check, lints and unit tests | `cd web && npm run typecheck && npm run lint && npm test` |
| Web app with live reload | `cd web && npm run dev` |
| Web app on sample data, without a server | `cd web && VITE_GITVAULT_MOCK=1 npm run dev` |
| End-to-end browser tests | `cd web && npm run e2e`; see `web/e2e/README.md` |
| MySQL integration tests | `GITVAULT_TEST_MYSQL_URL=mysql://user:pass@127.0.0.1:3306/gitvault_test cargo test --workspace -- --ignored` |

Use a disposable database for the MySQL tests: they create and drop tables.

## Repository layout

| Path | Contents |
|---|---|
| `crates/core` | shared types, authorization, and the single path for every ref update |
| `crates/domain` | domain logic: users, organizations, repositories, issues, pull requests, Actions, search and more |
| `crates/adapters` | git and MySQL adapters |
| `crates/api` | HTTP API crates, the assembled application (`gitvault-app`), the server and the worker |
| `crates/testing` | seeded fuzz and property tests ([fuzzing](docs/testing/fuzzing.md)) |
| `web` | the React web interface |
| `docs` | design decisions, parity notes, roadmap |
| `tools` | route parity tools and other helpers |

## Documentation

- [Workspace guide](docs/README.md): crates in detail, what is in and out of scope
- [Roadmap](docs/roadmap/remaining-work.md): the remaining work, in priority order
- [Design decisions](docs/fundamentals/)
- [Parity with the legacy system](docs/parity/)
- [Web interface](web/README.md)

## Security

Please report vulnerabilities privately, as described in [SECURITY.md](SECURITY.md).

## License

GitVault is free software: you can redistribute it and/or modify it under the terms of the [GNU Affero General Public License](LICENSE), version 3 or (at your option) any later version. If you run a modified GitVault as a network service, the AGPL requires you to offer its source code to the service's users.
