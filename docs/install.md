# Installing a GitVault release

GitVault 0.1 is a pre-release, for evaluation and testing. Read the known limitations in the [changelog](../CHANGELOG.md) before storing anything you care about.

## What a release contains

| File | Contents |
| --- | --- |
| `gitvault-<version>-x86_64-linux.tar.gz` | `gitvault-server`, `gitvault-worker` and `gitvault-admin` |
| `gitvault-web-<version>.tar.gz` | the built web interface (`dist/`) and `dev_server.py` |
| `SHA256SUMS` | checksums of both archives |

Check the downloads before unpacking:

```sh
sha256sum --check SHA256SUMS
```

## Requirements

- Linux x86_64 with glibc 2.34 or later (Debian 12, Ubuntu 22.04 or newer)
- git 2.40 or later
- libxmlsec1 with its OpenSSL backend, and libxml2, used for SAML. On Debian and Ubuntu: `apt install libxmlsec1-openssl libxml2`
- MySQL 8.4, with TLS enabled
- Python 3, only to serve the web interface with `dev_server.py`

## 1. Prepare the database and directories

Create a MySQL database and a user for it. Put the connection URL (`mysql://user:password@host:3306/gitvault`) in a file that only the GitVault user can read:

```sh
install -m 600 /dev/null /etc/gitvault/mysql.url   # then write the URL into it
mkdir -p /var/lib/gitvault/{repos,lfs,keyring}
```

Create the key ring that encrypts secrets such as webhook secrets. Back it up: without it, encrypted values cannot be read.

```sh
gitvault-admin secrets keygen /var/lib/gitvault/keyring
```

Apply the database schema:

```sh
GITVAULT_MYSQL_URL_FILE=/etc/gitvault/mysql.url \
GITVAULT_MYSQL_CA_FILE=/etc/gitvault/mysql-ca.pem \
GITVAULT_SCHEMAS_DIR=/path/to/gitvault/schemas \
GITVAULT_GIT_ROOT=/var/lib/gitvault/repos \
  gitvault-admin migrate
```

The `schemas/` directory is included in the release archive.

## 2. Run the API server

```sh
GITVAULT_BIND=127.0.0.1:8080 \
GITVAULT_API_BASE=https://git.example.com/api \
GITVAULT_WEB_BASE=https://git.example.com \
GITVAULT_GIT_ROOT=/var/lib/gitvault/repos \
GITVAULT_LFS_ROOT=/var/lib/gitvault/lfs \
GITVAULT_MYSQL_URL_FILE=/etc/gitvault/mysql.url \
GITVAULT_MYSQL_CA_FILE=/etc/gitvault/mysql-ca.pem \
GITVAULT_SECRETS_KEYRING=/var/lib/gitvault/keyring \
GITVAULT_IN_PROCESS_DELIVERY=true \
  gitvault-server
```

- `GITVAULT_IN_PROCESS_DELIVERY=true` sends webhooks from the server process. To send them from a separate process instead, run `gitvault-worker` with the same database, key ring and `GITVAULT_WEB_BASE`.
- For git over SSH, add `GITVAULT_SSH_BIND=0.0.0.0:2222` and `GITVAULT_SSH_HOST_KEY=<path to an Ed25519 host key>`.
- At startup the server logs which data is stored in MySQL and which is still kept in memory.
- Every setting is described in [`crates/api/gitvault-server/src/config.rs`](../crates/api/gitvault-server/src/config.rs).

### First admin

Create the first site admin. `create-admin` prints a one-time password for the new account; sign in with it, then change it under **Settings → Password and authentication**:

```sh
GITVAULT_ENV=production \
GITVAULT_MYSQL_URL_FILE=/etc/gitvault/mysql.url \
GITVAULT_MYSQL_CA_FILE=/etc/gitvault/mysql-ca.pem \
GITVAULT_GIT_ROOT=/var/lib/gitvault/repos \
  gitvault-admin create-admin alice alice@example.com
```

- If the server uses `GITVAULT_PASSWORD_PEPPER_FILE`, set it for `gitvault-admin` too, or the password will not verify.
- Running it again never replaces a password the account already has.

### Email

To send account mail (password reset, verification), configure SMTP on the server: `GITVAULT_SMTP_HOST`, `GITVAULT_SMTP_PORT`, `GITVAULT_SMTP_FROM`, and if needed `GITVAULT_SMTP_USERNAME` with `GITVAULT_SMTP_PASSWORD_FILE`. `GITVAULT_SMTP_SECURITY` chooses `starttls` (the default) or `tls`; plaintext needs `GITVAULT_SMTP_ALLOW_PLAINTEXT=true`. The settings are described in [`crates/api/gitvault-server/src/outbound.rs`](../crates/api/gitvault-server/src/outbound.rs).

### Trying it out with sample data

For evaluation, you can instead start the server **once** on the empty database with the development seed:

```sh
GITVAULT_ENV=development \
GITVAULT_DEV_SEED_TOKEN_FILE=/var/lib/gitvault/dev-token \
GITVAULT_DEV_SEED_PASSWORD_FILE=/var/lib/gitvault/dev-password \
  gitvault-server   # plus the settings above
```

This creates the user `dev` with a sample organization and repository, and writes its password and an API token to those files, which must not exist beforehand. On later starts, leave the two seed settings out.

## 3. Serve the web interface

Unpack `gitvault-web-<version>.tar.gz`. Serve `dist/` at the web base address. Forward `/api/` to the API server, and send unknown paths to `index.html`.

For a quick test, the bundled development server does all of this:

```sh
python3 dev_server.py --port 5173 --upstream http://127.0.0.1:8080 --root dist
```

`dev_server.py` is meant for development and testing. For anything public, put GitVault behind a reverse proxy that terminates TLS.

## Upgrading

Stop the server and worker, replace the binaries, run `gitvault-admin migrate` with the new release's `schemas/`, then start them again.
