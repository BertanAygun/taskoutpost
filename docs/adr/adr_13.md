# ADR 13: First recurring-task implementation slice

Status: Accepted
Date: 2026-12-06
Implements part of [ADR 10](adr_10.md) and [the data/API design](../data-api-design.md).

## Context

The owner asked to implement recurring tasks. ADR 10 and the data/API design
describe the full scheduling model, including future-effective edits, archival,
ETags, keyset pagination, a background worker, projections, and MCP (ADR 11).
Delivering all of it at once across the server and three clients would be a
very large, hard-to-review change. This ADR records which part ships first. It
also records the assumptions the thinker made in autopilot, without a live
question round.

## Decision

Implement the following in one coordinated server, web, Android, and Windows
change. It replaces the v0.1 task contract in place under `/api/v1`.

- **Profile timezone:** `users.timezone` holds a nullable IANA timezone,
  validated with `chrono-tz`. `PATCH /api/v1/me` accepts `display_name` and/or
  `timezone`. Clients propose the device timezone and the user confirms it.
  Previews and scheduled creation return `409` with code `timezone_required`
  until a timezone is set.
- **Persistent model:** `task_definitions`, `schedule_revisions`,
  `task_occurrences`, and `mutation_receipts`, with the composite ownership
  foreign keys, status-consistency checks, and uniqueness indexes from design
  section 3. Each definition has exactly one open revision in this slice.
- **Migration:** each v0.1 task becomes one definition, one `once` revision
  without a date or timezone, and one undated occurrence. The occurrence keeps
  the original task ID, owner, title, and timestamps. The `tasks` table is
  removed.
- **Calendar rules:** these follow design section 2.
  - Intervals are 1–1000 of day, week, month, or year.
  - Fixed dates are computed from the anchor with month-end clamping.
  - Completion-relative dates add the interval to the completion's local date
    in the schedule timezone.
  - Overflowing a date returns a validation error at creation and puts the
    schedule into an error state during generation.
- **Parser:** a deterministic parser handles trailing clauses.
  - Supported clauses are `every [N] unit`, `every! [N] unit`, `today`,
    `tomorrow`, an ISO `YYYY-MM-DD` date, and `on` or `starting` followed by one
    of those dates.
  - Any other use of `every`, or a duplicate clause, is rejected with
    `unsupported_schedule`.
  - A title in double quotes at the start of the text is taken literally, so
    schedule-like words can appear in titles.
  - An omitted date means today, which the preview shows for confirmation.
- **Due dates:** new due dates must be today or later in the user's timezone
  (`due_date_in_past`). This prevents creating artificial missed history.
- **Endpoints:**
  - `POST /api/v1/task-previews`
  - `POST /api/v1/task-definitions`, which requires an `Idempotency-Key` UUID.
    Receipts are kept for 30 days. Replaying the same body returns the original
    resource; a different body returns `409 idempotency_conflict`.
  - `GET /api/v1/occurrences?view=today|overdue|upcoming|history|undated`
  - `GET /api/v1/occurrences/{id}`
  - `POST /api/v1/occurrences/{id}/complete`, which returns
    `{occurrence, next_occurrence}`.
- **Reconciliation:** fixed-schedule reconciliation runs before occurrence
  reads and completions. It runs in short transactions that take the existing
  SQLite write lock first. Each transaction makes at most 100 transitions, and
  each request at most 500. When work remains, the request returns
  `503 schedule_catch_up` with `Retry-After: 1`. A schedule in an error state
  returns `503 schedule_error`. Each missed fixed date is materialized; an
  unfinished predecessor is closed as `not_done` at the start of its
  successor's date in the schedule timezone.
- **Completion:**
  - Completing an occurrence twice returns the first result again.
  - Completing a closed occurrence returns `409 occurrence_closed`.
  - Completing a future occurrence returns `409 not_active`.
  - Completing an `after_completion` occurrence creates exactly one successor
    in the same transaction.
- **Errors:** error bodies keep the existing `error` message and add a stable
  `code`: `{ "error": "...", "code": "..." }`. Clients continue to display
  `error`.
- **Clients:** web, Android, and Windows each provide:
  - Timezone confirmation in Profile, prompted before the first scheduled
    entry.
  - A single entry box with preview and confirm.
  - Today, Overdue, Upcoming, History, and Undated sections.
  - Recurrence labels.
  - Not done shown as distinct from Completed.
  - Completion that shows the next occurrence.

## Development choices

- **Clock:** scheduling code reads time through an injected `Clock`. Session
  and authentication expiry stay on the system clock.
- **Test clock:** the Cargo feature `test-clock` adds an unauthenticated
  `POST /test/clock` that sets or clears a fixed instant. Only the E2E and
  native harnesses (`tests/e2e/start.mjs`) compile it, so UI journeys can move
  time forward to show Overdue and Not done. Docker, release packaging, and
  `cargo run` never enable it, and the server logs a warning at startup when it
  is compiled in. `--version` of such a build has a ` (test-clock)` suffix, so
  the exact version check in `scripts/package.ps1` refuses to package it.
- **Completion response:** besides `occurrence` and `next_occurrence`, it
  returns `next_due_date`, so clients can show "Next: date" for fixed schedules,
  whose successor already exists or is generated at activation.
- **Errors:** responses stay flat as `{error, code}`, where `code` is a stable
  machine-readable string. Catch-up overruns and corrupt schedules return 503
  with `Retry-After`.
- **Ordering:** list sizes are naturally small. Pending views contain at most
  one pending occurrence per definition. History returns the newest `limit`
  items, 1–100 with a default of 50, without a cursor.
- **Deferred to later slices, still planned by ADR 10:** schedule revisions and
  edits, archival, ETag and `If-Match` handling, keyset cursors, the periodic
  background worker, Upcoming projections, the `all` view, and the nested
  `{error: {code, message}}` shape. MCP remains ADR 11.
- **Alternatives considered:**
  - Implementing the entire design at once: rejected as too large to review.
  - Allowing past due dates: rejected because it creates artificial missed
    history.
  - Changing the error shape now: rejected because it adds churn in three
    clients for no user-visible benefit yet.

## Reasons

This slice delivers the user-visible value: due dates, both recurrence modes,
Today and Overdue, and preserved history. It does this without committing to
edit and archive UX that has not been designed per client. Reconciling during
reads and completions keeps the views correct without a worker. The bounded
batches and `503` keep catch-up after long outages honest.

## Consequences and verification

The coordinated release breaks v0.1 clients, as ADR 10 allows. Verification:

- Rust unit tests for the parser and calendar rules: month ends, leap years,
  overflow, and DST boundaries.
- SQLite/API tests:
  - v0.1 upgrade preservation.
  - Both recurrence modes.
  - Boundary closure and catch-up batches.
  - Completion idempotency and closed or future conflicts.
  - Idempotency-key replay and conflict.
  - Timezone requirements.
  - Cross-user denial.
- UI journeys: Playwright, Compose, and FlaUI journeys covering timezone
  confirmation, both previews, Today, Upcoming, time-advanced Overdue and Not
  done, and completion creating the next occurrence.
- Clippy runs with the `test-clock` feature so the test-only code is linted.
