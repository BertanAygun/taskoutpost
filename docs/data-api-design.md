# Scheduled tasks and MCP: data/API design

Status: Accepted. The first slice is implemented as defined in [ADR 13](adr_13.md);
the rest of this document remains planned.
Date: 2026-12-06
Decisions: [ADR 10](adr/adr_10.md), [ADR 11](adr/adr_11.md).

This design extends v0.1. The [ADR 13](adr/adr_13.md) slice is implemented in
`api\openapi.yaml`; everything else here remains planned. The contract was replaced
in-place at the existing `/api/v1` paths; do not
add `/api/v2`, compatibility endpoints, or API negotiation. The API contract is
allowed to break while all users move to matching app versions. Ship the server
and all three updated apps together, and regenerate client types from the
replacement OpenAPI contract. Labels (added later by ADR 17), notifications,
offline writes, arbitrary calendar rules, and an OAuth authorization server are outside this increment.

## 1. Product rules

Every newly created scheduled task has a `due_date` (`YYYY-MM-DD`): the calendar
date on which it becomes actionable, not a deadline with a time of day.
Future occurrences appear in Upcoming, not Today or Overdue.

| View | Predicate |
| --- | --- |
| Today | `status = pending AND due_date = today` |
| Overdue | `status = pending AND due_date < today` |
| Upcoming | `status = pending AND due_date > today` |
| History | `status IN (completed, not_done, cancelled)` |
| Undated | Migrated/legacy pending tasks whose due date is null |

`today` comes from one injected UTC clock instant and the user's validated IANA
timezone, never the host timezone. Return the resolved date and timezone in list
responses. Use local calendar arithmetic, never multiples of 24 hours.
Creation, completion, and closure timestamps remain UTC instants.

One-off tasks have one occurrence and remain overdue until completed. Recurring
tasks support two distinct enum values, not a boolean or raw recurrence string:

| Input | Mode | Next due date | Unfinished previous occurrence |
| --- | --- | --- | --- |
| `every 3 days` | `fixed` | Confirmed start date + scheduled intervals | Closed as `not_done` when its successor becomes due |
| `every! 3 days` | `after_completion` | Actual completion's local date + interval | Remains pending/overdue without a successor until completed |

Example, starting December 5:

- `every 3 days`: December 5, 8, 11, 14. If still pending, December 5 closes
  as Not done on December 8, not on December 6. Completing December 8 on
  December 9 leaves December 11 as the next date.
- `every! 3 days`: December 5 remains overdue until completed. Completion on
  December 9 creates a new occurrence due December 12. There are no missed
  December 8/11 instances.

Completing an already-completed occurrence is idempotent and preserves its first
timestamp and successor. Completing a closed `not_done` or `cancelled` occurrence
returns `409 occurrence_closed`; never relabel skipped work as completed.
Future occurrences cannot be completed before activation (`409 not_active`).
Reopening is deferred: it needs separate successor/cancellation semantics.

## 2. Calendar and parsing contract

Both modes initially accept positive integer intervals from 1 through 1,000 and
units `day`, `week`, `month`, `year`; singular/plural forms and omitted `1` are
accepted. Weeks mean seven calendar days. Due dates and generated successors
must remain within `0001-01-01` through `9999-12-31`; overflow is a validation
error, not wrapping arithmetic. A running schedule reaching this limit enters
an explicit error state rather than silently dropping future work.

For `fixed`, compute each date directly from the original anchor and interval
index. Clamp an invalid day to the last day of the target month without changing
the anchor: January 31 monthly -> February 28/29 -> March 31. February 29 yearly
-> February 28 in non-leap years -> February 29 in the next leap year.

For `after_completion`, add the interval to the actual completion date in the
schedule revision's timezone and clamp once. Completing January 31 with a
one-month interval produces February 28/29; the next calculation uses the next
actual completion date, not January's original day. Record the UTC completion
instant, resolved local completion date, and timezone used.

The schedule timezone is copied from the user's confirmed timezone at creation
and is immutable within a revision. A profile timezone change immediately
changes view grouping but never rewrites dates or schedule timezones. Show a
timezone difference in previews. A timezone change for a series requires an
explicit future-effective revision.

The deterministic server parser recognizes trailing `every [N] <unit>` and
`every! [N] <unit>`, plus `today`, `tomorrow`, or an explicit ISO due/start date.
An omitted date proposes today but must be shown and confirmed. Unsupported
phrases such as `every! Monday`, `every! weekday`, or `every! 2 months and 3 days`
are validation errors, not silently downgraded titles. Weekday rules for
`every` are also deferred. Provide structured entry/literal-title escape for
titles containing schedule-like words. No LLM is required.

Preview returns normalized fields, at most five illustrative dates, warnings,
and the resolved `today`/timezone. For completion-relative recurrence only the
first date is definite; any later illustrative date must be labelled conditional
on completion, not promised as a generated occurrence. Confirmed creation sends
the explicit normalized date/rule; it must not reparse "tomorrow" against a later
clock instant. Reject ambiguous input and unknown fields.

## 3. Persistent model

Keep the modular monolith and SQLite. These are conceptual tables, not a
migration ready to run. Use SQL constraints and Rust enums for persisted states.
IDs are opaque server-generated UUIDs.

| Table | Fields and constraints |
| --- | --- |
| `users` additions | Nullable validated `timezone` until confirmed, API-key provisioning marker, and `mcp_key_version` for credential lifecycle concurrency (section 7). Scheduled creation requires a confirmed timezone; do not infer it from server location. |
| `task_definitions` | `id`, `owner_id`, `title` (1-500 characters), `state` (`active`, `archived`), `version`, UTC `created_at`, nullable `archived_at`; unique `(id, owner_id)`. |
| `schedule_revisions` | `id`, `definition_id`, `owner_id`, effective date range `[effective_from, effective_until)`, `mode` (`once`, `fixed`, `after_completion`), `anchor_date`, `timezone`, nullable `interval_count`/`interval_unit`, persistent `next_index`, `generation_state` (`ready`, `error`), nullable safe `error_code`; versioned rules are immutable except range/cursor/state. Date/timezone fields may be null only for legacy undated one-offs. |
| `task_occurrences` | Stable `id`, `definition_id`, `revision_id`, `owner_id`, `title_snapshot`, nullable legacy-only `due_date`, `status` (`pending`, `completed`, `not_done`, `cancelled`), `created_at`, nullable `completed_at`, `completed_local_date`, `closed_at`, `closure_reason`, `superseded_by_id`, `predecessor_id`, `version`. |
| `mutation_receipts` | `owner_id`, operation, idempotency key, canonical request hash, resource/result reference, UTC creation/expiry; unique `(owner_id, operation, key)`. No credential response bodies. |

Composite foreign keys must enforce definition/revision/occurrence ownership,
including that the revision belongs to the same definition. Apply equivalent
constraints to predecessor/successor links; do not rely on a caller's owner ID.

Require interval fields only for recurring modes; require positive bounded
counts and a valid unit. Validate actual dates/timezones in Rust in addition to
SQL shape checks. Enforce state consistency:

- Pending: no completion or closure metadata.
- Completed: non-null completion and closure instants, `closed_at = completed_at`;
  new scheduled completions also have a local completion date.
- Not done: no completion instant; non-null `closed_at`, reason `superseded`,
  and successor link.
- Cancelled: no completion instant; non-null `closed_at` and explicit reason.

Keep logical closure separate from row creation time: catching up on December 20
may insert an occurrence closed at the December 8 schedule boundary. That is
valid. `created_at` records materialization, not when the occurrence became due.
Migrated completions may lack a local date because their historical timezone
was never recorded; do not invent one.

Indexes/uniqueness:

- One non-cancelled occurrence per `(definition_id, due_date)` across revisions.
- One undated occurrence per definition, using a separate partial unique index.
- One successor per non-null `predecessor_id`, including retries after completion.
- At most one pending occurrence per definition, including a future pending one.
- Query indexes on `(owner_id, status, due_date, id)` and
  `(owner_id, closed_at DESC, id)`; index definition/revision and receipt expiry.

Do not pre-generate a horizon of pending fixed occurrences: materialize the first
occurrence at creation (even if future), then each successor when it activates.
Upcoming may include calculated fixed-schedule projections, but projections are
explicitly marked and have no occurrence ID or completion action. This keeps
one actionable/pending occurrence per definition without sacrificing history.

Use deferred foreign-key validation where atomic insertion/closure introduces
mutually linked predecessor/successor rows. State/uniqueness constraints must
hold at commit; do not temporarily commit a second pending row.

## 4. Transactions, catch-up, and concurrency

Use one in-process Tokio worker with startup and periodic catch-up. Also reconcile
relevant definitions before authoritative list and completion operations; a
missed midnight tick cannot change correctness. Readiness does not depend on
every user's entire history being caught up.

For fixed recurrence, process successor due dates in order through the captured
local today of each schedule timezone. In a short write transaction:

1. Re-read active revision/cursor and the current occurrence under SQLite's
   serialized write boundary.
2. When a successor is due, close a pending predecessor as Not done, with
   `closed_at` equal to the successor date's start in the schedule timezone.
   Resolve a missing midnight to the first valid instant on that date and an
   ambiguous midnight to the earlier instant. Use a timezone library.
3. Insert the successor, set its predecessor link, and link any Not done
   predecessor to it; completed predecessors retain completion metadata.
   Closure and insertion are in the same transaction.
4. Persist the next ungenerated index and commit. Uniqueness is a safety net,
   not a reason to ignore conflicting data or advance past missing dates.

An outage spanning December 5/8/11 materializes all three dates. Earlier pending
instances become Not done at their successor boundaries; only the latest due
instance is pending. Never collapse the missed history into a counter.

Process at most 100 transitions per transaction and 500 per foreground request;
continue remaining work in the worker. If reconciliation is incomplete, respond
`503 schedule_catch_up` with `Retry-After` and structured retry information,
not a `200` with silently incomplete Today/Overdue/history. Committed catch-up
batches remain durable. A retry resumes from the cursor. Permanent generation
errors return a distinct `503 schedule_error` without a misleading retry promise.

For `after_completion`, no timer generates successors. In one write transaction,
reconcile the target definition, verify ownership/current state, record the
first UTC completion instant and derived local date, insert exactly one successor
due completion-local-date + interval, and persist the completion response.
One-offs stop after completion. Fixed completions do not move the anchor and
never generate a successor early.

Worker, completion, edit, archive, and duplicate requests share the same write
serialization and uniqueness constraints. At a fixed boundary, reconciliation
precedes completion: a stale completion of the superseded occurrence conflicts.
Capture the authoritative clock after acquiring the mutation's write lock; a
request queued across midnight must not complete an already-expired occurrence
using its arrival time. Retried completed IDs return their original result.

All list pages are owner-scoped and keyset-paginated with limit 1-100 (default 50)
and opaque cursors bound to owner, filters, resolved today/timezone, and ordering.
Sort date views by `(due_date, id)` ascending and history by `(closed_at, id)`
descending. A cursor whose date/timezone context changed returns
`409 view_context_changed`, requiring a fresh first page. Pages are live queries,
not a cross-request database snapshot; concurrent changes may require refresh.

## 5. Proposed replacement API surface

Keep the existing `/api/v1` prefix and replace its task/profile contract in-place
with the definition/occurrence model below. This is intentionally a breaking
change: no parallel version, legacy response mode, dual-write, compatibility
island, capability negotiation, or old-client guarantee. Coordinate one release
of the server, web app, Android app, and Windows app; users are expected to update
to matching client versions. Browser requests retain cookie/Origin/CSRF; native
requests retain ADR 8's bearer/cookie separation.

| Method/path | Contract |
| --- | --- |
| `GET /api/v1/me` | Profile, nullable timezone. Never API-key plaintext. |
| `PATCH /api/v1/me` | Display name and/or confirmed IANA timezone; no email, role, owner, or credential changes here. |
| `POST /api/v1/task-previews` | `{text}` -> normalized title, due date, typed recurrence, timezone, warnings, illustrative dates. No writes. |
| `POST /api/v1/task-definitions` | Explicit confirmed title, required due date, recurrence (null for one-off), timezone; creates definition/revision/first occurrence atomically. |
| `GET /api/v1/task-definitions/{id}` | Owned definition, version, current/planned revisions, and generation state. |
| `POST /api/v1/task-definitions/{id}/revisions` | `If-Match` version plus explicit future effective date and replacement rule/title/timezone. |
| `POST /api/v1/task-definitions/{id}/archive` | `If-Match` and pending policy `keep` or `cancel`; stops future generation, preserves history. |
| `GET /api/v1/occurrences?view=today` | `view` enum: `today`, `overdue`, `upcoming`, `history`, `undated`, `all`; optional owned definition/status filter; paginated. |
| `GET /api/v1/occurrences/{id}` | Owner-scoped occurrence with historical snapshots. |
| `POST /api/v1/occurrences/{id}/complete` | Returns `{occurrence, next_occurrence}`; next is null unless this completion created a successor. |

Example confirmed creation:

```json
{
  "title": "Clean downstairs",
  "due_date": "2026-12-07",
  "timezone": "America/Los_Angeles",
  "recurrence": {
    "mode": "after_completion",
    "interval": { "count": 3, "unit": "day" }
  }
}
```

Server derives owner from authentication. Lists return
`{items, next_cursor, today, timezone, as_of}`. Occurrences include definition and
revision IDs, original due date, title snapshot, status, completion/closure
metadata, and version; Not done is never represented by `completed_at`.

Creation, revision, archive, and MCP-equivalent writes require a caller-supplied
UUID `Idempotency-Key` (MCP field `idempotency_key`). Retain receipts for at least
30 days; document that replay protection expires afterward. Same owner/operation/
key and same normalized body replays the original result, different body returns
`409 idempotency_conflict`. Completion is permanently idempotent by occurrence
ID and needs no expiring key. Mutation receipts and writes commit together.
Versioned writes return ETags and require `If-Match`; missing -> `428`, stale ->
`412`. Return `201` for creation, `200` for retrieval/completion, `400` for invalid
input, `401` for invalid credentials, `403` for missing scope, and `404` for
unknown or other-owner resources. Errors use `{error: {code, message, fields?}}`.

Future-effective edits do not rewrite completed, Not done, or already-due rows.
Require an effective date after today in the existing schedule timezone and
reconcile the old schedule through today first. Only one future revision may be
planned; use version checks to replace it explicitly. New fixed recurrence
anchors at the confirmed effective start date. Cancel affected future pending
rows and retain their history.

For a carried already-due pending occurrence, reject mode/timezone changes with
`409 pending_occurrence`: complete it or explicitly archive/cancel first. This
avoids ambiguity about which timezone or recurrence mode governs its completion.
Same-mode edits may carry it across the revision boundary: fixed work is
superseded at the first new scheduled date; completion-relative work stays pending
and uses the interval effective on its completion date for its successor.
If there is no carried pending occurrence, materialize the new revision's initial
occurrence when it activates. Never create a second pending occurrence.

Archival with `keep` leaves the current occurrence completable but creates no
successor, even for `after_completion`. `cancel` closes pending work explicitly.
No hard deletion or unarchive/reopen API in this increment.

## 6. Database migration and coordinated client update

Back up SQLite consistently before migration. Add versioned migrations; do not
modify applied `0001` or `0002`. Each old task becomes one definition, one `once`
revision, and one undated occurrence. Preserve the old ID as the occurrence ID,
owner, title, UTC creation/completion timestamps, and completed state exactly.
Allocate separate definition/revision IDs. Existing data has no historical
timezone or due date: do not infer either from UTC creation dates.

Existing users confirm timezone before creating scheduled work; migrated undated
tasks remain visible and completable using the new occurrence representation.
There is no v1 legacy response shape: old and new apps use the same replacement
contract after the coordinated update. The design-only change does not modify
the current OpenAPI file or generated types; implementation replaces them
together with server handlers and all matching clients.

## 7. Per-user API keys

Use a profile **MCP access** section, one active key per user initially.
Opening it for the first time triggers an explicit authenticated
`POST /api/v1/me/mcp-key` to provision a cryptographically random key; GET never
creates secrets. Show it once with a copy action and a "save now" warning.
Subsequent visits show only prefix, creation/expiry/revocation metadata, scope,
and Rotate/Revoke. Lost keys are rotated, never retrieved.

Generate 32 random bytes with the OS CSPRNG, encode unpadded base64url, and prefix
`to_mcp_`. Store only SHA-256 of the full high-entropy token, plus a non-secret
display prefix. This is not a human password; password hashing is unnecessary.
Never store plaintext in SQLite, settings, logs, URLs, telemetry, browser local
storage, or test artifacts.

`user_api_keys` stores `id`, `user_id`, unique `token_hash`, display prefix,
scope enum (`tasks_read`, `tasks_read_write`), `created_at`, nullable `expires_at`,
nullable `revoked_at`. Partial uniqueness allows one unrevoked key per user;
expired keys must be revoked/replaced transactionally. Default scope is
`tasks_read_write`; no default expiration, with a clear long-lived-secret warning
and optional explicit future expiry.

First provisioning sets `users.mcp_key_initialized_at` transactionally so repeated
profile visits or a lost response cannot silently replace a key. A repeat create
returns `409 key_already_initialized`; refetch metadata, then explicitly rotate
if the initial plaintext was lost. After revocation, never auto-provision again.

| Method/path | Contract |
| --- | --- |
| `GET /api/v1/me/mcp-key` | Metadata/provisioning state only, including after revocation. |
| `POST /api/v1/me/mcp-key` | First provisioning; plaintext only in this response. |
| `POST /api/v1/me/mcp-key/rotate` | Atomically revoke old key and issue a new one; explicit user action. |
| `DELETE /api/v1/me/mcp-key` | Idempotently revoke current key, preserving initialization state. |

Key-management endpoints require an active **web session** with same-origin and
CSRF checks for mutations. API keys and native sessions cannot manage keys, approve
native requests, manage users, change profiles, or act as login sessions. Serialize
rotate/revoke using `users.mcp_key_version` and `If-Match`; metadata GET returns
the corresponding ETag. Increment that version on every key lifecycle change,
including account disablement. Do not store plaintext in
idempotency receipts. A lost rotation response requires a fresh explicit rotation.
All secret responses use `Cache-Control: no-store`; Profile holds plaintext only
in transient component memory and clears it on navigation/sign-out.

Disabling a user revokes their API key in the same transaction as session
revocation. Reactivation never resurrects it. Every request checks both key
validity and active user status; writes recheck them inside the transaction so a
concurrent revoke cannot be bypassed by a previously authenticated request.
Logout ends that session, not a deliberately persistent integration key. Explain
that a lost key permits scoped access until expiration/revocation.

## 8. MCP HTTP adapter

Expose `https://<task-outpost-host>/mcp` on the **Rust server** beside the web/API
routes, behind the same HTTPS reverse proxy. It is not a React route, subprocess,
second container, or provider endpoint. Production credentials never travel over
plain HTTP; loopback HTTP remains development-only.

Use a maintained Rust MCP SDK compatible with Axum, selected/pinned during
implementation. Initial compatibility target is the documented
[2025-11-25 Streamable HTTP transport](https://modelcontextprotocol.io/specification/2025-11-25/basic/transports).
Pin/test the negotiated protocol version; this is a deliberate compatibility
target, not a claim that it is the latest protocol. Additional protocol versions
require explicit SDK and interoperability verification.

Use stateless JSON responses: handle `initialize`, `notifications/initialized`,
`ping`, `tools/list`, and `tools/call` through the SDK; no server sampling,
resources, prompts, unsolicited notifications, SSE replay, or session IDs.
POST accepts a single JSON-RPC message with the required media types; accepted
notifications return `202`. GET returns `405` (no SSE listener), as does DELETE
(no transport session). Honor negotiated version headers and protocol error
semantics; do not invent a REST-shaped pseudo-MCP endpoint.

Require `Authorization: Bearer <API key>` on initialization and every subsequent
request. Return `401` with a Bearer challenge for invalid/revoked/expired keys,
never redirect to OIDC. Reject cookies and present Origin headers (including
`null`) with `403`; this initial endpoint is for non-browser integrations.
Do not enable permissive CORS. Validate configured authority/Host at the server
or trusted proxy; never trust arbitrary forwarded headers.

The custom preconfigured key scheme is **not** the MCP
[OAuth authorization flow](https://modelcontextprotocol.io/specification/2025-11-25/basic/authorization).
Only clients that support supplying a bearer header can use it. Do not advertise
OAuth discovery/registration support or accept Pocket ID tokens as MCP keys.
Native session tokens cannot authenticate `/mcp`; MCP keys cannot authenticate
REST routes or browser cookies. Token prefixes help routing but do not replace
database type and hash validation.

| Tool | Domain operation | Scope |
| --- | --- | --- |
| `tasks_list` | Same filters/pagination as occurrence list | Read |
| `tasks_get` | Get one occurrence | Read |
| `tasks_preview` | Deterministic entry preview, no mutation | Read |
| `tasks_create` | Create from explicit normalized fields | Write |
| `tasks_complete` | Complete occurrence, return successor if created | Write |

Do not add MCP user management, arbitrary SQL, filesystem access, bulk deletion,
or key tools. Revision/archive tools can follow once their client flows are
verified; REST domain rules already define them. Read/write keys include read;
read-only keys cannot call mutation tools even by guessing their names.

REST and MCP call the same owner-scoped domain services and transactions, not
each other over HTTP. The server derives owner exclusively from credentials;
no tool accepts `owner_id`. Enforce strict bounded JSON schemas and return
structured results with the same statuses/error codes and retry semantics.
Tool errors use SDK-standard MCP errors/`isError` as appropriate, not a success
string containing a hidden failure. Descriptions/annotations identify writes,
but actual authorization never depends on model obedience or client annotations.
Natural-language proposals require a separate explicit create call after preview;
the MCP client is responsible for presenting confirmation to its user.

Bound request bodies to 64 KiB, use existing title/date/interval/page limits,
limit to 60 requests/minute and 4 concurrent calls per key (plus bounded
per-source unauthenticated traffic), and return `429`/retry guidance on
exhaustion. Catch-up retains its separate batch limits. Log safe request IDs,
tool names and result codes only, not tokens, tool arguments, or task content.

## 9. Implementation slices and required verification

1. Replace the OpenAPI v1 task/profile contract and MCP schemas; migrate with
   backup/upgrade coverage.
2. Add calendar domain rules, persistence, transaction/catch-up services, and REST.
3. Update web, Android, and WinUI views/preview/confirmation together against the
   replacement API contract.
4. Add credential persistence and Profile provisioning/rotation/revocation.
5. Add the MCP adapter and real HTTP protocol/integration coverage.

These are planned checks, not tests claimed to exist or pass:

| Layer | Required cases |
| --- | --- |
| Calendar unit tests | Both modes; interval validation; late completion; months ending 28/29/30/31; leap-year return; DST/midnight anomalies; date overflow; profile/schedule timezone differences. |
| SQLite/API | Fresh migration and v0.1 upgrade preserving IDs/timestamps; one-offs; exact boundary closure; every missed date retained; restart between batches; no cursor skips; concurrent workers/completion/edit/archive; stable completion retries; successor uniqueness; ownership denial for all IDs. |
| API contract | Required dates, confirmed timezone, strict enums/fields; stale versions; idempotency replay/conflict; catch-up responses; page boundaries; matching client/server release. |
| Key/auth | Random first provisioning; stored hashes only; one-time display; simultaneous provisioning/rotation/revocation; lost response; disabled/reactivated users; scopes; all cross-credential and cross-owner denials; sanitized errors/logs. |
| MCP | Real HTTP initialization/list/call/notifications through SDK client; key on every call; protocol/media errors; GET/DELETE; invalid Origin/Host; no cookies/OAuth fallback; rate/body limits; identical REST/MCP results; revocation between calls and concurrent writes. |
| Client journeys | Playwright, Compose, and FlaUI: Today/Overdue/Upcoming/history, Not done distinct from completed, both recurrence previews/confirmation, overdue completion creating next instance, legacy undated tasks, loading/error/retry/catch-up. Playwright additionally covers Profile key display-once/rotation/revocation. |

Use temporary SQLite databases, injected clocks, and existing signed OIDC fixtures.
No personal identity provider, API key, or real task data belongs in tests.
