# Running Task Outpost

The deployment is a Rust web server with a bundled React UI and SQLite storage.
Separate Android and WinUI apps connect to it; see [native app setup](native-apps.md).
Linux/Windows server executable archives differ from the WinUI app ZIP.

## Pocket ID setup

1. In Pocket ID, create an OIDC client for Task Outpost as a **confidential**
   client. Keep its client ID and client secret.
2. Register exactly `https://tasks.example.com/auth/callback`, replacing the
   origin with your app's public URL. For Vite development, register
   `http://127.0.0.1:5173/auth/callback`; for a local standalone executable,
   register `http://127.0.0.1:3000/auth/callback`.
3. Allow the appropriate users/groups on the client's Access tab. Pocket ID's
   access restriction and Task Outpost's account approval are separate controls.
4. Put the issuer origin, client ID, and client secret in the JSON configuration.
   The issuer is normally `https://id.example.com`, **not** the full
   `.well-known/openid-configuration` URL.

The issuer must match Pocket ID's discovery document exactly, including whether
it has a trailing slash. The app preserves the configured issuer string rather
than normalizing it.

The app discovers provider endpoints and requests `openid profile email`.
It refreshes metadata and signing keys during sign-in to handle key rotation.
Pocket ID must return an email claim in the ID token. Name falls back from `name`
to `preferred_username` to email. Identity is issuer plus subject, never email.
The issuer must be reachable from both your browser and the server/container.
Use valid TLS certificates; certificate validation is not disabled.

Sign-in uses PKCE, state, nonce, and signed token validation. The app does not
keep provider access/refresh tokens. Signing out ends the Task Outpost session,
not the Pocket ID session. Provider changes or revoked Pocket ID access do not
automatically revoke existing Task Outpost sessions: disable the local account
or wait for session expiry (seven days by default).

## Docker

From the source repository, configure the app with a config file, an
environment file, or both; environment variables override the file. For an
environment file, copy `taskoutpost.example.env` to `taskoutpost.env` (ignored
by Git) and replace its values. For a config file, copy
`config\config.example.json` to `config\config.json` and edit it. Either way,
replace both OIDC values and the bootstrap
secret, set your HTTPS public URL, and retain `/data` as the database directory.
For example, generate a random bootstrap secret in PowerShell:

```powershell
[Convert]::ToHexString([System.Security.Cryptography.RandomNumberGenerator]::GetBytes(32))
```

Keep the real config and environment files out of Git and restrict their host
permissions. The app process (UID/GID `10001:10001`) needs read access to
`config.json`; Compose reads `taskoutpost.env` itself. Do not mount real
configuration into CI or a public test environment.

```powershell
docker compose up --build -d
```

The Compose service has two mount points:

| Container path | Mapping | Purpose |
| --- | --- | --- |
| `/config` | `.\config`, read-only, optional | Contains `config.json`, including OIDC secrets. Created empty if missing; without `config.json`, settings come from environment variables. |
| `/data` | `taskoutpost-data` named volume | SQLite database, migrations, session records, and WAL files. |

Compose exposes the service on `127.0.0.1:8080`. Put an HTTPS reverse proxy in
front and route the entire origin, including `/auth` and `/api`, to this port.
The configured `public_url` is the external HTTPS origin. Forwarded headers do
not override it. The app supports one origin and no URL subpath.

The runtime is non-root and contains no Node.js runtime or database service.
The bundled health check probes port 3000; if you change the container bind
port, override the health check and port mapping too. A named data volume
inherits the image's writable ownership. If replacing it with a host bind mount,
grant UID/GID 10001 access to the data directory.

CI publishes images to `ghcr.io/bertanaygun/taskoutpost` on main pushes and version
tags, after checks pass. Use the `main` tag for development or a version tag for a
release. To use a published image instead of a source build, set the Compose
`image` accordingly and run `docker compose up -d --no-build`.

### Sample Compose file for the published image

[`deploy/compose.example.yaml`](../deploy/compose.example.yaml) runs the published
image without a source checkout. It reads settings from
[`deploy/stack.env`](../deploy/stack.env), the env file name Portainer uses for
stack variables, and both secrets from Compose secret files, so no `/config`
mount is needed:

```sh
mkdir -p taskoutpost/secrets && cd taskoutpost
# Save deploy/compose.example.yaml here as compose.yaml and deploy/stack.env
# as stack.env, then edit the values in stack.env.
openssl rand -hex 32 > secrets/bootstrap_secret
printf '%s' 'your-oidc-client-secret' > secrets/oidc_client_secret
sudo chown 10001:10001 secrets/* && sudo chmod 400 secrets/*
docker compose up -d
```

Compose mounts secret files with their host ownership and permissions, so the
`chown` lets the app user (UID 10001) read them. To use a `config.json` as well,
mount its folder at `/config` read-only as in the repository's `compose.yaml`;
environment variables still override it.

## Standalone executable

Extract the matching CI/release archive. Copy `config.local.example.json` to
`config.json`, change `public_url` to `http://127.0.0.1:3000`, set your real OIDC
values and bootstrap secret, and keep a writable local database directory.
Register the matching callback in Pocket ID.

```powershell
.\taskoutpost.exe --config .\config.json
```

On Linux, use the `taskoutpost` executable with the same `--config` option.
Linux executable archives are built on the CI runner and require a compatible
glibc; use the Debian-based Docker image for a predictable Linux runtime.
Windows may require the Microsoft Visual C++ x64 runtime.

The default config path is `/config/config.json`, overridable with
`TASKOUTPOST_CONFIG` or `--config`. Relative database directories resolve against
the process's working directory. Configuration is read at startup; restart after
editing it. The app fails startup on invalid settings, unavailable OIDC discovery,
or migration/storage errors.

## Configuration fields

Every field can be set in `config.json`, through its environment variable, or
both; an environment variable overrides the file. If the default
`/config/config.json` does not exist, the app starts from environment variables
alone. A file named by `--config` or `TASKOUTPOST_CONFIG` must exist.

| Field | Environment variable | Meaning |
| --- | --- | --- |
| `bind` | `TASKOUTPOST_BIND` | IP address and port for the HTTP listener. |
| `public_url` | `TASKOUTPOST_PUBLIC_URL` | External origin with no path, query, credentials, or fragment. |
| `database_directory` | `TASKOUTPOST_DATABASE_DIRECTORY` | Writable directory containing `taskoutpost.db` and its sidecar files. |
| `bootstrap_secret` | `TASKOUTPOST_BOOTSTRAP_SECRET` or `TASKOUTPOST_BOOTSTRAP_SECRET_FILE` | At least 32 bytes; generate a random value before first startup. Keep it after bootstrap. |
| `session_hours` | `TASKOUTPOST_SESSION_HOURS` | Optional lifetime, 1-720 hours; defaults to 168. |
| `allow_insecure_loopback` | `TASKOUTPOST_ALLOW_INSECURE_LOOPBACK` | `true` or `false`; defaults to false. Permits HTTP URLs only on loopback for local development/tests. |
| `oidc.issuer` | `TASKOUTPOST_OIDC_ISSUER` | Trusted issuer origin, or issuer URL with a path when required by the provider. |
| `oidc.client_id` | `TASKOUTPOST_OIDC_CLIENT_ID` | Confidential client ID. |
| `oidc.client_secret` | `TASKOUTPOST_OIDC_CLIENT_SECRET` or `TASKOUTPOST_OIDC_CLIENT_SECRET_FILE` | Confidential client secret; only used server-side. |
| `oidc.display_name` | `TASKOUTPOST_OIDC_DISPLAY_NAME` | Sign-in button label; defaults to `OpenID Connect`. |

The `_FILE` variants read the secret from a file, such as a Docker secret under
`/run/secrets`, and ignore trailing line breaks. Setting both a variable and its
`_FILE` variant, or setting a variable to an empty value, stops startup. Values
in environment variables are visible to anyone who can inspect the container, so
prefer the config file or `_FILE` variants for the two secrets. Startup logs the
names of the variables that were applied, never their values.

Unknown file fields are rejected, including misspellings. Other `TASKOUTPOST_*`
variables are not configuration and are ignored, so check variable names when a
setting seems not to apply. Do not use loopback HTTP development mode for an
internet-facing deployment. Production uses HTTPS and Secure, HttpOnly,
SameSite=Lax session cookies.

Log verbosity is not part of the configuration file. Set the standard
`RUST_LOG` variable instead; it defaults to `info`. For example,
`RUST_LOG=debug` raises everything, while `RUST_LOG=info,taskoutpost=debug`
raises only the application's own logs, and `RUST_LOG=warn` reduces output.
Library debug and trace logs, such as SQL statements, are verbose and can expose
more operational detail, so prefer the narrower form and revert after
troubleshooting. Startup logs `Logging configured filter=...` with the filter in
effect; if that line still shows `info`, the variable did not reach the
container (recreate it after editing the env file) or was invalid, which also
logs a warning. At debug level each request is logged with its method, route
(such as `/auth/native/{id}`), status, and duration, never its query string or
path parameter values.

Startup also logs `Public URL configured public_origin=...`. Browser sign-in and
every change are rejected with "This action is not permitted" when the
browser's `Origin` differs from this value, and the server logs
`Request rejected: Origin does not match public_url` with the expected and
received origins. Set `public_url` to exactly the scheme and host users open,
including a non-default port, and make sure the reverse proxy forwards the
`Origin` header unchanged.

### Reading logs remotely

The server keeps its most recent log lines (up to 10,000 lines or 4 MiB, at most
debug level) in memory and serves them to the operator at `GET /log`. Send the
bootstrap secret as a Bearer token; the endpoint returns `401` otherwise and
does not use sign-in sessions:

```sh
# Recent lines as plain text
curl -fsS -H "Authorization: Bearer $(cat secrets/bootstrap_secret)" \
  https://tasks.example.com/log
# Only lines after the X-Log-Cursor value of a previous response
curl -fsS -D - -H "Authorization: Bearer $(cat secrets/bootstrap_secret)" \
  "https://tasks.example.com/log?since=42"
# Stream new lines until interrupted
curl -fsSN -H "Authorization: Bearer $(cat secrets/bootstrap_secret)" \
  "https://tasks.example.com/log?follow=true"
```

The buffer is cleared on restart, so use `docker logs` for earlier output.
Reverse proxies may close an idle `follow` stream; poll with `since` instead
when that happens. Anyone with the bootstrap secret can read these logs, so keep
it private and rotate it by changing the secret and restarting. See
[ADR 16](adr/adr_16.md).

## First admin and user management

On a new installation, enter the bootstrap secret in the sign-in form before
signing in with Pocket ID. The first completed, validated enrollment becomes the
admin, atomically; simultaneous attempts cannot create multiple first admins.
Bootstrap state persists in the database and is not reset when a user is disabled.

Later users sign in once and receive an awaiting-approval message, without a
session. The admin opens **Users** to approve them. Users must then sign in again.
Admins can enable/disable users and change roles; the last active admin cannot be
disabled or demoted. Disabling an account revokes its sessions.

**Profile** allows display-name edits. Email is read-only and refreshes from the
provider at sign-in; local display-name edits are retained. Admin user management
does not grant access to users' private tasks.

If the last admin loses access to the identity provider, recover the original
provider identity or restore a known-good backup. There is intentionally no
unauthenticated admin-reset route.

## Storage, backup, and upgrades

Creation/completion instants are UTC; the UI formats them locally. Due dates are
calendar dates evaluated in each user's confirmed IANA timezone, not the server
timezone. Completing an already-completed occurrence keeps its original
completion timestamp. Tags can be added at creation with `#tag` ([ADR 17](adr/adr_17.md)); tag
renaming/deletion, schedule edits, API keys, and MCP are not available yet.

**Upgrading from v0.1:** migration `0003_scheduling` replaces the `tasks` table
with task definitions and occurrences. Existing tasks keep their IDs, titles, and
timestamps and appear as undated occurrences. Back up the data directory first;
an older binary cannot open the migrated database. Each user must confirm a
timezone before dated tasks can be created or shown.

Keep a separate protected backup of the JSON config. For a simple consistent
database backup, stop the app and copy the **whole** data directory or take a
volume snapshot, then restart it. For Compose, one PowerShell example is:

```powershell
$container = docker compose ps --all --quiet taskoutpost
docker compose stop taskoutpost
docker cp "${container}:/data" .\backup-data
docker compose start taskoutpost
```

Use a new backup destination each time. Do not copy just the main live database
file: WAL contents may not have been checkpointed. For online backups, use a
SQLite-consistent backup tool. Backups contain private tasks and user information.

Restore only while the app is stopped. Copy the full saved data into the data
volume, restore config separately, and ensure the data is owned by UID/GID 10001.
Validate the restored installation before removing the backup. Session state is
also restored, so an unexpired session may become usable again.

Migrations apply automatically at startup. Every release upgrades a database
from any earlier release directly, without data loss or manual steps (ADR 15);
skipping versions is supported. Back up before upgrading anyway. An older
binary may not understand a newer schema; rollback means restoring a compatible
database backup along with the prior binary/image. Running multiple replicas or
sharing a live SQLite database across network filesystems is unsupported.
