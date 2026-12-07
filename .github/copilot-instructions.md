# Task Outpost contributor instructions

## Project scope

Task Outpost is a lightweight, self-hosted task manager for individuals and
families. Read `README.md`, `docs/development-plan.md`, and
`docs/development-flow.md` before changing behavior. Consult `docs/adr/index.md`
and relevant ADRs; record significant decisions in `docs/adr/adr_<number>.md`
with decision, development choices, reasons, and verification. Update the index
in the same change and preserve superseded decisions as history.
The repository implements the first Rust/web version, separate initial native
clients, and the ADR 13 scheduling slice. Do not describe planned features such
as labels, schedule edits, API keys, or MCP as implemented.

The chosen architecture is a Rust server using Axum, Tokio, SQLx, and SQLite;
a React/TypeScript web frontend built with Vite; and a versioned JSON API.
Android uses Kotlin with Jetpack Compose and Windows uses C#/WinUI 3.
The native apps are intentionally separate so each
can have its own UX flows. Do not introduce cross-platform UI frameworks such as
Flutter, Tauri, React Native, or MAUI; share behavior through the server API.
Do not scaffold extra clients, frameworks, services, or speculative abstractions
without a task that calls for them.

Production must support one container and one Rust process serving the API,
compiled web assets. A future recurrence worker must remain in-process. SQLite data must live
in a persistent volume. Do not require PostgreSQL, Redis, a Node.js runtime,
an external job queue, or a bundled identity provider for the default deployment.
The initial deployment supports one app replica and one family.

## Domain invariants

ADR 7 defined v0.1 private tasks; ADR 13 replaced them with definitions, schedule
revisions, and dated occurrences supporting one-off, `every`, and `every!` tasks.
Completion is idempotent and preserves its first timestamp. The rest of
`docs/data-api-design.md` and ADRs 10-11 (labels, edits, archival, API keys, MCP)
is planned, not a reason to expand unrelated changes. These invariants apply:

- Keep task definitions separate from dated task occurrences. Never implement
  recurrence by repeatedly changing one task row's due date.
- Preserve occurrence identity, original due date, historical title and labels,
  status, and actual completion time. Use soft archival where needed.
- Store completion instants in UTC and date-only due dates as calendar dates.
  Use the user's IANA timezone to determine today; never use the server's local
  timezone or add 24-hour durations to implement calendar-day recurrence.
- Distinguish fixed `every` from completion-relative `every!`. Fixed schedules
  retain each missed date but close pending predecessors as Not done when a
  successor activates. Completion-relative schedules keep overdue work pending
  and generate exactly one successor from the actual completion date.
- Make generation transactional and idempotent with a database uniqueness
  constraint. Persist progress and process large catch-up ranges in bounded
  batches without silently dropping overdue work.
- Series edits apply only to future dates through an explicit schedule revision
  and effective date. Preserve completed and already-due occurrences.
- Today contains incomplete occurrences due today; Overdue contains incomplete
  occurrences due before today. Date-only due dates are not timezone-converted.
- Treat natural-language input as untrusted text. Parse on the server into a
  typed preview, require confirmation, and reject ambiguous schedules. Never
  silently guess a date or require an LLM/cloud service for core task entry.
- Prefer enums for fixed domain choices such as role and occurrence status;
  validate their persisted representations.

## Identity and authorization

- "OpenID" means OpenID Connect, not legacy OpenID or hand-written OAuth.
  Use a maintained library, validate issuer, audience, signature, expiry, state,
  and nonce, and use Authorization Code with PKCE where supported by the flow.
- Identify external users by the pair of issuer and subject, never email alone.
- First-user admin assignment must be atomic, after successful OIDC validation,
  and only during deployment-controlled bootstrap. Later sign-ins create pending
  users who require explicit admin approval and receive no session until active.
- All task and label access is owner-scoped on the server. Scope lookups and
  mutations, including history, recurrence, and bulk operations. Admin membership
  privileges do not grant access to other users' private tasks.
- Web clients use opaque server-side sessions and Secure, HttpOnly,
  appropriately SameSite cookies. Protect mutations against CSRF; do not put
  browser tokens in local storage or log tokens, secrets, or task content.
- Native clients must use a system browser and PKCE, never an embedded login
  WebView or a client secret shipped in the app. Specify server session/token
  handling and revocation before changing native authentication. ADR 8 defines
  verifier-bound browser approval and separate native bearer sessions; preserve
  cookie/bearer separation and platform-protected credential storage.
- Proposed MCP integration keys are distinct from web/native sessions and
  provider tokens. Keep them owner-scoped, hashed at rest, shown only at
  provisioning/rotation, and revocable. Key management requires a web session;
  MCP keys must not grant admin/profile access or authenticate REST requests.
- Keep secrets out of source control. Use parameterized SQL, validate input,
  escape rendered content, and keep production CORS closed by default.

## Implementation style

- Start with a modular monolith. Separate HTTP handlers, domain rules, and
  database access without inventing a generic framework.
- Keep recurrence and parsing deterministic and independently testable. Inject a
  clock for date-sensitive behavior rather than reading the system clock deeply
  inside domain logic.
- Use idiomatic Rust types, `Result`, and contextual errors. Avoid `unwrap`,
  panics, and custom cryptography in request-handling code.
- Use SQL migrations for every schema change, enable SQLite foreign keys on
  each connection, keep write transactions short, and configure a busy timeout.
- Data backward compatibility is required (ADR 15): each release must migrate
  any earlier deployment's database automatically and without data loss. Never
  edit released migrations, keep config field and variable names working, and
  extend the multi-version upgrade test with every migration.
- Define the API contract before adding client-specific behavior. Generate
  client types from OpenAPI rather than hand-copying server DTOs where practical.
- Keep the web UI accessible, keyboard-usable, responsive, and usable on Android
  browsers. Provide loading, empty, validation-error, and retry states.
- Reuse existing patterns and dependencies. Keep changes scoped to the task.

## Agent workflow

Implementation work follows ADR 12 and the agent roles in
`docs/development-flow.md`. When a user asks for a change, or points to a GitHub
issue:

- **`thinker`** (`.github/agents/thinker.agent.md`) clarifies the request. It
  asks questions unless running in autopilot, reads the related ADRs, creates or
  updates an ADR when needed, and makes sure the guidelines are complete. It
  then invokes `developer`.
- **`developer`** implements the ADR, writes and runs the tests, commits, and
  invokes `reviewer`. It fixes or rebuts findings and re-invokes `reviewer`
  until the reviewer approves. Bounded escalation rules apply.
- **`reviewer`** is read-only. It checks the commit range or PR against the
  ADRs, these instructions, and `docs/code-patterns.md`.

Write and review code according to `docs/code-patterns.md`, and cite its rule
IDs in review findings. Do not skip the review step for behavior changes.

To diagnose a running deployment, use the `runtime-log-analysis` skill
(`.github/skills/runtime-log-analysis/SKILL.md`). It reads `GET /log` with the
bootstrap secret (ADR 16). New log events must never include secrets, tokens,
cookies, query strings, or task content.

## Validation and documentation

Use the exact commands in `docs/development-environment.md` and the smallest
applicable existing checks. JavaScript tooling uses the root `package.json`;
Rust uses `server/Cargo.toml` and the pinned root toolchain. Do not invent
commands or claim checks passed without executing them. Do not run builds unless
explicitly requested.
Compilation inherently required by a test is part of that test, not a separate
build step.

Existing checks cover Rust formatting, Clippy, unit/API tests, web
formatting/linting/type checking, generated API types, Playwright journeys,
Gradle/Spotless/JUnit/Android lint/Compose journeys, and C#/xUnit/FlaUI journeys.
Add tests for changed behavior rather than chasing coverage.
Every behavior change needs automated verification at the appropriate layer:
unit/integration tests, Playwright for web journeys, Compose UI tests for Android,
and native UI automation for WinUI. Add the harness with its component; do not
substitute manual-only testing or mocked APIs for affected UI journeys. Use
non-interactive commands and sanitized failure artifacts, and report unrun checks
or unavailable platform runtimes as blockers rather than claiming success.

Prioritize recurrence catch-up/restarts/concurrency, calendar boundaries,
history preservation, parse ambiguity, concurrent bootstrap, invitation rules,
and cross-user access denial. Use temporary SQLite databases and controlled
time; routine tests must not need real OIDC credentials or external services.

Update the README and development plan when behavior or milestone status changes.
Keep planned and implemented functionality clearly distinguished. Document
environment variables, migrations, backup/restore, and recovery procedures when
those features are introduced. Never include real credentials in examples.

Runtime configuration is JSON, including OIDC settings. Preserve the separate
read-only `/config` and writable `/data` mounts. Real `config/config.json` must
remain ignored; SDKs, browser fixtures, and secrets do not belong in runtime images.
