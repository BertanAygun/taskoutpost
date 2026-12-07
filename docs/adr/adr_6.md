# ADR 6: JSON configuration, persistent storage, and release artifacts

Status: Accepted

Native APK/WinUI distributions are subsequently added by [ADR 9](adr_9.md).
The original server/container delivery and two-mount decisions remain in force.
[ADR 14](adr_14.md) adds environment variable overrides and makes the default
config file, and therefore the `/config` mount, optional.
Date: 2026-12-05

## Context

The app must be practical to deploy as one Docker container. Operators need
editable configuration that includes OIDC settings, separate from database data.
CI must verify changes and produce container images and server executables.

## Decision

Read a validated JSON configuration file at startup. Use two container mounts:
a read-only config directory at `/config`, containing `config.json`, and a
writable database directory at `/data`. Serve bundled frontend assets from the
Rust executable in production.

## Development choices

- Select the JSON file with `--config <path>` or `TASKOUTPOST_CONFIG`; the
  container default is `/config/config.json`. Do not write secrets to logs.
- Configure bind address, public URL, database directory, bootstrap secret,
  OIDC issuer/client ID/client secret, and session lifetime. Reject unknown
  fields and unsafe URLs. HTTP is allowed only for explicit loopback development.
- Apply versioned SQL migrations; enable SQLite WAL, foreign keys, busy timeout,
  and short write transactions. Keep the database and WAL files in the data mount.
- Restart after configuration changes. Configuration is never exposed through
  the API or stored in the database.
- Use multi-stage Docker builds with a non-root runtime. CI runs Rust checks,
  frontend checks, and Playwright against the real server and local OIDC fixture.
- Produce bundled server executables for Linux and Windows, and an amd64 Linux
  container image. Validate Docker changes on pull requests; publish to GHCR and
  attach executable archives to GitHub releases for version tags.
- Alternatives: environment-only settings, a single mixed secrets/data mount,
  a separate database container, frontend CDN dependencies, or native app builds
  before native projects exist.

## Reasons

Separate mounts make secrets read-only while keeping data writable and durable.
Bundled assets allow a standalone executable without a Node.js runtime. Building
artifacts from the same tested source reduces deployment drift.

## Consequences and verification

The config contains a client secret and must have restricted host permissions.
Back up config separately from a consistent SQLite backup; never copy only the
live main database file while WAL is active. Single-replica operation is required.
Android APK and WinUI application packages are deferred until those apps exist;
the Windows artifact in v0.1 is the web server executable, not a WinUI client.

Test invalid configuration, migrations, data persistence across restarts,
container startup with the two mounts, and generated executable smoke behavior.
