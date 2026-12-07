# Code patterns

These patterns are shared by the `developer` agent, which writes code, and the
`reviewer` agent, which checks it. They describe conventions already used in the
repository and the rules from the Copilot instructions and ADRs that are easy to
miss in code. When a pattern conflicts with an accepted ADR, the ADR wins; record
the conflict and fix this document.

Each rule has a stable ID, such as `RS-3`. Reviewers cite these IDs, or an ADR
section, in findings. Add new IDs at the end of a section. Never renumber
existing IDs.

## General (GEN)

- **GEN-1 Scope:** change only what the task and its ADR require. Do not add
  speculative abstractions, frameworks, clients, services, or dependencies.
  Reuse existing helpers and dependencies before adding new ones.
- **GEN-2 Planned versus implemented:** code, UI text, and documentation must
  not present Proposed ADR features as available until they are implemented and
  tested.
- **GEN-3 Comments:** comment only non-obvious reasoning, such as lock ordering,
  security choices, or protocol quirks. Do not narrate code.
- **GEN-4 Secrets and private data:** never commit credentials or real
  configuration such as `config\config.json` or `config\openid.local.json`.
  Never log or expose in errors, test artifacts, or fixtures tokens, client
  secrets, API keys, cookies, authorization codes, PKCE verifiers, or task
  content. Never log request query strings. Log events are readable remotely
  through `GET /log` (ADR 16), so treat every event as operator-visible.
- **GEN-5 Formatting:** use the repository formatters (`cargo fmt`, Prettier,
  Spotless, `dotnet format`) rather than hand-formatting. Files use LF line
  endings, which `.gitattributes` normalizes.

## Rust server (RS)

- **RS-1 Layering:** HTTP handlers authenticate, validate input, call domain or
  storage code, and map results to responses. Keep domain rules, such as
  recurrence, date calculation, and state transitions, in plain functions or
  modules that can be tested without HTTP. Keep SQL in handlers or storage
  functions; do not build a generic repository framework.
- **RS-2 Errors:** request paths return `AppResult<T>`. Use `AppError` with an
  appropriate status and a stable, user-safe message. Never return database,
  provider, or internal error text to clients. Startup code may use `anyhow`
  with context.
- **RS-3 No panics:** do not use `unwrap`, `expect`, `panic!`, `unreachable!`,
  or unchecked indexing in request-handling or background code. `expect` is
  acceptable in tests and for compile-time-provable invariants with a clear
  message.
- **RS-4 SQL:** always bind values with `?` parameters; never interpolate input
  into SQL. Select or return exactly the rows the operation needs.
- **RS-5 Ownership:** every task, occurrence, label, schedule, and key query or
  mutation filters by the authenticated owner in SQL, for example
  `WHERE id = ? AND owner_id = ?`. A missing or foreign row returns the same
  404 response. Admin role never grants access to another user's private tasks.
- **RS-6 Transactions:** use a transaction for multi-statement invariants. Keep
  transactions short and never perform network I/O inside one. When a decision
  depends on a read, such as bootstrap or the last active admin, take the write
  lock first. The existing pattern is
  `UPDATE app_state SET bootstrapped = bootstrapped WHERE id = 1`. Enforce
  idempotency with uniqueness constraints, not only application checks.
- **RS-7 Migrations:** make every schema change in a new file under
  `server\migrations`. Never edit, rename, or remove a migration that reached
  `main`; pin each new migration's checksum in `RELEASED_MIGRATIONS`. Preserve
  existing data unless an ADR explicitly allows loss, and extend
  `upgrade_from_every_released_schema_preserves_data` with data that earlier
  schemas can hold (ADR 15). Add constraints, such as `CHECK`,
  `UNIQUE`, and foreign keys, that encode domain invariants.
- **RS-7a Configuration compatibility:** never remove or rename a config field
  or `TASKOUTPOST_*` variable; keep accepting old names and give new settings
  defaults or a clear startup error (ADR 15).
- **RS-8 Enums:** represent fixed domain choices, such as role, status, and
  schedule kind, as Rust enums mapped to validated persisted strings. Do not
  pass free-form strings around.
- **RS-9 Input validation:** request DTOs use `#[serde(deny_unknown_fields)]`.
  Trim and bound text, reject control characters, and validate ranges and
  enums before any write. Treat natural-language input as untrusted data.
- **RS-10 Time:** store instants as UTC and calendar dates as dates. Date logic
  receives an injected clock or an explicit `now`/`today` value and the user's
  IANA timezone. Never use the server's local timezone, and never add 24-hour
  durations to perform calendar arithmetic.
- **RS-11 Auth boundaries:** use `auth::session` for reads and `auth::mutation`
  for writes, which enforces CSRF for cookies. Keep the web cookie, native
  bearer, and MCP key credential types separate. Reject ambiguous requests that
  carry more than one credential type. Store only hashes of bearer secrets.
- **RS-12 Async:** do not block the Tokio runtime with synchronous file,
  network, or CPU-heavy work in handlers.

## API contract (API)

- **API-1 Contract first:** update `api\openapi.yaml` in the same change as the
  server behavior. Regenerate `web\src\api-schema.d.ts` with
  `npm run generate:api`; never edit it by hand.
- **API-2 Errors:** errors use the existing `{ "error": "<message>" }` body and
  meaningful status codes: 400 validation, 401 signed out, 403 forbidden or CSRF,
  404 missing or foreign, 409 conflict, 412 precondition failed, and 503 for
  retryable catch-up.
- **API-3 Breaking changes:** per ADR 10, change contracts in place under
  `/api/v1`, and update the server and all affected clients in the same change
  set. Do not add version forks or compatibility shims.
- **API-4 Idempotency and concurrency:** retried creates use idempotency keys.
  Edits that can race use ETag/`If-Match` as specified by the ADR. Completion
  must stay idempotent.

## Web UI (WEB)

- **WEB-1 Types:** import API types from `web\src\api.ts`, which derives them
  from generated OpenAPI types. Send requests through `request()`, which applies
  same-origin credentials and the CSRF header.
- **WEB-2 States:** every server-backed view has loading, empty, error-with-retry,
  and validation-error states. Disable or guard duplicate submissions.
- **WEB-3 Accessibility:** use semantic elements, labelled inputs, and buttons
  with accessible names, which Playwright queries with `getByRole` and
  `getByLabel`. Announce status and errors through live regions. Everything must
  be keyboard-usable and must work at narrow mobile widths.
- **WEB-4 Safety:** render user content as text. Do not use
  `dangerouslySetInnerHTML`, and do not store tokens or keys in `localStorage`,
  `sessionStorage`, or URLs. A one-time secret display, such as an MCP key,
  stays only in component state.

## Android (AND)

- **AND-1 Structure:** keep non-UI logic in testable classes such as
  `AppController` and `Api`, with injected `CredentialStore` and API factories.
  Composables render state and forward events.
- **AND-2 Coroutines:** rethrow `CancellationException`. Map failures to
  user-facing messages, and clear credentials on 401.
- **AND-3 Credentials:** store bearer tokens only through Keystore-backed
  `SecureCredentials`. Sign in through the system browser or Custom Tabs, never
  a WebView, and never ship a client secret.
- **AND-4 Accessibility:** controls expose text or content descriptions, and
  status and error text uses live-region semantics. Compose tests find nodes by
  user-visible text or semantics.

## Windows (WIN)

- **WIN-1 Structure:** keep behavior in `TaskOutpost.Core`, for example
  `ClientController` and `IOutpostApi`, so xUnit can test it. XAML pages bind to
  state and forward events.
- **WIN-2 Async:** propagate `CancellationToken`. Treat cancellation as
  non-errors. Map network failures to retryable messages, and clear credentials
  on 401.
- **WIN-3 Credentials:** store tokens in Credential Locker through
  `ICredentialStore`. Sign in through the system browser with PKCE; never use an
  embedded WebView or a shipped secret.
- **WIN-4 Automation:** interactive controls set
  `AutomationProperties.AutomationId` and accessible names so FlaUI can find
  them without coordinates.

## Tests (TST)

- **TST-1 Behavior coverage:** each behavior change has focused automated tests
  at the lowest layer that proves it, plus a UI journey test (Playwright,
  Compose, or FlaUI) when the user interaction changes on that client. See
  [required automated coverage](development-flow.md#required-automated-coverage).
- **TST-2 Bugs:** bug fixes include a regression test that fails without the
  fix.
- **TST-3 Isolation:** use temporary SQLite databases with real migrations, the
  local OIDC fixture, unique users, and controlled time and timezones. Do not use
  real accounts, network services, sleeps, or shared mutable fixtures.
- **TST-4 Security cases:** authorization changes include cross-user denial,
  credential-type confusion, CSRF, and disabled-user tests as applicable.
- **TST-5 Scheduling cases:** recurrence changes cover month ends, leap years,
  DST and timezone boundaries, catch-up batches, restarts, concurrent requests,
  and history preservation.
- **TST-6 Meaningful assertions:** assert observable outcomes such as status
  codes, persisted rows, and visible UI. Do not add tests that only restate
  constants or the implementation.

## Documentation (DOC)

- **DOC-1 ADRs:** significant decisions have an ADR and index entry in the same
  change. Superseded records stay as history.
- **DOC-2 User docs:** update the README, development plan, deployment guide,
  and native app guide when behavior, configuration, migrations, or milestone
  status change.
- **DOC-3 Commands:** document only commands that exist and have been run.

## Review checklist

The reviewer checks, in order:

1. The change matches the request, the referenced ADRs, and its acceptance
   criteria. Nothing Proposed is presented as implemented (GEN-2).
2. Correctness, including edge cases, concurrency, idempotency, and data
   migration.
3. Security: ownership (RS-5), authentication boundaries (RS-11), input
   validation (RS-9), SQL (RS-4), and secrets (GEN-4).
4. Tests exist at the right layers and were run with reported results (TST-*).
5. Contract and generated types are consistent (API-1).
6. Platform patterns (WEB-*, AND-*, WIN-*) and accessibility.
7. Documentation and ADR index are consistent (DOC-*).

Style preferences that formatters and linters do not enforce are non-blocking.
