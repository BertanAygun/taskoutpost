# Development plan

## Goals and boundaries

Deliver a small, understandable Todoist alternative that is useful to one family,
teaches practical Rust, and runs without a separately managed database. Prioritize
correct recurrence, durable history, and easy self-hosting over feature count.

The first Rust/web implementation and online-first Kotlin/Compose Android and
C#/WinUI Windows clients now exist.

Follow [the development flow](development-flow.md) for implementation and
automated verification. Agreed designs and their rationale are recorded in the
[ADR index](adr/index.md); acceptance of an ADR does not imply implementation.

## Current first-version scope

The original expanded roadmap below is **not** the v0.1 acceptance scope.
ADRs 5-9 narrow and clarify the initial delivery:

- Pocket ID-compatible OIDC, controlled first-admin bootstrap, pending-user
  approval, roles, disablement, display-name edits, and provider-managed email.
- Private tasks with creation/completion timestamps and idempotent completion.
  ADR 13 since replaced this model with dated occurrences (see below).
- Validated JSON settings, separate config/data mounts, a bundled Rust/web
  executable, Docker/Compose files, and CI packaging for Linux and Windows.
  ADR 14 adds `TASKOUTPOST_*` environment variable overrides with `_FILE`
  secrets, optional default config files, and a published-image Compose sample.
- ADR 15 requires data backward compatibility: any earlier database upgrades
  directly, enforced by pinned migration checksums and multi-version upgrade
  tests; checksums no longer depend on CRLF or LF checkouts.
- ADR 16 adds startup, Origin-rejection, and debug request diagnostics and an
  in-memory log buffer that operators read at `GET /log` with the bootstrap
  secret as a Bearer token.
- Rust unit/API tests and Playwright journeys against a real signed-token
  protocol fixture. The CI Docker smoke test verifies two mounts, environment and
  `_FILE` overrides, and restart persistence; Docker is required to run it.
- Android/WinUI clients implement the same initial tasks, profile, and admin
  workflows. ADR 8 adds explicit browser approval and separate native sessions.
  Compose and FlaUI journeys use the real API and isolated test identities.
- Native CI provides a debug-signed APK and self-contained unsigned WinUI ZIP;
  production signing, offline sync, and notifications are not implemented.

The implementation and CI definitions are present; a real Pocket ID deployment
still requires operator-supplied settings. Published images, GitHub releases,
and hosted CI results only exist after the workflows run on GitHub.
See [deployment](deployment.md) and [development commands](development-environment.md).

### Scheduling increment (first slice implemented)

[ADR 13](adr/adr_13.md) is implemented: migration `0003` converts v0.1 tasks to
undated occurrences; users confirm an IANA timezone; deterministic previews and
idempotent confirmation create one-off, fixed `every`, or completion-relative
`every!` definitions; and web, Android, and Windows clients show Overdue, Today,
Upcoming, Undated, and History with Not done distinct from Completed. Schedule
edits, archival/cancellation, definition endpoints, API keys, and MCP remain
planned.

[The data/API design](data-api-design.md), [ADR 10](adr/adr_10.md), and
[ADR 11](adr/adr_11.md) specify date-based task activation, both `every` and
`every!` recurrence, a replacement definition/occurrence API contract at the
existing paths, and HTTP MCP with per-user keys managed from web Profile. They
replace conflicting future-roadmap assumptions below, not shipped v0.1 behavior.
Notifications remain deferred. [ADR 17](adr/adr_17.md) implements flat `#tag`
labels with per-occurrence snapshots, a shared tag filter, and separate Today,
Upcoming, History, and Tags tabs in all clients.

Fixed schedules close unfinished predecessors as Not done at the next activation;
completion-relative schedules retain overdue work until completion. Both retain
stable occurrence history. The linked design contains migration/compatibility,
month/year arithmetic, transaction/race behavior, credential lifecycle, exact
proposed endpoint/tool shapes, implementation slices, and verification criteria.
The API change is breaking by design: server and all matching clients update
together; there is no parallel API version or old-client compatibility mode.

### Expanded product direction (beyond v0.1)

| Question | Initial decision |
| --- | --- |
| Family model | One family per deployment; first registered user is admin. |
| Registration | Operator-controlled bootstrap, then admin approval; invitations can come later. |
| Task visibility | Private per user, including labels and completion history. |
| Grouping | Flat `#tag` labels per task (ADR 17), not nested projects. |
| Due dates | Implemented by ADR 13 as date-only values; times deferred. |
| Recurrence | Implemented by ADR 13: fixed `every` and completion-relative `every!` with day/week/month/year intervals; edits remain planned. |
| Language | Implemented for ADR 13 date/recurrence clauses with deterministic English and no AI service. |
| Native clients | Responsive web first; then online-first Kotlin Android and C#/WinUI 3 Windows apps with separate UX. |
| Offline support | Not part of MVP; do not promise offline mutations. |
| Deployment | One replica, one app process, embedded SQLite on a volume. |

Defer shared assignments, reminders, push notifications, subtasks, priorities,
attachments, comments, calendar integrations, Todoist import, advanced recurrence
syntax, multi-family hosting, and full offline synchronization. These are not
prerequisites for a useful first release.

## Architecture

Use Rust with Axum/Tokio for HTTP and background work, SQLx for SQLite access,
and React/TypeScript/Vite for the browser. Keep one deployable application with
clear internal modules, not microservices. Use maintained OIDC and date/time
libraries; evaluate exact crates during scaffolding rather than implementing
protocols or calendar arithmetic from scratch.

Current components:

```text
.github\
  copilot-instructions.md
  workflows\
server\
  Cargo.toml
  src\
    auth.rs
    config.rs
    http.rs
    models.rs
    oidc.rs
    storage.rs
    tests.rs
  migrations\
web\
  src\
package.json
tests\
  e2e\
api\
  openapi.yaml
android\
windows\
docs\
  development-plan.md
deploy\
  compose.example.yaml
Dockerfile
compose.yaml
```

Serve the web UI and API on the same origin. Browser clients never connect to
SQLite directly. The initial `/api/v1` API exposes setup status, the current user,
admin user management, parse previews, task definitions, and occurrences; its
contract lives in `api\openapi.yaml`. ADR 17 adds tags to it.
Keep server-side validation authoritative for every client.
The next proposal replaces the task/profile contract in place. Breaking changes
are acceptable while users update matching client versions together.

### Scheduling data model (implemented by ADR 13)

Use separate owner-scoped task definitions, immutable schedule revisions, and
stable historical occurrences. New scheduled tasks require due dates; legacy
tasks migrate as undated one-offs without inventing dates or altering timestamps.
Typed occurrence states distinguish pending, completed, Not done, and cancelled.
Keep at most one pending occurrence per definition and one non-cancelled occurrence
per scheduled date, with database-enforced ownership and successor uniqueness.

The [detailed design](data-api-design.md#3-persistent-model) is the authoritative
proposal for fields, constraints, indexes, and migration. Tags (ADR 17) keep
per-occurrence historical snapshots.

### Recurrence and views (ADR 13 slice implemented; edits planned)

1. Parse deterministic English into explicit title, date, typed recurrence, and
   timezone fields. Preview and confirm before writing; never silently guess.
2. `every` generates from a fixed anchor. When a successor activates, pending
   prior work closes as Not done. Catch-up retains every missed date as history.
3. `every!` creates its successor only on completion, relative to the actual local
   completion date. Uncompleted work stays overdue without producing more tasks.
4. Support bounded day/week/month/year intervals with explicit calendar clamping.
   Profile timezone changes affect view grouping, not stored dates or rule zones.
5. Use short transactions, persistent bounded catch-up, and unique constraints.
   Reconcile before authoritative views/completion; report incomplete catch-up
   rather than pretending partial results are complete.
6. Today and Overdue contain only pending work due today/before today. Upcoming
   is separate; history distinguishes completed, Not done, and cancelled.
7. Preserve the first completion timestamp on retry; create successors exactly
   once. Preserve already-due history during future-effective edits. Defer reopen.

See the linked design for exact race, edit/archive, paging, month-end, migration,
API-key, and MCP contracts. HTTP MCP calls the same domain services and uses
separate hashed owner-scoped keys, not browser/native/provider tokens.

### Original expanded authentication plan

ADR 5 supersedes the enrollment details below for v0.1: pending users receive
admin approval, not invitations. The implemented behavior and Pocket ID setup
are described in the deployment guide. ADR 8 implements native authentication
through verifier-bound browser approval. Invitation flows below remain future work.

Use OpenID Connect Authorization Code flow with a configured trusted issuer.
Validate discovery metadata and tokens through a maintained library. Match
identities by issuer and subject, not a mutable email claim.

For web sign-in, keep the client secret on the server, use state/nonce and PKCE,
validate redirect targets, and issue opaque database-backed sessions in Secure,
HttpOnly cookies with appropriate SameSite settings. Protect state-changing API
requests against CSRF, including logout; rotate sessions at sign-in and support
revocation. Do not store provider tokens unless a concrete feature needs them.

First-user administration is convenient but unsafe on an unattended public
installation. Require an operator-provided single-use bootstrap secret, supplied
out of band rather than in a URL, before starting the first OIDC enrollment.
Bind bootstrap authorization to a short-lived sign-in attempt. After identity
validation, create the family, first membership, and consumed bootstrap state
in one transaction with singleton constraints. Concurrent attempts must produce
exactly one initial admin; other users require an invitation. An emptied or
partially migrated database must not silently reopen bootstrap.

Later users redeem expiring, single-use invitations after OIDC sign-in. Email
claims alone are not authorization. Prevent removal or deactivation of the last
active admin, and revoke sessions when disabling a user.

Android and Windows use ADR 8's native design: system-browser approval, a one-use
S256-verifier-bound exchange, secure platform credential storage, and separate
expiring/revocable API sessions. No native redirect or extra Pocket ID client is
needed. Provider access tokens and web cookies are not native API credentials;
there is no refresh token in this version.

## Expanded roadmap

The milestones below describe the broader app, not sequential blockers for
v0.1. Several foundation, auth, task, and deployment items have already been
implemented in the first slice above. ADR 13 implements dates, timezone
preferences, previews, and both recurrence modes without labels, archival,
series edits, or an in-process worker (reconciliation runs on request);
invitations remain deferred.

### 0. Repository and engineering foundation

- Add the MIT license and contribution/security-reporting guidance before release.
- Scaffold the Rust server, SQLite migrations, and React/TypeScript app.
- Establish the OpenAPI contract, generated web types, structured redacted logs,
  health/readiness endpoints, and configuration validation.
- Add formatting, linting, type-checking, and test commands with documented
  working directories. Pin toolchains and commit application lockfiles.
- Add CI for those checks and focused tests, without requiring live OIDC secrets.

**Exit:** a documented local setup serves a placeholder UI and API, applies a
fresh database migration, and runs the initial automated checks.

### 1. Identity and membership

Depends on milestone 0.

- Implement OIDC, secure browser sessions, CSRF defenses, and logout/revocation.
- Implement deployment-controlled atomic first-admin bootstrap and invitations.
- Add timezone preferences and a minimal membership administration screen.
- Test invalid issuer/audience/state/nonce, concurrent bootstrap, expired/reused
  invitations, last-admin protection, and disabled-user session rejection.

**Exit:** two users can sign in to the same deployment, exactly one wins initial
bootstrap, and subsequent membership cannot bypass invitation rules.

### 2. First useful web slice: manual tasks and views

Depends on milestone 1.

- Implement task definitions, occurrences, labels, and owner-scoped API access.
- Add explicit date entry, completion, and task archival; labels/reopen are
  separate later increments under the new proposal.
- Ship Today and Overdue first, with a small All Tasks list for undated work.
- Add paginated history with original due date, distinct closure status, and
  actual completion/closure timestamps; display times locally.
- Cover cross-user reads/writes, completion retries, snapshots, empty states,
  accessible keyboard controls, and local-date boundaries.

**Exit:** two users can independently create and complete tasks without seeing
each other's data, and completed occurrences remain visible in history.

### 3. Recurrence and natural-language entry

Depends on milestone 2.

- Implement schedule revisions, idempotent materialization, persistent cursors,
  startup catch-up, and the in-process worker.
- Add the deterministic parser and structured confirmation/editing UI.
- Define and document the supported grammar and unsupported-input behavior.
- Add future-only series editing without modifying due or completed history.
- Test crash/restart behavior, concurrent catch-up/completion, large missed
  ranges, parsing ambiguity, calendar boundaries, fixed-anchor supersession,
  and exactly-once completion-relative successors.

**Exit:** `Clean downstairs every 3 days` and `Clean downstairs every! 3 days`
preview distinctly, follow their different lifecycle rules, and preserve
missed/completed history across restarts and edits. The proposed MCP adapter
provides equivalent owner-scoped task operations with revocable Profile keys.

### 4. Self-hosted web MVP

Depends on milestone 3.

- Add a multi-stage Dockerfile and a one-service Compose example with a named
  data volume. Keep build tooling out of the runtime image and run as non-root.
- Configure SQLite foreign keys, WAL, busy timeout, and bounded connection use.
- Handle graceful shutdown, migrations, readiness, writable volume permissions,
  and recurrence-worker failures without silent data loss.
- Document OIDC registration, HTTPS/reverse-proxy setup, secrets, bootstrap,
  upgrades, consistent backups, restore, and rollback limitations.
- Add focused browser flows for sign-in, task creation/preview, Today/Overdue,
  completion/history, and isolation, using a local test identity provider.
- Verify container recreation preserves data and a restored backup preserves
  users, sessions as documented, history, and recurrence progress.
- Document that task content is not end-to-end encrypted and that deployment
  operators control the database; never include private content in telemetry.

**Exit:** a fresh installation can be bootstrapped from documentation, and the
single-container deployment survives restart, replacement, backup, and restore.
The deliverable is an image plus deployment documentation, not a promise of
multi-replica scaling or numerical resource targets without measurement.

### 5. Android client

Depends on the stable API and authentication/deployment work in milestone 4.

- Implement Kotlin/Compose screens for Today, Overdue, quick entry with server
  preview, labels, completion, and history.
- Complete the native authentication design described above, then implement
  system-browser sign-in, secure credentials, logout, and expiry handling.
- Generate or validate API models against OpenAPI. Keep recurrence and parsing
  on the server to avoid subtly different client behavior.
- Start online-first with explicit loading/error/retry behavior; do not queue
  offline writes until synchronization and conflict semantics are designed.
- Test on emulator and physical hardware, including accessibility, background/
  resume, redirect handling, network failures, and revoked credentials.

**Exit:** Android supports the core web workflows against the same deployment
without duplicating scheduling logic or leaking credentials.

### 6. Windows client

Depends on the native authentication design completed in milestone 5.

- Implement a C#/WinUI 3 app with Windows-appropriate UX flows for Today,
  Overdue, quick entry with server preview, labels, completion, and history.
- Use system-browser sign-in with PKCE and a loopback or registered-protocol
  redirect; store credentials in Windows secure storage.
- Generate C# API models from OpenAPI; keep recurrence and parsing on the server.
- Start online-first; design toast notifications, startup behavior, and offline
  sync as separate follow-ups.

**Exit:** Windows supports the core workflows against the same deployment
without duplicating scheduling logic or leaking credentials.

### 7. Later enhancements

Consider installable-web-app support, reminders and notifications, widgets,
shared tasks, import/export, advanced schedules, and offline sync as separately
scoped follow-ups with their own acceptance criteria.

## Decisions to revisit with evidence

- Measure memory, image size, database contention, and startup time before adding
  performance machinery or considering a server database.
- Keep duplication between native clients limited to UI and platform integration;
  move logic both apps need into the server API.
- Select maintained calendar/timezone support for the proposed month/year
  intervals; arbitrary weekday rules and a broad natural-language parser remain
  outside the next increment.
- Choose publication channels and release signing when each native client starts.
- Revisit multi-family hosting only with an explicit tenant-isolation design.
