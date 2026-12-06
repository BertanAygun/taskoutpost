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
  There are no due dates, labels, recurrence, or natural-language parsing yet.
- Validated JSON settings, separate config/data mounts, a bundled Rust/web
  executable, Docker/Compose files, and CI packaging for Linux and Windows.
- Rust unit/API tests and Playwright journeys against a real signed-token
  protocol fixture. The CI Docker smoke test verifies two mounts and restart
  persistence; Docker is required to run it.
- Android/WinUI clients implement the same initial tasks, profile, and admin
  workflows. ADR 8 adds explicit browser approval and separate native sessions.
  Compose and FlaUI journeys use the real API and isolated test identities.
- Native CI provides a debug-signed APK and self-contained unsigned WinUI ZIP;
  production signing, offline sync, and notifications are not implemented.

The implementation and CI definitions are present; a real Pocket ID deployment
still requires operator-supplied settings. Published images, GitHub releases,
and hosted CI results only exist after the workflows run on GitHub.
See [deployment](deployment.md) and [development commands](development-environment.md).

### Expanded product direction (beyond v0.1)

| Question | Initial decision |
| --- | --- |
| Family model | One family per deployment; first registered user is admin. |
| Registration | Operator-controlled bootstrap, then admin approval; invitations can come later. |
| Task visibility | Private per user, including labels and completion history. |
| Grouping | Future flat labels per task, not nested projects. |
| Due dates | Not in v0.1; future date-only values, with times deferred. |
| Recurrence | Not in v0.1; future fixed schedule anchored to a confirmed start date. |
| Language | Not in v0.1; future deterministic English input with no required AI service. |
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
Dockerfile
compose.yaml
```

Serve the web UI and API on the same origin. Browser clients never connect to
SQLite directly. The initial `/api/v1` API exposes setup status, the current user,
admin user management, and tasks; its contract lives in `api\openapi.yaml`.
Future labels, parse previews, and scheduling need new API definitions.
Keep server-side validation authoritative for every client.

### Future scheduling data model (not the initial schema)

| Entity | Important fields and invariants |
| --- | --- |
| Family | Singleton deployment family and bootstrap state. |
| User | Family ID, display name, IANA timezone, typed admin/member role, active state. |
| External identity | User ID, issuer, subject; unique on `(issuer, subject)`. |
| Invitation | Family, inviter, hashed single-use token, expiry, acceptance state. |
| Session | User ID, hashed opaque token, expiry, revocation state. |
| Label | Owner, name, optional color; owner-scoped name uniqueness. |
| Task definition | Owner, title, active/archived state, current schedule revision. |
| Task-label link | Task and label IDs; enforce matching ownership. |
| Schedule revision | Task, effective date, anchor date, schedule timezone, typed recurrence and interval, generation cursor. |
| Task occurrence | Owner, task/revision IDs, stable ID, original due date, title/label snapshots, status, UTC completion time and completing user. |

An undated one-off task has one undated occurrence. A dated one-off task has one
dated occurrence. Recurring tasks always have a start date and generate dated
occurrences. Use application validation and database constraints to enforce
consistent pending/completed state and completion metadata.

Occurrence snapshots retain the visible title and label names at materialization;
later task edits or label renames must not change completed history. An edit that
should affect future materialized occurrences must explicitly reconcile only
eligible future pending occurrences. Never hard-delete completed occurrences as
part of archiving a task, changing a schedule, or removing a label.

Enforce one live occurrence per task and scheduled calendar date, including
across schedule revisions. Retain cancelled future occurrences as history and
exclude them from the live-occurrence uniqueness rule. Enforce one occurrence
for an undated one-off task separately. Add indexes for owner/status/due-date
queries and owner/completion-time history queries.

### Future recurrence and views (not implemented)

1. Parse input into a typed proposal: title, labels, optional due/start date,
   optional recurrence, timezone, and any validation messages. Return explicit
   structured fields, not just a rewritten natural-language string.
2. Resolve relative dates using the authenticated user's timezone and an
   injected clock. Default an unspecified recurring start date to today, but
   show that date in the confirmation UI.
3. Generate occurrences transactionally in bounded batches through a documented
   near-term horizon. Persist the generation cursor. A uniqueness constraint
   makes retries and concurrent workers safe.
4. On startup and periodically, catch up from the cursor, retaining every missed
   due date. Long outages may require multiple batches; do not advance the cursor
   past ungenerated dates.
5. Before returning Today/Overdue, ensure relevant schedules are caught up through
   today. If bounded work is incomplete, report a catch-up state instead of
   presenting partial results as complete. Correctness must not depend solely on
   a timer firing at midnight.
6. Completing an occurrence records the actual UTC completion instant, even if
   late. It does not reschedule the series. Repeated completion requests are
   idempotent and preserve the original completion timestamp. Reopening clears
   the active completion metadata; an append-only reopen audit is future work.
7. Today selects pending occurrences where `due_date = user_local_today`;
   Overdue selects pending occurrences where `due_date < user_local_today`.
   Undated occurrences appear only in All Tasks; completed occurrences appear
   in history, ordered by completion time with pagination.

For series edits, require an effective date after today in the schedule's stored
timezone. Close the prior revision, cancel only affected future pending
occurrences, and generate the replacement revision atomically. Completed and
already-due occurrences remain unchanged. Archiving stops generation, preserves
history, and asks whether existing pending occurrences should remain or be
cancelled; it never silently marks them complete.

Initial recurrence grammar: `every day`, `every N days`, `every week`, and
`every N weeks`, with positive bounded integers. Weeks mean seven calendar days
from the anchor. Also accept `today`, `tomorrow`, `YYYY-MM-DD`, and `#label` tokens.
Keep numbers, length limits, and error messages documented in the parser contract.
Do not silently treat unsupported schedule-like text such as `every month` as a
valid recurring rule. Show a correction path and a literal-title escape for text
that merely resembles scheduling syntax.

Test month/year boundaries, leap days, timezone changes, daylight-saving
boundaries, multiple missed intervals, and concurrent generation. Date-only
schedules use calendar arithmetic, not elapsed hours. A profile timezone change
changes the definition of today, but does not rewrite stored due dates or the
timezone attached to existing schedule revisions.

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
implemented in the first slice above; dates, recurrence, and invitations
remain deferred.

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
- Add explicit date entry, label selection, complete/reopen, and task archival.
- Ship Today and Overdue first, with a small All Tasks list for undated work.
- Add paginated completion history with original due date and actual completion
  timestamp; display times locally without altering stored UTC values.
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
- Test crash/restart behavior, concurrent catch-up, large missed ranges, parsing
  ambiguity, leap days, timezone changes, and fixed-anchor late completion.

**Exit:** `Clean downstairs every 3 days #home` previews correctly, produces
distinct scheduled occurrences, and preserves every missed and completed date
across restarts and schedule edits.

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
- Evaluate a monthly/weekday recurrence library only when expanding the grammar;
  a general natural-language parser is not an MVP dependency.
- Choose publication channels and release signing when each native client starts.
- Revisit multi-family hosting only with an explicit tenant-isolation design.
